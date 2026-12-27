//! Replay specs/rex-answers.spock. Spock chooses the stimuli. The worker's
//! answers, daemon log and calls over the socket supply the observations.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/rex_peer.rs"]
mod peer;

use ono_harnesses::event::{BusyState, HostReport, HostResult};
use onod::engine::Finished;
use peer::{Answer, FOCUS, Held, INPUT, Peer};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead},
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Default, Serialize)]
enum First {
    #[default]
    New,
    InFlight,
    Lost,
    Refused,
    Missing,
}
#[derive(Default, Serialize)]
enum Outcome {
    #[default]
    Waiting,
    Unknown,
    Failed,
    Done,
}
impl From<Option<HostReport>> for Outcome {
    fn from(report: Option<HostReport>) -> Self {
        match report {
            None => Self::Unknown,
            Some(HostReport::HostResult { result, .. }) => match result {
                HostResult::Ok => Self::Done,
                HostResult::Failed { .. } => Self::Failed,
            },
            _ => panic!("unexpected delete answer {report:?}"),
        }
    }
}

#[derive(Default, Serialize)]
struct Close {
    first: First,
    result: Outcome,
    other_typed: bool,
    dial_failed: bool,
    exited: bool,
    repeated: bool,
    gap: bool,
    calls: usize,
    sockets: usize,
    #[serde(skip)]
    pending: Option<(Held, JoinHandle<Finished>)>,
}
impl Close {
    fn step(&mut self, peer: &mut Peer, action: &str) {
        match action {
            "begin" => {
                self.pending = Some(peer.start());
                self.first = First::InFlight;
            }
            "other_tab" => peer.other_tab(),
            "no_answer" | "refuses" | "missing" => {
                let (held, work) = self.pending.take().unwrap();
                let (first, answer) = match action {
                    "no_answer" => (First::Lost, Answer::Eof),
                    "refuses" => (First::Refused, Answer::Refuse),
                    _ => (First::Missing, Answer::Missing),
                };
                self.first = first;
                held.answer(answer);
                self.result = peer.engine.complete(work.join().unwrap()).unwrap().into();
            }
            "cannot_reconnect" => {
                peer.seen.lock().unwrap().reject_next = true;
                self.result = peer.again("delete").into();
            }
            "exit" => {
                let held = peer.hold(FOCUS);
                held.answer(Answer::Exit);
                peer.focus().unwrap();
                peer.until(|e| e.log().session("a").unwrap().ended());
                self.exited = true;
            }
            "retry" | "new_command" => {
                self.repeated = true;
                let request = if action == "retry" {
                    "delete"
                } else {
                    "another"
                };
                self.result = peer.again(request).into();
            }
            _ => panic!("{action}"),
        }
        (self.calls, self.sockets) = peer.counts();
        self.gap = peer.engine.status().rex_error.is_some();
        let seen = peer.seen.lock().unwrap();
        self.dial_failed = seen.rejected;
        self.other_typed = seen.pastes == ["block:b"];
    }
}

#[derive(Default, Serialize)]
enum Phase {
    #[default]
    Ready,
    Reading,
    ReadBack,
    Typing,
    KeyBack,
    Broken,
}

#[derive(Default, Serialize)]
struct Wait {
    phase: Phase,
    checks: usize,
    held: u128,
    pastes: usize,
    gap: bool,
    #[serde(skip)]
    waiting: Option<(Held, Instant)>,
    #[serde(skip)]
    elapsed: Duration,
}
impl Wait {
    fn step(&mut self, peer: &mut Peer, action: &str) {
        match action {
            "slow_read" | "slow_key" | "lost_key" => {
                let read = action == "slow_read";
                let held = peer.hold(if read { "session.attach" } else { INPUT });
                let start = Instant::now();
                let state = peer.type_in(if read { "a" } else { "b" });
                self.elapsed = start.elapsed();
                assert_eq!(
                    state,
                    if read {
                        BusyState::RexUnavailable
                    } else {
                        BusyState::Typing
                    }
                );
                let arrived = held.arrived();
                if action == "lost_key" {
                    held.answer(Answer::Eof);
                    peer.until(|e| e.status().rex_error.is_some());
                    let log = peer.log();
                    assert!(
                        log.contains(&format!("lost Rex: {INPUT}: ")) && log.contains("WebSocket"),
                        "{log}"
                    );
                    self.phase = Phase::Broken;
                } else {
                    self.waiting = Some((held, arrived));
                    self.phase = if read { Phase::Reading } else { Phase::Typing };
                }
            }
            "check_tab" => {
                let start = Instant::now();
                let state = peer.type_in(["c", "d", "e"][self.checks]);
                self.elapsed += start.elapsed();
                assert_eq!(state, BusyState::RexUnavailable);
                self.checks += 1;
            }
            "read_returns" | "key_returns" => {
                let (held, since) = self.waiting.take().unwrap();
                if !held.saved(since) {
                    peer.until(|e| e.status().rex_error.is_some());
                }
                self.phase = if action == "read_returns" {
                    Phase::ReadBack
                } else {
                    Phase::KeyBack
                };
            }
            "silent_read" => {
                let _silence = peer.hold(FOCUS);
                // Like daemon::focus, wait on the driver outside the engine.
                let start = Instant::now();
                let error = peer.focus().unwrap_err();
                let elapsed = start.elapsed();
                peer.until(|e| e.status().rex_error.is_some());
                assert!(
                    (Duration::from_secs(15)..Duration::from_secs(20)).contains(&elapsed),
                    "{elapsed:?}"
                );
                let log = peer.log();
                assert!(
                    log.contains(&format!("lost Rex: {FOCUS}: timed out after 15s")),
                    "{error}: {log}"
                );
                self.phase = Phase::Broken;
                self.elapsed = Duration::ZERO;
            }
            _ => panic!("{action}"),
        }
        // Count half seconds inside the synchronous engine operations, rounded
        // once across all three waiters. Exclude time driving the peer.
        self.held = (self.elapsed.as_millis() + 250) / 500;
        self.gap = peer.engine.status().rex_error.is_some();
        self.pastes = peer.seen.lock().unwrap().pastes.len();
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}

#[derive(Serialize)]
#[serde(untagged)]
enum State {
    Close(Close),
    Wait(Wait),
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: State,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = std::env::args().nth(1).unwrap();
    let mut run = None;
    for line in io::stdin().lock().lines() {
        match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                let state = match model.as_str() {
                    "close_answers" => State::Close(Close::default()),
                    "rex_answers" | "key_breaks" => State::Wait(Wait::default()),
                    _ => panic!("{model}"),
                };
                run = Some((
                    Reply {
                        outcome: "took",
                        state,
                    },
                    Peer::new(),
                ));
            }
            Request::Step { action } => {
                let (reply, peer) = run.as_mut().unwrap();
                match &mut reply.state {
                    State::Close(c) => c.step(peer, action.trim_start_matches("Close::")),
                    State::Wait(w) => w.step(peer, action.trim_start_matches("Wait::")),
                }
            }
        }
        let (reply, _) = run.as_ref().unwrap();
        println!("{}", serde_json::to_string(reply)?);
    }
    Ok(())
}
