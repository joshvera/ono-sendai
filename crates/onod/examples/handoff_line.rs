//! Drives the first session rule in specs/handoff-line.spock. Rex is represented
//! by the gap between Opens::start and Log::place. The daemon, log and files are real.
//! The rollback action reproduces an older daemon's unlink without a note.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Directory;
use ono_harnesses::event::{Harness, HostResult};
use ono_rex::OpenedAs;
use onod::{
    decision::{Decisions, Restarts},
    delivery::Place,
    engine::{Engine, Settings},
    handoff::adapter::ProjectAdapters,
    log::Log,
    names::Names,
    opens::Opens,
    process::ProcessIdentity,
    requests::Plan,
    worker::link::Approvals,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Way>,
    },
    Quit,
}

#[derive(Deserialize)]
enum Way {
    Sweep,
    Timeout,
    Refusal,
}

#[derive(Serialize)]
struct Answer {
    outcome: &'static str,
    state: View,
}

#[derive(Serialize)]
struct View {
    a: bool,
    a_note: bool,
    opening_b: bool,
    b: bool,
    b_note: bool,
    b_first: u8,
    opening_c: bool,
    c: bool,
    c_first: u8,
    circle: bool,
    circle_known: bool,
}

struct Driver {
    log: Log,
    opens: Opens,
    dir: Directory,
}

impl Driver {
    fn new() -> io::Result<Self> {
        let dir = Directory::create();
        fs::create_dir(dir.0.join("sessions"))?;
        let mut d = Self::open(dir)?;
        d.place("a", None)?;
        d.log.adopt("a", Names::adopted(None, None))?;
        d.log.leave("a")?;
        d.start("b", "a")?;
        Ok(d)
    }

    fn open(dir: Directory) -> io::Result<Self> {
        let log = Log::open(dir.0.join("sessions"))?;
        let opens = Opens::open(&dir.0, "onod", &log)?;
        Ok(Self { log, opens, dir })
    }

    fn start(&mut self, id: &str, before: &str) -> io::Result<()> {
        let plan = Plan {
            harness: Harness::Claude,
            cwd: self.dir.0.clone(),
            config_dir: self.dir.0.clone(),
            resumed_from: Some(before.into()),
            inherited: None,
            label: None,
            key: format!("open-{id}"),
            opened_as: OpenedAs::Tab,
            sent_ms: 1,
            instance: "rex".into(),
            effort_only: false,
            start: None,
            report_tool: false,
        };
        self.opens.start(id, id, plan)
    }

    fn place(&mut self, id: &str, resumed_from: Option<String>) -> io::Result<()> {
        let place = Place {
            tab: format!("session:home/block:{id}"),
            cwd: self.dir.0.clone(),
            config_dir: Some(self.dir.0.clone()),
            resumed_from,
            by_hand: (id == "a").then_some(ProcessIdentity {
                pid: 41,
                started: 1,
            }),
            effort_only: false,
            report_tool: false,
        };
        self.log
            .place(id, Harness::Claude, "boot", place, Names::default(), None)
    }

    fn finish(&mut self, id: &str) -> io::Result<()> {
        let plan = self.opens.plan(id).ok_or(io::ErrorKind::NotFound)?;
        self.place(id, plan.resumed_from.clone())?;
        self.opens.finish(id, id, &HostResult::Ok)
    }

    fn acknowledge(&mut self, id: &str) -> io::Result<()> {
        let events = self.log.session(id)?.events().clone();
        for event in events {
            self.log.acknowledge(id, &event.id)?;
        }
        Ok(())
    }

    fn view(&self) -> io::Result<View> {
        let has = |id| self.log.session(id).is_ok();
        let first = |id| -> io::Result<u8> {
            if !has(id) {
                return Ok(0);
            }
            Ok(match self.log.first_session(id)?.as_deref() {
                None => 0,
                Some("a") => 1,
                Some("b") => 2,
                Some(_) => 3,
            })
        };
        let files = self.dir.0.join("sessions");
        Ok(View {
            a: has("a"),
            a_note: files.join("61.first").is_file(),
            opening_b: self.opens.plan("b").is_some(),
            b: has("b"),
            b_note: files.join("62.first").is_file(),
            b_first: first("b")?,
            opening_c: self.opens.plan("c").is_some(),
            c: has("c"),
            c_first: first("c")?,
            circle: has("x"),
            circle_known: first("x")? != 0,
        })
    }

    fn step(mut self, action: &str, args: &[Way]) -> io::Result<(Self, &'static str)> {
        let action = action.strip_prefix("Line::").unwrap_or(action);
        let v = self.view()?;
        match (action, args) {
            ("b_opens", []) if v.opening_b => {
                self.finish("b")?;
                self.log.leave("b")?;
                self.start("c", "b")?;
            }
            ("c_opens", []) if v.opening_c => self.finish("c")?,
            ("forget_a", [way]) if v.a && (v.opening_b || v.b) => {
                if !matches!(way, Way::Refusal) {
                    self.acknowledge("a")?;
                }
                match way {
                    Way::Sweep => self.log.erase("a")?,
                    Way::Timeout | Way::Refusal => {
                        drop(self.log);
                        let state = &self.dir.0;
                        let mut engine = Engine::open(Settings {
                            state: state.clone(),
                            rex: state.join("no-rex"),
                            placeholder: vec!["onod".into()],
                            reporter: None,
                            approvals: Approvals::at(state.join("approval"), u32::MAX),
                            decisions: Decisions::at(state.join("settle"), u32::MAX),
                            restarts: Restarts::at(state.join("restart"), u32::MAX),
                            project_adapters: ProjectAdapters::at(state.join("etc"), u32::MAX),
                        })?;
                        if matches!(way, Way::Timeout) {
                            engine.forget_the_ended(0)?;
                            engine.forget_the_ended(60_000)?;
                        } else {
                            engine.refused_ended("a")?;
                        }
                        drop(engine);
                        self = Self::open(self.dir)?;
                    }
                }
            }
            ("older_forgets_a", []) if v.a && (v.opening_b || v.b) => {
                drop(self.log);
                fs::remove_file(self.dir.0.join("sessions/61.session"))?;
                self = Self::open(self.dir)?;
            }
            ("forget_b", []) if v.b => {
                self.log.erase("b")?;
                // A previous failed note may already have consumed the last event.
                if self.log.session("b").is_ok() {
                    self.acknowledge("b")?;
                }
            }
            ("note_fails", []) if v.b && v.b_first == 1 => {
                self.acknowledge("b")?;
                let blocker = self.dir.0.join("sessions/62.first");
                fs::create_dir(&blocker)?;
                // A faulty daemon might erase it anyway. Observe the checkpoint
                // after reopening in both cases, including an ambiguous failure.
                let _ = self.log.erase("b");
                drop(self.log);
                fs::remove_dir(blocker)?;
                self = Self::open(self.dir)?;
            }
            ("circle_on_disk", []) if !v.circle => {
                self.place("x", Some("y".into()))?;
                self.place("y", Some("x".into()))?;
            }
            ("restart", []) => {
                drop(self.log);
                self = Self::open(self.dir)?;
            }
            _ => return Ok((self, "refused")),
        }
        Ok((self, "took"))
    }
}

fn main() -> io::Result<()> {
    let mut driver = Driver::new()?;
    for line in io::stdin().lock().lines() {
        let (next, outcome) = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => (Driver::new()?, "took"),
            Request::Step { action, args } => driver.step(&action, &args)?,
        };
        driver = next;
        let answer = Answer {
            outcome,
            state: driver.view()?,
        };
        println!("{}", serde_json::to_string(&answer)?);
    }
    Ok(())
}
