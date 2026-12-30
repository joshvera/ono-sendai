//! Spock stdio adapter for drive/agy-start.spock. Rex and the clock are simulated. How far a
//! start has come is not in the state, only what follows from it.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::*;
use ono_rex::{Change, RecordId, Removal, Status};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead};

type Failure = Box<dyn std::error::Error>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Argument>,
    },
    Quit,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Argument {
    Is(bool),
    Says(Says),
    Rex(AtDeadline),
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
enum Says {
    Nothing,
    Idle,
    Working,
    Blocked,
    Done,
    Failed,
}

/// What Rex does when it is asked at the deadline.
#[derive(Deserialize, Clone, Copy, PartialEq)]
enum AtDeadline {
    Answers,
    Lags,
    IsSilent,
}

#[derive(Clone, Copy)]
enum Fixture {
    Prompted,
    Bare,
    AnotherHarness,
}

impl Fixture {
    fn named(name: &str) -> Option<Self> {
        match name {
            "agy_start" | "agy_waits" | "agy_answers_late" | "agy_asks" => Some(Self::Prompted),
            "a_start_without_a_prompt" => Some(Self::Bare),
            "another_harness" => Some(Self::AnotherHarness),
            _ => None,
        }
    }
    fn open(self) -> Host {
        let prompt = Some("Review the branch.");
        match self {
            Self::Prompted => Host::launched(Harness::Agy, prompt),
            Self::Bare => Host::launched(Harness::Agy, None),
            // Claude Code has a hold of its own after an Esc.
            Self::AnotherHarness => Host::launched(Harness::Codex, prompt),
        }
    }
}

#[derive(Serialize, Clone, Copy)]
enum Told {
    Began,
    Completed,
    Errored,
    Interrupted,
    Unknown,
    Asks,
    AsksNoMore,
    Ready,
    Ended,
    Stranded,
}

impl Told {
    fn of(event: &Lifecycle) -> Result<Self, Failure> {
        Ok(match event {
            Lifecycle::Working => Self::Began,
            Lifecycle::TurnEnded { outcome, .. } => match outcome {
                Outcome::Completed => Self::Completed,
                Outcome::Errored => Self::Errored,
                Outcome::Interrupted => Self::Interrupted,
                Outcome::Unknown => Self::Unknown,
            },
            Lifecycle::Blocked { .. } => Self::Asks,
            Lifecycle::Unblocked { .. } => Self::AsksNoMore,
            Lifecycle::Ready => Self::Ready,
            Lifecycle::Ended { stranded: true, .. } => Self::Stranded,
            Lifecycle::Ended { .. } => Self::Ended,
            other => return Err(format!("unexpected event {other:?}").into()),
        })
    }
}

#[derive(Serialize, Clone, Copy, PartialEq)]
enum Answer {
    Silence,
    Typed,
    IsStarting,
    IsWorking,
    IsBlocked,
    Pressed,
    Unavailable,
    Again,
    IsOver,
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

#[derive(Serialize, Clone)]
struct View {
    turn: bool,
    stopped: bool,
    gate: bool,
    typed: bool,
    ended: bool,
    answer: Answer,
    told: Vec<Told>,
    asked: bool,
}

struct Driver {
    fixture: Fixture,
    host: Host,
    /// The last report that onod has handled, and one on its way.
    view: Says,
    late: Option<Says>,
    attempts: usize,
    seen: View,
}

impl Driver {
    fn new(fixture: Fixture) -> Self {
        Self {
            fixture,
            host: fixture.open(),
            view: Says::Nothing,
            late: None,
            attempts: 0,
            seen: View {
                turn: false,
                stopped: false,
                gate: false,
                typed: false,
                ended: false,
                answer: Answer::Silence,
                told: vec![],
                asked: false,
            },
        }
    }

    fn goes_on(&self) -> bool {
        !self.seen.typed && !self.seen.ended
    }

    fn may_say(&self, says: Says) -> bool {
        let is_taken_away = says == Says::Nothing;
        self.late.is_none()
            && (!is_taken_away || matches!(self.view, Says::Working | Says::Blocked))
    }

    /// Rex says it, and onod has yet to hear of it.
    fn queue(&mut self, says: Says) {
        let status = match says {
            Says::Nothing => {
                self.host.tab.records.remove(&RecordId::Main);
                let (record, why) = (RecordId::Main, Removal::ByRex);
                let gone = Change::Removed { record, why };
                self.host.tab.pending.push_back(gone);
                self.late = Some(says);
                return;
            }
            Says::Idle => Status::Idle,
            Says::Working => Status::Working,
            Says::Blocked => Status::Blocked {
                kind: "permission".into(),
            },
            Says::Done => Status::Done,
            Says::Failed => Status::Error,
        };
        self.host.queue(RecordId::Main, status);
        self.late = Some(says);
    }

    fn deliver(&mut self) -> Result<Answer, Failure> {
        self.attempts += 1;
        let pastes = self.host.tab.pastes.len();
        let result = self.host.send(&format!("a{}", self.attempts));
        let is_typed = self.host.tab.pastes.len() > pastes;
        match result {
            DeliveryResult::Busy { state } if is_typed == (state == BusyState::Typing) => {
                Ok(match state {
                    BusyState::Typing => Answer::Typed,
                    BusyState::Starting => Answer::IsStarting,
                    BusyState::Working => Answer::IsWorking,
                    BusyState::Blocked => Answer::IsBlocked,
                    other => return Err(format!("busy with {other:?}").into()),
                })
            }
            // Only a fault gets here. No rule of the model has such an answer.
            _ => Ok(Answer::Silence),
        }
    }

    fn stop(&mut self, turn: &str) -> Result<Answer, Failure> {
        let escapes = self.host.tab.escapes;
        let result = self.host.stop(turn);
        let is_pressed = self.host.tab.escapes > escapes;
        Ok(match result {
            StopResult::Sent if is_pressed => Answer::Pressed,
            StopResult::Sent => Answer::Again,
            StopResult::AlreadyOver | StopResult::Lost => Answer::IsOver,
            StopResult::Blocked => Answer::IsBlocked,
            StopResult::Unavailable => Answer::Unavailable,
            StopResult::Uncertain => return Err("nobody knows of the Esc".into()),
        })
    }

    fn time_passes(&mut self, ms: u64, rex: AtDeadline) {
        let tab = &mut self.host.tab;
        tab.timeout = rex == AtDeadline::IsSilent;
        // What onod reads then is newer than all that it has been told.
        let is_behind = rex == AtDeadline::Lags;
        let on_its_way = is_behind.then(|| std::mem::take(&mut tab.pending));
        self.host.tick(ms);
        self.host.tab.timeout = false;
        if let Some(pending) = on_its_way {
            self.host.tab.pending = pending;
        }
    }

    fn step(&mut self, action: &str, args: &[Argument]) -> Result<bool, Failure> {
        if action == "another_tab_opens" {
            let may = self.seen.gate || !self.goes_on();
            if may {
                *self = Self::new(self.fixture);
            }
            return Ok(may);
        }
        if !self.goes_on() {
            return Ok(false);
        }
        let events = self.host.s().events().len();
        let mut answer = Answer::Silence;
        let mut asked = false;
        match (action, args) {
            ("rex_says", [Argument::Says(says)]) if self.may_say(*says) => {
                self.queue(*says);
                self.host.flush();
            }
            ("rex_will_say", [Argument::Says(says)]) if self.may_say(*says) => self.queue(*says),
            ("the_report_comes", []) if self.late.is_some() => self.host.flush(),
            ("a_task_reports", []) if self.late.is_none() => {
                let task = RecordId::Named("task".into());
                self.host.queue(task, Status::Working);
                self.host.flush();
            }
            ("exits", []) => {
                self.host.flush();
                let (exit_code, error) = (0, None);
                let exit = Change::ChildExited { exit_code, error };
                self.host.log.change("s", exit, &self.host.time)?;
            }
            ("time_passes", [Argument::Is(long), Argument::Rex(rex)]) => {
                let reads = self.host.tab.reads;
                self.time_passes(if *long { 15_000 } else { 5_000 }, *rex);
                asked = self.host.tab.reads > reads;
            }
            ("onod_loses_rex", []) => {
                self.host.log.gap("s")?;
                self.host.tab.pending.clear();
                self.host.read();
            }
            ("onod_starts_again", []) => {
                let host = std::mem::replace(&mut self.host, self.fixture.open());
                self.host = host.reopen();
                self.host.tab.pending.clear();
                self.host.read();
            }
            ("deliver", []) if self.late != Some(Says::Nothing) => answer = self.deliver()?,
            ("stop_comes", []) => {
                let Some(turn) = self.host.s().turn().map(str::to_owned) else {
                    return Ok(false);
                };
                answer = self.stop(&turn)?;
            }
            _ => return Ok(false),
        }
        if self.host.tab.pending.is_empty() {
            self.view = self.late.take().unwrap_or(self.view);
        }
        let s = self.host.s();
        let news = s.events().iter().skip(events).map(|e| Told::of(&e.event));
        self.seen = View {
            turn: s.turn().is_some(),
            stopped: s.turn().and_then(|turn| s.stop_answer(turn)) == Some(StopResult::Sent),
            gate: s.gate_open(),
            typed: answer == Answer::Typed,
            ended: s.ended(),
            answer,
            told: news.collect::<Result<_, _>>()?,
            asked,
        };
        Ok(true)
    }
}

fn main() -> Result<(), Failure> {
    let name = std::env::args().nth(1).ok_or("which model?")?;
    let fixture = Fixture::named(&name).ok_or("no such model")?;
    let mut driver = Driver::new(fixture);
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                driver = Driver::new(fixture);
                true
            }
            Request::Step { action, args } => {
                driver.step(action.rsplit("::").next().unwrap_or(&action), &args)?
            }
        };
        let reply = Reply {
            outcome: if took { "took" } else { "refused" },
            state: driver.seen.clone(),
        };
        println!("{}", serde_json::to_string(&reply)?);
    }
    Ok(())
}
