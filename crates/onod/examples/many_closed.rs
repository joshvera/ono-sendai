//! Two closed tabs, for `drive/many-closed.spock`. The log is the real one, and Rex counts
//! how often it is asked to go through all of its sessions.
#[path = "../tests/common/mod.rs"]
mod common;
use common::{Directory, Time};
use ono_harnesses::{Screen, event::Harness};
use ono_rex::{Change, RecordId, Records, Report, Reporters, Status, TabId, TabRead};
use onod::{
    delivery::{Place, Search, Tab},
    log::Log,
    names::Names,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{self, BufRead},
};

const NAMES: [&str; 2] = ["a", "b"];

fn tab(name: &str, home: u8) -> TabId {
    TabId(format!("session:{home}/block:{name}"))
}

/// Where the tabs are. None is nowhere.
#[derive(Default)]
struct Rex {
    homes: [Option<u8>; 2],
    is_silent: bool,
    searches: u32,
    about: usize,
}
impl Rex {
    fn home(&self, block: &str) -> Option<u8> {
        let at = NAMES.iter().position(|name| tab(name, 0).block() == block);
        self.homes[at.expect("a tab of ours")]
    }
}
impl Search for Rex {
    fn absent(&mut self, tabs: &[TabId], _: u64) -> Option<(u64, Vec<TabId>)> {
        self.searches += 1;
        self.about = self.about.max(tabs.len());
        let mut absent = tabs.to_vec();
        absent.retain(|tab| self.home(tab.block()).is_none());
        (!self.is_silent).then_some((0, absent))
    }
    fn processed(&self, _: &TabId) -> u64 {
        0
    }
}
struct One<'a>(&'a mut Rex, &'static str);
impl Tab for One<'_> {
    fn read(&mut self, _: u64) -> Option<TabRead> {
        if self.0.is_silent {
            return None;
        }
        let Some(home) = self.0.home(tab(self.1, 0).block()) else {
            // It has looked everywhere.
            self.0.searches += 1;
            return Some(TabRead::NotFound { seq: 0 });
        };
        let report = Report {
            status: Status::Idle,
            updated_at: 1,
        };
        Some(TabRead::Found {
            tab: tab(self.1, home),
            seq: 0,
            records: Records::from([(RecordId::Main, report)]),
            reporters: Reporters::new(),
        })
    }
    fn processed_seq(&self) -> u64 {
        0
    }
    fn screen(&mut self, _: u64) -> Option<Screen> {
        None
    }
    fn send(&mut self, _: &str) {}
    fn enter(&mut self) {}
    fn delete_text(&mut self) {}
    fn escape(&mut self) -> bool {
        false
    }
    fn ctrl_c(&mut self) -> bool {
        false
    }
    fn dismiss_banner(&mut self) -> bool {
        false
    }
}

struct Driver {
    log: Log,
    rex: Rex,
    time: Time,
    /// Whether onod has searched at this very moment.
    asked: bool,
    _dir: Directory,
}

#[derive(Debug, PartialEq, Serialize)]
struct Shown {
    closed: bool,
    back: bool,
    quiet: u64,
    ended: bool,
}
#[derive(Debug, PartialEq, Serialize)]
struct View {
    a: Shown,
    b: Shown,
    asked: bool,
    searches: u32,
    about: usize,
}

impl Driver {
    fn new() -> io::Result<Self> {
        let dir = Directory::create();
        let mut log = Log::open(&dir.0)?;
        let mut rex = Rex {
            homes: [Some(0); 2],
            ..Rex::default()
        };
        let time = Time(100_000);
        for name in NAMES {
            let place = Place {
                tab: tab(name, 0).0,
                cwd: dir.0.clone(),
                config_dir: None,
                resumed_from: None,
                by_hand: None,
                effort_only: false,
                report_tool: false,
            };
            log.place(name, Harness::Pi, "boot", place, Names::default(), None)?;
            log.reconcile(name, "boot", &mut One(&mut rex, name), &time)?;
        }
        Ok(Self {
            log,
            rex,
            time,
            asked: false,
            _dir: dir,
        })
    }
    fn shown(&self, at: usize) -> io::Result<Shown> {
        let s = self.log.session(NAMES[at])?;
        Ok(Shown {
            closed: s.closing(),
            back: s.closing() && self.rex.homes[at].is_some(),
            quiet: s.quiet_ms().map_or(0, |gone| gone / 1000 + 1),
            ended: s.ended(),
        })
    }
    fn view(&self) -> io::Result<View> {
        Ok(View {
            a: self.shown(0)?,
            b: self.shown(1)?,
            asked: self.asked,
            searches: self.rex.searches,
            about: self.rex.about,
        })
    }
    /// As `Engine::step` does it.
    fn step(&mut self, ms: u64) -> io::Result<()> {
        let before = self.rex.searches;
        self.time.0 += ms;
        self.log
            .search("boot", &BTreeSet::new(), &mut self.rex, &self.time)?;
        for name in NAMES {
            let mut tab = One(&mut self.rex, name);
            self.log.tick(name, "boot", &mut tab, &self.time)?;
        }
        self.asked = self.rex.searches > before || self.asked && ms == 0;
        Ok(())
    }
    /// Whether the action was possible.
    fn act(&mut self, action: &str) -> io::Result<bool> {
        let shown = [self.shown(0)?, self.shown(1)?];
        let at = usize::from(action.ends_with("_b"));
        let one = &shown[at];
        let is_any_back = shown.iter().any(|one| one.back);
        // These counters describe the last accepted action. A refusal is a stutter.
        let previous = (self.rex.searches, self.rex.about);
        self.rex.searches = 0;
        self.rex.about = 0;
        match action {
            "close_a" | "close_b" if !one.closed && !one.ended => {
                self.rex.homes[at] = None;
                for change in [Change::Hidden, Change::BlockClosed] {
                    self.log.change(NAMES[at], change, &self.time)?;
                }
            }
            "return_a" | "return_b" if one.closed && !one.back => self.rex.homes[at] = Some(1),
            "look" => self.step(0)?,
            "second" => self.step(1000)?,
            "long_pause" => self.step(6000)?,
            "nine_seconds" if !is_any_back => {
                for _ in 0..9 {
                    self.step(1000)?;
                }
            }
            "second_without_an_answer" => {
                self.rex.is_silent = true;
                self.step(1000)?;
                self.rex.is_silent = false;
            }
            _ => {
                (self.rex.searches, self.rex.about) = previous;
                return Ok(false);
            }
        }
        Ok(true)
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
struct Reply {
    outcome: &'static str,
    state: View,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut driver = Driver::new()?;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                driver = Driver::new()?;
                true
            }
            Request::Step { action } => {
                driver.act(action.strip_prefix("Many::").unwrap_or(&action))?
            }
        };
        let reply = Reply {
            outcome: if took { "took" } else { "refused" },
            state: driver.view()?,
        };
        println!("{}", serde_json::to_string(&reply)?);
    }
    Ok(())
}

#[test]
fn a_refused_close_preserves_the_last_search() -> io::Result<()> {
    let mut driver = Driver::new()?;
    for action in ["close_a", "close_b", "second"] {
        assert!(driver.act(action)?);
    }
    let searched = driver.view()?;
    assert_eq!((searched.searches, searched.about), (1, 2));
    assert!(!driver.act("close_b")?);
    assert_eq!(driver.view()?, searched);

    // A real step at the same instant does report zero new searches.
    assert!(driver.act("look")?);
    assert_eq!(
        driver.view()?,
        View {
            searches: 0,
            about: 0,
            ..searched
        }
    );
    Ok(())
}
