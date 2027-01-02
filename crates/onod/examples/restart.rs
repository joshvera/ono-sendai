//! Spock stdio adapter for drive/restart.spock. The state is what the host was told and did,
//! and the answers of onod's own calls.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::{Moment, event::*};
use ono_rex::{RecordId, Status};
use onod::{
    config::{Config, HarnessConfig},
    delivery::Unrest,
    ipc::{Holder, Outcome, Recovery},
    process::ProcessIdentity,
    restarted::{Closing, Finish, Reopening, Restarted, Successor, close_for_restart, not_closed},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead},
    os::unix::{fs::PermissionsExt, net::UnixStream},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

#[derive(Serialize, Clone, Default)]
struct View {
    turn: bool,
    job: bool,
    asks: bool,
    draft: bool,
    prompted: bool,
    held: bool,
    moved: bool,
    written: bool,
    hooked: bool,
    elsewhere: bool,
    look: u8,
    refused: bool,
    answer: u8,
    told: bool,
    left: bool,
    kept: bool,
    closed: bool,
    said: u8,
    worker: u8,
    open: bool,
    claims: bool,
    failed: bool,
    independent: bool,
    holds: u8,
    finish: u8,
    named: bool,
    followed: bool,
}

const CONVERSATION: &str = "c";
const HOOKS: &str = "ono hook --harness claude --event Stop";

/// A close of the host's session, during whose last look its shell may start to work.
struct Close<'a> {
    host: &'a mut Host,
    work_starts: bool,
    started: bool,
    leaving: Option<UnixStream>,
    closed: bool,
}

impl Closing for Close<'_> {
    type Done = ();

    fn look(&mut self) -> io::Result<Option<Unrest>> {
        let h = &mut *self.host;
        h.log.unrest("s", &mut h.tab, &h.time)
    }

    fn hear(&mut self) -> io::Result<()> {
        drop(self.leaving.take());
        if self.work_starts {
            self.started = true;
            let shell = RecordId::Named("shell".into());
            self.host.queue(shell, Status::Working);
            self.host.flush();
        }
        Ok(())
    }

    fn known(&mut self) -> io::Result<Option<Unrest>> {
        self.host.log.unrest_known("s", &self.host.time)
    }

    fn close(&mut self) -> io::Result<()> {
        self.closed = true;
        Ok(())
    }
}

fn answer(worker: u8) -> Restarted {
    let (role, error) = match worker {
        1 => (Holder::Other, Some("reopened as a worker")),
        2 => (Holder::Vacant, Some("reopened as a worker")),
        3 | 4 => (Holder::Vacant, Some("Use projects_role to fill eng.")),
        _ => (Holder::New, None),
    };
    Restarted {
        successor: Some("t".into()),
        role,
        recovery: match worker {
            3 => Recovery::WorkerGuided,
            4 => Recovery::Unverified,
            _ => Recovery::Orchestrator,
        },
        apply_failed: false,
        error: error.map(str::to_owned),
    }
}

fn older(worker: u8) -> Restarted {
    Restarted {
        recovery: Recovery::Unverified,
        ..answer(worker)
    }
}

fn told(view: &View, how: Successor) -> View {
    report(view, how, answer(view.worker), [])
}

/// Replay the worker's decisions while the tab is opening, then report its arrival.
fn report(
    view: &View,
    mut how: Successor,
    applied: Restarted,
    lookups: impl IntoIterator<Item = Result<Restarted, String>>,
) -> View {
    let mut outcome = Outcome {
        session: "s".into(),
        project_id: "p".into(),
        project_name: "p".into(),
        successor: None,
        closed: true,
        opened: false,
        role: Holder::Unknown,
        recovery: Recovery::Unverified,
        error: None,
    };
    let mut pending = Reopening::new(&mut outcome, applied);
    for lookup in lookups {
        if !pending.refresh(lookup) {
            how = Successor::Gone;
            break;
        }
    }
    pending.arrived(how);
    let error = outcome.error.as_deref().unwrap_or_default();
    View {
        open: outcome.opened,
        failed: outcome.error.is_some(),
        independent: error.contains("apply failed") || error.contains("timeout"),
        named: outcome.successor.is_some(),
        claims: error.contains("reopened") || error.contains("projects_role"),
        holds: match outcome.role {
            Holder::New => 0,
            Holder::Other => 1,
            Holder::Vacant => 2,
            Holder::Same | Holder::Unknown => 3,
        },
        finish: match outcome.finish() {
            Finish::Nothing => 0,
            Finish::Wake => 1,
            Finish::Assign(_) => 2,
            Finish::WakeThenAssign => 3,
        },
        ..view.clone()
    }
}

struct Driver {
    host: Host,
    agy: Host,
    seen: View,
}

