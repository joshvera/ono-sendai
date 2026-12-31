//! Replay history-branch.spock on a real, growing JSONL file. Read the
//! original second turn by hook, even when a new prompt has replaced it.
use ono_harnesses::{
    event::Harness,
    history::{
        Ending, HistoryContent, HistoryEnd, Linked, Markers, Page, Position, Query, Snapshot,
        Transcript,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    error::Error,
    fs::{self, File},
    io::{self, BufRead, Write},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}

#[derive(Default, Serialize)]
struct State {
    size: u32,
    third: u32,
    fourth: u32,
    broken: u32,
    active: Vec<u32>,
    direction: u32,
    saved: u32,
    at: u32,
    left: Vec<u32>,
    shown: u32,
    partial: bool,
    rewound: bool,
    wrong: bool,
    lost_warning: bool,
    lost_marker: bool,
}

struct Session {
    file: File,
    harness: Harness,
    original: Linked,
    cursor: Option<(HistoryEnd, Snapshot, Position)>,
    snapshot_rewound: bool,
    state: State,
}

impl Session {
    fn new(harness: Harness) -> Result<Self> {
        let name = format!("ono-history-drive-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let file = File::options()
            .create_new(true)
            .read(true)
            .append(true)
            .open(&path)?;
        fs::remove_file(path)?;
        let mut session = Self {
            file,
            harness,
            original: Linked {
                turn: "second".into(),
                message: "old".into(),
                markers: vec![Markers {
                    opening: "[begin]".into(),
                    closing: "[end]".into(),
                }],
                native: None,
                hooked: 0,
                until: None,
            },
            cursor: None,
            snapshot_rewound: false,
            state: State::default(),
        };
        if harness == Harness::Pi {
            writeln!(session.file, "{}", json!({"type":"session", "id":"c"}))?;
        }
        session.append(0, false)?;
        session.append(1, false)?;
        Ok(session)
    }

    fn append(&mut self, after: u32, damaged: bool) -> Result<()> {
        let state = &mut self.state;
        state.size += 1;
        let number = state.size;
        if number == 3 {
            state.third = after;
        }
        if number == 4 {
            state.fourth = after;
        }
        if damaged {
            state.broken = number;
        }
        state.active.retain(|n| *n <= after);
        let step = state.active.len() * 2;
        state.active.push(number);
        let prompt = format!("[begin]ask{number}[end]");
        let reply = format!("reply{number}");
        let parent = if damaged {
            Some("missing".to_string())
        } else {
            (after != 0).then(|| format!("a{after}"))
        };
        let id = format!("u{number}");
        let answer = format!("a{number}");
        let text = json!([{"type":"text", "text":reply}]);
        let (user, agent) = match self.harness {
            Harness::Pi => (
                json!({"type":"message", "id":id, "parentId":parent,
                    "message":{"role":"user","content":prompt}}),
                json!({"type":"message", "id":answer, "parentId":id,
                    "message":{"role":"assistant","content":text,"stopReason":"stop"}}),
            ),
            Harness::Claude => (
                json!({"type":"user","uuid":id,"parentUuid":parent,
                    "origin":{"kind":"human"},"message":{"content":prompt}}),
                json!({"type":"assistant","uuid":answer,"parentUuid":id,
                    "message":{"content":text,"stop_reason":"end_turn"}}),
            ),
            Harness::Agy => (
                json!({"type":"USER_INPUT","step_index":(!damaged).then_some(step),"content":prompt}),
                json!({"type":"PLANNER_RESPONSE","step_index":step + 1,"content":reply}),
            ),
            Harness::Codex => return Err("Codex rewinds into another file".into()),
        };
        let start = self.file.metadata()?.len();
        writeln!(self.file, "{user}")?;
        if number == 2 {
            self.original.hooked = if self.harness == Harness::Agy {
                self.file.metadata()?.len()
            } else {
                start
            };
        }
        writeln!(self.file, "{agent}")?;
        if number == 2 {
            self.original.until = Some(self.file.metadata()?.len());
        }
        Ok(())
    }

    fn step(&mut self, action: &str) -> Result<bool> {
        let size = self.state.size;
        match action {
            "Reading::append" if size < 4 => self.append(size, false)?,
            "Reading::root" if size < 4 => self.append(0, false)?,
            "Reading::replace" if size < 4 && self.state.active.contains(&1) => {
                self.append(1, false)?
            }
            "Reading::damage" if size < 4 && self.state.broken == 0 => self.append(size, true)?,
            "Reading::more" if self.cursor.is_none() => return Ok(false),
            "Reading::start" | "Reading::end" | "Reading::more" | "Reading::turn" => {
                self.read(action)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn read(&mut self, action: &str) -> Result<()> {
        let mut transcript = Transcript::open(
            self.harness,
            "c",
            Path::new("c/c.jsonl"),
            &self.file,
            (0, None),
            std::slice::from_ref(&self.original),
        )?;
        let turn = (action == "Reading::turn").then_some((&self.original, Ending::Over));
        let more = action == "Reading::more";
        let (from, position) = if more {
            let (from, snapshot, position) = self.cursor.take().ok_or("missing cursor")?;
            transcript = transcript.at(snapshot)?;
            (from, Some(position))
        } else if action == "Reading::end" {
            (HistoryEnd::End, None)
        } else {
            (HistoryEnd::Start, None)
        };
        let first = !more && turn.is_none();
        let page = transcript.read(&Query {
            turn,
            from,
            position,
            limit: 2,
        })?;
        let state = &mut self.state;
        state.shown = pair(&page)?;
        state.partial = page.partial;
        state.rewound = page.rewound;
        if turn.is_some() {
            state.wrong = state.shown != 2 || page.next.is_some();
            return Ok(());
        }
        if first {
            state.saved = state.size;
            state.left = if state.broken == 0 {
                state.active.clone()
            } else {
                (1..=state.size).collect()
            };
            self.snapshot_rewound = state.left.len() < state.size as usize;
        }
        state.lost_marker = page.rewound != self.snapshot_rewound;
        let snapshot = transcript.snapshot()?;
        self.cursor = page.next.map(|pos| (from, snapshot, pos));
        state.at = state.shown;
        state.direction = match self.cursor {
            None => 0,
            Some((HistoryEnd::Start, ..)) => 1,
            Some((HistoryEnd::End, ..)) => 2,
        };
        let expected = match from {
            HistoryEnd::Start => state.left.first(),
            HistoryEnd::End => state.left.last(),
        };
        state.wrong = expected != Some(&state.shown);
        state.left.retain(|n| *n != state.shown);
        state.wrong |= page.next.is_none() != state.left.is_empty();
        state.lost_warning = state.partial != (state.broken > 0 && state.broken <= state.saved);
        Ok(())
    }
}

fn pair(page: &Page) -> Result<u32> {
    let [user, agent] = page.items.as_slice() else {
        return Err("expected one prompt and answer".into());
    };
    let HistoryContent::Assistant { text, .. } = &agent.content else {
        return Err("missing reply".into());
    };
    let n = text
        .strip_prefix("reply")
        .ok_or("unrecognized reply")?
        .parse::<u32>()?;
    if !matches!(&user.content, HistoryContent::User { text, .. } if text.contains(&format!("ask{n}")))
    {
        return Err("reply to another prompt".into());
    }
    Ok(n)
}

fn main() -> Result<()> {
    let harness = match std::env::args().nth(1).as_deref() {
        Some("pi") => Harness::Pi,
        Some("claude") => Harness::Claude,
        Some("agy") => Harness::Agy,
        _ => return Err("expected pi, claude or agy".into()),
    };
    let mut s = Session::new(harness)?;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                s = Session::new(harness)?;
                true
            }
            Request::Step { action } => s.step(&action)?,
        };
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome":outcome, "state":s.state}));
    }
    Ok(())
}
