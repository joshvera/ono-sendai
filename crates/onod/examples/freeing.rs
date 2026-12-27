//! The adapter for `drive/freeing.spock`: what frees a tab after a turn, without a clear.
//! The log is onod's own, and Rex, the composer and the clock are those of the tests.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::Harness;
use ono_rex::Status;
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
            frees: s.frees_itself(),
            taken: receipt.is_some_and(|r| matches!(r, Receipt::Taken | Receipt::Confirmed { .. })),
            enters: h.tab.pastes.len() as u32 + h.tab.enters,
        }
    }
    /// Whether the action was possible.
    fn act(mut self, action: &str) -> (Self, bool) {
        let View {
            slot,
            text,
            taken,
            enters,
            ..
        } = self.view();
        let h = &mut self.host;
        match action {
            "paste" | "paste_unsent" if enters == 0 => {
                h.tab.swallows = action == "paste_unsent";
                h.send("a");
                h.tab.swallows = false;
            }
            "a_turn_ends_with_done" | "a_turn_fails" => {
                h.report(Status::Working);
                h.report(if action == "a_turn_fails" {
                    Status::Error
                } else {
                    Status::Done
                });
            }
            // The first is due five seconds after the paste, and nothing here takes time before.
            "second_enter" if slot == 1 && text && enters == 1 => h.tick(5000),
            "onod_gives_up" if slot == 1 && !text => {
                h.tick(5000);
                // After the first Enter it looks once more, five seconds after the composer was empty.
                if matches!(h.s().slot(), Slot::Typing { .. }) {
                    h.tick(5000)
                }
            }
            "prompt_comes_late" if matches!(slot, 1 | 3) && !text && !taken => {
                h.log
                    .late_prompt("s", &typed_text("a"), &mut h.tab, &h.time)
                    .unwrap();
            }
            "person_types" if slot >= 2 && !text => h.tab.composer = "a draft".into(),
            "person_deletes_it" if slot >= 2 && text => h.tab.composer.clear(),
            "onod_restarts" => {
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