impl Driver {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let mut host = Host::new(Harness::Claude);
        host.report(Status::Idle);
        let conversation = serde_json::from_value(serde_json::json!({
            "id": CONVERSATION, "transcript": host.dir.0.join("transcript.jsonl"),
        }))?;
        host.log
            .converse("s", conversation, &Moment::Start, false)?;
        host.log.drain_reports();
        // What an open needs: the hooks, and the program on the PATH.
        fs::write(host.dir.0.join("hooks.json"), HOOKS)?;
        let program = host.dir.0.join("claude");
        fs::write(&program, "#!/bin/sh\n")?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        let mut agy = Host::new(Harness::Agy);
        agy.tab.harness = Some(Harness::Agy);
        agy.report(Status::Done);
        let seen = View {
            hooked: true,
            ..View::default()
        };
        Ok(Self { host, agy, seen })
    }

    fn readies(&self) -> usize {
        let events = self.host.s().events().iter();
        events.filter(|e| e.event == Lifecycle::Ready).count()
    }

    fn step(&mut self, action: &str) -> Result<&'static str, Box<dyn std::error::Error>> {
        let mut next = View {
            look: 0,
            refused: false,
            answer: 0,
            told: false,
            kept: false,
            closed: false,
            said: 0,
            open: false,
            claims: false,
            failed: false,
            independent: false,
            holds: 0,
            finish: 0,
            named: false,
            ..self.seen.clone()
        };
        let h = &mut self.host;
        match action {
            "agent_prompts" => {
                h.log
                    .hook("s", Moment::AgentPrompt, None, &mut h.tab, &h.time)?;
                next.prompted = true;
            }
            "agy_leaves_work" | "agy_finishes" | "agy_prompts" => {
                let agy = &mut self.agy;
                let moment = match action {
                    "agy_prompts" => Moment::Prompt,
                    _ => Moment::Stopped {
                        background: action == "agy_leaves_work",
                    },
                };
                agy.log.hook("s", moment, None, &mut agy.tab, &agy.time)?;
                if action != "agy_prompts" {
                    next.left = action == "agy_leaves_work";
                }
            }
            "agy_looks" => {
                let agy = &mut self.agy;
                let found = agy.log.unrest("s", &mut agy.tab, &agy.time)?;
                next.kept = found == Some(Unrest::Background);
            }
            "close_as_work_starts" if next.job => return Ok("refused"),
            "close" | "close_as_work_starts" | "close_as_caller_leaves" => {
                let (stream, caller) = UnixStream::pair()?;
                stream.set_nonblocking(true)?;
                let work_starts = action == "close_as_work_starts";
                let close = &mut Close {
                    host: h,
                    work_starts,
                    started: false,
                    leaving: if action == "close_as_caller_leaves" {
                        Some(caller)
                    } else {
                        None
                    },
                    closed: false,
                };
                close_for_restart(close, &stream)?;
                next.closed = close.closed;
                next.job |= close.started;
            }
            "rex_was_gone" | "it_had_ended" => {
                let result = match action {
                    "rex_was_gone" => HostResult::Failed {
                        reason: "Rex is not connected".into(),
                    },
                    _ => HostResult::Ok,
                };
                let report = HostReport::HostResult {
                    request: "r".into(),
                    session: "s".into(),
                    result,
                };
                next.said = if not_closed(&report) == "Rex is not connected" {
                    1
                } else {
                    2
                };
            }
            "the_worker_says_it_has_the_role" => next.worker = 0,
            "the_worker_says_another_has" => next.worker = 1,
            "the_worker_says_nobody_has" => next.worker = 2,
            "the_worker_guides_recovery" => next.worker = 3,
            "recovery_is_not_confirmed" => next.worker = 4,
            "older_worker_confirms_return" => {
                next = report(&next, Successor::Up, older(0), [Ok(older(1)), Ok(older(0))]);
            }
            "older_worker_confirms_vacancy" => {
                next = report(&next, Successor::Up, answer(2), [Ok(older(2))]);
            }
            "older_worker_supersedes_guidance" => {
                next = report(&next, Successor::Up, answer(3), [Ok(older(0))]);
            }
            "worker_finds_a_replacement" => {
                let replacement = Restarted {
                    successor: Some("other".into()),
                    ..answer(2)
                };
                next = report(&next, Successor::Up, answer(2), [Ok(replacement)]);
            }
            "apply_failed_before_refresh" => {
                let refused = Restarted {
                    apply_failed: true,
                    error: Some("apply failed".into()),
                    ..answer(0)
                };
                next = report(&next, Successor::Up, refused, [Ok(older(0))]);
            }
            "last_lookup_failed" => {
                next = report(&next, Successor::Up, answer(3), [Err("timeout".into())]);
            }
            "the_tab_is_up" => next = told(&next, Successor::Up),
            "the_tab_waits" => next = told(&next, Successor::Waits(BusyState::Starting)),
            "nothing_is_heard_of_the_agent" => next = told(&next, Successor::Unheard),
            "rex_says_nothing_of_the_tab" => next = told(&next, Successor::Opening),
            "no_open_has_come" => next = told(&next, Successor::NotYet),
            "the_tab_is_gone" => next = told(&next, Successor::Gone),
            "person_prompts" if !next.turn && !next.held => {
                h.tab.composer.clear();
                h.hook("go on");
                h.report(Status::Working);
                (next.turn, next.prompted, next.draft) = (true, true, false);
            }
            "turn_ends" if next.turn => {
                let stopped = Moment::Stopped { background: false };
                h.log.hook("s", stopped, None, &mut h.tab, &h.time)?;
                h.report(Status::Done);
                next.turn = false;
            }
            "job_starts" if !next.job => {
                h.queue(RecordId::Named("shell".into()), Status::Working);
                h.flush();
                next.job = true;
            }
            "job_ends" if next.job => {
                h.queue(RecordId::Named("shell".into()), Status::Done);
                h.flush();
                next.job = false;
            }
            "a_question_opens" if !next.asks => {
                let kind = "permission".into();
                h.queue(RecordId::Named("ask".into()), Status::Blocked { kind });
                h.flush();
                next.asks = true;
            }
            "the_question_is_answered" if next.asks => {
                h.queue(RecordId::Named("ask".into()), Status::Done);
                h.flush();
                next.asks = false;
            }
            "person_types" if !next.draft => {
                h.tab.composer = "half a thought".into();
                next.draft = true;
            }
            "person_clears" if next.draft => {
                h.tab.composer.clear();
                next.draft = false;
            }
            "five_seconds" => {
                h.time.0 += 5000;
                next.prompted = false;
            }
            "hold" if !next.held => {
                h.log.hold_for_restart("s", true)?;
                next.held = true;
            }
            "release" if next.held => {
                let before = self.readies();
                self.host.log.hold_for_restart("s", false)?;
                next.told = self.readies() > before;
                next.held = false;
            }
            "deliver" if next.held && !next.turn && !next.job && !next.asks && !next.draft => {
                let held = DeliveryResult::Busy {
                    state: BusyState::Closing,
                };
                next.answer = u8::from(h.send("a") == held);
            }
            "look_at_the_tab" => {
                next.look = match h.log.unrest("s", &mut h.tab, &h.time)? {
                    None => 1,
                    Some(Unrest::Busy(BusyState::Working)) => 2,
                    Some(Unrest::Composer | Unrest::Busy(BusyState::Composer)) => 3,
                    Some(Unrest::JustPrompted) => 4,
                    Some(Unrest::Busy(BusyState::Blocked)) => 5,
                    Some(other) => return Err(format!("unexpected: {other}").into()),
                };
            }
            "onod_follows_it_to_the_background" if !next.followed => {
                let agent = ProcessIdentity::of(std::process::id()).ok_or("no process")?;
                h.log.goes_on_in("s", agent)?;
                next.followed = true;
            }
            "the_tab_takes_it_back" if next.followed => {
                h.log.goes_on_in_its_tab("s")?;
                next.followed = false;
            }
            "conversation_moves" if !next.moved => {
                let records = h.dir.0.join("sessions");
                fs::create_dir_all(&records)?;
                let pid = std::process::id();
                let record = serde_json::json!({
                    "pid": pid, "sessionId": CONVERSATION, "parkedJobId": "3342c65f",
                });
                fs::write(records.join(format!("{pid}.json")), record.to_string())?;
                next.moved = true;
            }
            "transcript_is_written" if !next.written => {
                fs::write(h.dir.0.join("transcript.jsonl"), "{}\n")?;
                next.written = true;
            }
            "transcript_is_deleted" if next.written => {
                fs::remove_file(h.dir.0.join("transcript.jsonl"))?;
                next.written = false;
            }
            "settings_are_rewritten" => {
                next.hooked = !next.hooked;
                let text = if next.hooked { HOOKS } else { "{}" };
                fs::write(h.dir.0.join("hooks.json"), text)?;
            }
            "hooks_are_installed_elsewhere" => next.elsewhere = !next.elsewhere,
            "may_restart" => {
                let dir = h.dir.0.clone();
                let entry = HarnessConfig {
                    config_dir: if next.elsewhere {
                        dir.join("other")
                    } else {
                        dir.clone()
                    },
                    hooks: dir.join("hooks.json"),
                };
                let config = Config {
                    harnesses: [("claude".to_owned(), entry)].into(),
                    path: Some(dir.display().to_string()),
                    ..Config::default()
                };
                next.refused = h.s().reopen_refusal(&config).is_some();
            }
            _ => return Ok("refused"),
        }
        self.seen = next;
        Ok("took")
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut driver = Driver::new()?;
    for line in io::stdin().lock().lines() {
        let outcome = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                driver = Driver::new()?;
                "took"
            }
            Request::Step { action } => {
                driver.step(action.rsplit("::").next().unwrap_or(&action))?
            }
        };
        let state = driver.seen.clone();
        println!("{}", serde_json::to_string(&Reply { outcome, state })?);
    }
    Ok(())
}
