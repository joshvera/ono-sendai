//! `agents_park` as the daemon carries it out, with its threads and its waits. Rex is a
//! server that the test plays, and the test itself is the tab's Claude Code. What each look
//! decides is in drive/park.spock.
mod common;
#[path = "common/machine.rs"]
mod machine;
#[path = "common/rex_server.rs"]
mod rex_server;
use common::*;
use machine::{Machine, short};
use ono_harnesses::event::{Harness, HostReport, HostResult};
use ono_rex::{Change, RecordId, Report, Status};
use onod::{
    config::{Config, HarnessConfig},
    delivery::{Place, Session},
    engine::{Action, HostCommand},
    ipc::{self, Receiver, Request, Response},
    log::Log,
    names::Names,
};
use rex_server::{OnClose, RexServer, TAB};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::PathBuf,
    thread::{self, ScopedJoinHandle},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(10);
/// Between the two looks.
const SECOND: Duration = Duration::from_secs(1);

struct Tab {
    // First, so that it ends before Rex does.
    machine: Machine,
    rex: RexServer,
}

impl Tab {
    /// At its start, without a transcript.
    fn new() -> Self {
        let mut machine = Machine::new(None);
        let dir = machine.dir.0.clone();
        let program = dir.join("claude");
        fs::write(&program, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let hooks = dir.join("hooks.json");
        fs::write(&hooks, "ono hook --harness claude --event Stop").unwrap();
        let entry = HarnessConfig {
            config_dir: dir.clone(),
            hooks,
        };
        let config = Config {
            harnesses: [("claude".to_owned(), entry)].into(),
            path: Some(dir.display().to_string()),
            ..Config::default()
        };
        let text = serde_json::to_vec(&config).unwrap();
        fs::write(machine.state().join("config.json"), text).unwrap();
        let place = Place {
            tab: TAB.into(),
            cwd: dir.clone(),
            config_dir: Some(dir),
            resumed_from: None,
            by_hand: None,
            effort_only: false,
            report_tool: false,
        };
        let mut log = Log::open(machine.state().join("sessions")).unwrap();
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)
            .unwrap();
        // The first report of `RexServer`.
        let idle = Change::Reported {
            record: RecordId::Main,
            report: Report {
                status: Status::Idle,
                updated_at: 1_798_329_600_000_000_000,
            },
            reporter: None,
        };
        log.change("s", idle, &Time::default()).unwrap();
        drop(log);
        let rex = RexServer::start(short(), std::process::id());
        rex.shows(drawn(Harness::Claude, "", "", false));
        machine.rex = rex.socket.clone();
        machine.start();
        let tab = Self { machine, rex };
        tab.until("the tab", Session::gate_open);
        tab.hook("SessionStart", json!({"source": "startup"}));
        tab
    }
    /// After a turn that has left nothing behind.
    fn finished() -> Self {
        let tab = Self::new();
        tab.turn(|| {
            tab.hook("Stop", json!({"session_crons": [], "background_tasks": []}));
        });
        tab
    }
    /// One turn, in which the agent does this before it ends.
    fn turn(&self, stop: impl FnOnce()) {
        self.rex.says("working");
        self.until("the turn", |s| s.turn().is_some());
        let reply = json!({"type": "assistant", "message": {"model": "m",
            "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 10}}});
        let mut file = fs::File::options();
        let mut file = file
            .create(true)
            .append(true)
            .open(self.transcript())
            .unwrap();
        writeln!(file, "{reply}").unwrap();
        stop();
        self.rex.says("done");
        self.until("the end of the turn", |s| {
            s.turn().is_none() && s.gate_open()
        });
    }
    fn transcript(&self) -> PathBuf {
        self.machine.dir.0.join("c.jsonl")
    }
    fn session<T>(&self, f: impl FnOnce(&Session) -> T) -> T {
        let daemon = self.machine.daemon.as_ref().unwrap();
        daemon.with(|e| Ok(f(e.log().session("s")?))).unwrap()
    }
    fn until(&self, what: &str, done: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !self.session(&done) {
            let journal = || self.machine.journal();
            assert!(Instant::now() < deadline, "no {what}: {}", journal());
            thread::sleep(Duration::from_millis(5));
        }
    }
    /// As `ono hook` tells it.
    fn hook(&self, event: &str, more: Value) {
        let mut payload = json!({"session_id": "c", "hook_event_name": event,
            "transcript_path": self.transcript()});
        let more = more.as_object().unwrap().clone();
        payload.as_object_mut().unwrap().extend(more);
        let stream = UnixStream::connect(ipc::socket(&self.machine.state())).unwrap();
        let hook = Request::Hook {
            harness: Harness::Claude,
            event: event.into(),
            payload: payload.to_string(),
        };
        ipc::send(&stream, &hook).unwrap();
        let answer: Option<Response> = Receiver::new(&stream).receive().unwrap();
        assert!(matches!(answer, Some(Response::Hook { .. })), "{answer:?}");
    }
    /// The worker asks, and has heard of everything until now. Returns once onod has an
    /// answer.
    fn park(&self) -> HostResult {
        let command = HostCommand {
            request: "p".into(),
            session: "s".into(),
            action: Action::Park {
                after: self.session(Session::sequence),
            },
        };
        let daemon = self.machine.daemon.as_ref().unwrap();
        match daemon.command(&command).unwrap() {
            Some(HostReport::HostResult { result, .. }) => result,
            other => panic!("{other:?}"),
        }
    }
    fn refusal(&self) -> String {
        match self.park() {
            HostResult::Failed { reason } => reason,
            HostResult::Ok => panic!("it was closed"),
        }
    }
}

fn still_waits<T>(answer: &ScopedJoinHandle<'_, T>, wait: Duration) {
    thread::sleep(wait);
    assert!(!answer.is_finished(), "it did not wait");
}

#[test]
fn a_finished_tab_is_closed_once_after_a_second_look() {
    let tab = Tab::finished();
    let began = Instant::now();
    assert_eq!(tab.park(), HostResult::Ok);
    assert!(began.elapsed() >= SECOND);
    assert_eq!(tab.rex.closes(), 1);
    // The answer was lost, and the worker asks again. Its tab has ended by then.
    tab.rex.program_ends();
    tab.until("the end", Session::ended);
    assert_eq!(tab.park(), HostResult::Ok);
    assert_eq!(tab.rex.closes(), 1);
}

#[test]
fn a_draft_between_the_looks_keeps_the_tab() {
    let tab = Tab::finished();
    thread::scope(|scope| {
        let answer = scope.spawn(|| tab.refusal());
        still_waits(&answer, SECOND / 2);
        tab.rex
            .shows(drawn(Harness::Claude, "", "half a thought", false));
        assert_eq!(answer.join().unwrap(), "there is text in the composer");
    });
    assert_eq!(tab.rex.closes(), 0);
    assert!(!tab.session(Session::ended));
}

#[test]
fn nothing_is_said_of_a_tab_that_is_out_of_sight() {
    for comes_back in [true, false] {
        let tab = Tab::finished();
        tab.rex.tab_leaves();
        tab.until("its absence", Session::closing);
        thread::scope(|scope| {
            let answer = scope.spawn(|| tab.park());
            still_waits(&answer, SECOND * 3 / 2);
            let expected = if comes_back {
                tab.rex.tab_returns();
                HostResult::Failed {
                    // onod has said how it is.
                    reason: "something has happened in the tab since".into(),
                }
            } else {
                tab.rex.program_ends();
                HostResult::Ok
            };
            assert_eq!(answer.join().unwrap(), expected);
        });
        assert_eq!(tab.rex.closes(), 0);
    }
}

#[test]
fn a_close_without_an_answer_is_not_repeated() {
    let tab = Tab::finished();
    tab.rex.on_close(OnClose::SaysNothing);
    assert_eq!(tab.refusal(), "Rex did not close the tab");
    assert_eq!(tab.rex.closes(), 1);

    let tab = Tab::finished();
    tab.rex.on_close(OnClose::ClosesSilently);
    thread::scope(|scope| {
        let answer = scope.spawn(|| tab.park());
        still_waits(&answer, SECOND * 2);
        tab.rex.program_ends();
        assert_eq!(answer.join().unwrap(), HostResult::Ok);
    });
    assert_eq!(tab.rex.closes(), 1);
}

/// Claude Code writes its transcript after `SessionStart`, so without another hook onod
/// does not know which file that is.
#[test]
fn a_transcript_that_no_hook_has_told_of_is_a_reason() {
    let tab = Tab::new();
    tab.turn(|| {});
    let why = tab.refusal();
    assert!(why.ends_with("it was written without a hook"), "{why}");
}

/// Esc ends a turn, and Claude Code then runs no `Stop` hook. onod holds the tab after it,
/// and the entry of the turn before is gone.
#[test]
fn an_interrupted_turn_after_a_stop_is_a_reason() {
    let tab = Tab::finished();
    assert!(tab.session(|s| s.clean_stop().is_some()));
    tab.rex.says("working");
    tab.until("the turn", |s| s.turn().is_some());
    tab.rex.says("idle");
    tab.until("its end", |s| s.turn().is_none() && s.hold().is_some());
    assert_eq!(tab.refusal(), "the tab is held");
    assert!(tab.session(|s| s.clean_stop().is_none()));
    assert_eq!(tab.rex.closes(), 0);
}
