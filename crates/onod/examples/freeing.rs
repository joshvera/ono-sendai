//! The adapter for `drive/freeing.spock`: what frees a tab after a turn, without a clear.
//! The log is onod's own, and Rex, the composer and the clock are those of the tests.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::Harness;
use ono_rex::{Change, RecordId, Removal, Status};
use onod::delivery::{Receipt, Slot};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead};

struct Driver {
    host: Host,
}

#[derive(Serialize)]
struct View {
    slot: u8,
    text: bool,
    frees: bool,
    taken: bool,
    enters: u32,
    agent: u8,
    second: bool,
}

fn job() -> RecordId {
    RecordId::Named("shell".into())
}

impl Driver {
    fn new() -> Self {
        let mut host = Host::new(Harness::Claude);
        host.report(Status::Idle);
        Self { host }
    }
    fn view(&self) -> View {
        let h = &self.host;
        let s = h.s();
        let receipt = s.receipt(&key());
        View {
            slot: match s.slot() {
                Slot::Free => 0,
                Slot::Typing { .. } => 1,
                Slot::Submitted { .. } => 2,
                Slot::Unconfirmed(_) | Slot::Dirty(_) => 3,
            },
            text: !h.tab.composer.is_empty(),
            // It is about the attempt that has the tab.
            frees: *s.slot() != Slot::Free && s.frees_itself(),
            taken: receipt.is_some_and(|r| matches!(r, Receipt::Taken | Receipt::Confirmed { .. })),
            enters: h.tab.pastes.len() as u32 + h.tab.enters,
            agent: match h.tab.records.get(&RecordId::Main).map(|r| &r.status) {
                Some(Status::Working) => 1,
                Some(Status::Resting) => 2,
                _ => 0,
            },
            second: h.tab.pastes.len() > 1,
        }
    }
    /// Whether the action was possible.
    fn act(mut self, action: &str) -> (Self, bool) {
        let View {
            slot,
            text,
            taken,
            enters,
            agent,
            second,
            ..
        } = self.view();
        let h = &mut self.host;
        match action {
            "paste" | "paste_unsent" if enters == 0 && agent == 0 => {
                h.tab.swallows = action == "paste_unsent";
                h.send("a");
                h.tab.swallows = false;
            }
            "paste_again" if slot == 0 && enters > 0 && !second && agent == 0 && !text => {
                h.send("b");
            }
            "agent_works" if agent == 0 => h.report(Status::Working),
            "agent_rests_beside_a_job" if agent == 1 => {
                h.queue(job(), Status::Working);
                h.flush();
                h.report(Status::Resting);
            }
            "turn_ends_with_done" | "turn_fails" if agent != 0 => {
                if h.tab.records.remove(&job()).is_some() {
                    let ended = Change::Removed {
                        record: job(),
                        why: Removal::Cleared,
                    };
                    h.log.change("s", ended, &h.time).unwrap();
                }
                h.report(if action == "turn_fails" {
                    Status::Error
                } else {
                    Status::Done
                });
            }
            // The first is due five seconds after the paste, and nothing here takes time before.
            "second_enter" if slot == 1 && text && enters == 1 && agent == 0 => h.tick(5000),
            "onod_gives_up" if slot == 1 && !text && agent != 1 => {
                h.tick(5000);
                // After the first Enter it looks once more, five seconds after the composer was empty.
                if matches!(h.s().slot(), Slot::Typing { .. }) {
                    h.tick(5000)
                }
            }
            "prompt_comes_late"
                if matches!(slot, 1 | 3) && !text && !taken && !second && agent != 2 =>
            {
                h.log
                    .late_prompt("s", &typed_text("a"), &mut h.tab, &h.time)
                    .unwrap();
            }
            "person_types" if slot >= 2 && !text => h.tab.composer = "a draft".into(),
            "person_deletes_it" if slot >= 2 && text => h.tab.composer.clear(),
            "onod_restarts" if agent == 0 => {
                self.host = self.host.reopen();
                self.host.read();
            }
            "onod_looks" if slot >= 2 => h.seconds(8),
            _ => return (self, false),
        }
        (self, true)
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Told {
    Reset,
    Step { action: String },
    Quit,
}
#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut driver = Driver::new();
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Told::Quit => break,
            Told::Reset => {
                driver = Driver::new();
                true
            }
            Told::Step { action } => {
                let (next, took) = driver.act(action.strip_prefix("Tab::").unwrap_or(&action));
                driver = next;
                took
            }
        };
        let outcome = if took { "took" } else { "refused" };
        let state = driver.view();
        println!("{}", serde_json::to_string(&Reply { outcome, state })?);
    }
    Ok(())
}
