//! Reads all that a transcript says, for `recalld`: also reasoning, results of tools and the
//! harness's own texts, which `agents_history` leaves out. See section 5 of
//! docs/rfds/RFD0015-recalld.md.
//!
//! The lines have text from web pages and tools in them, and may be cut off anywhere.
//! Whatever is in one, reading it gives events or none, and never fails.
mod agy;
mod claude;
mod codex;
mod pi;
mod time;

pub use time::Timestamp;

use crate::{
    context::split_assignment,
    event::Harness,
    history::record::{blocks, is_text, text},
};
use serde_json::Value;
use std::{
    hash::{BuildHasher, Hash, RandomState},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The first line has the number 1.
    pub line: u64,
    pub time: Option<Timestamp>,
    pub source: Source,
    pub what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// A person, or another agent.
    User,
    /// Also for what its tools returned.
    Agent,
    /// All that the harness or `onod` put in.
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Text(String),
    Reasoning(String),
    /// `tool` is `mcp__<server>__<tool>` if a server has it. `input` is JSON, or the text
    /// itself for a tool that takes one.
    Call {
        id: Option<String>,
        tool: String,
        input: String,
    },
    Result {
        /// The ID of the call. `agy` has none.
        of: Option<String>,
        tool: Option<String>,
        text: String,
        is_error: Option<bool>,
        /// The names of long results' files, and no paths. They come from the transcript, so
        /// there may be no such files. Nearly always it is one at most, but what a script
        /// returned can have that of a call in it.
        long: Vec<String>,
    },
    /// Later lines gave up everything from this line on, up to the one of this event.
    Rewound {
        from: u64,
    },
    /// All strings of a line, or of the part of it, that no reader understands.
    Unknown(Vec<String>),
}

/// What the first lines and the path say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The harness's own ID. A subagent of Claude Code is `<session>.<ID of the agent>`.
    pub session: String,
    /// The session that began this one.
    pub parent: Option<String>,
    pub folder: Option<PathBuf>,
    pub branch: Option<String>,
    pub started: Option<Timestamp>,
}
impl About {
    fn of(session: String) -> Self {
        Self {
            session,
            parent: None,
            folder: None,
            branch: None,
            started: None,
        }
    }
}

/// Goes through one transcript from its first line. It remembers what later lines need, so
/// every line has to be given to it, once and in order.
pub struct Reader {
    form: Form,
    line: u64,
    number: Option<u64>,
    about: Option<About>,
}

enum Form {
    Claude(claude::Claude),
    Codex(codex::Codex),
    Agy(agy::Agy),
    Pi(pi::Pi),
}

impl Reader {
    /// None if the harness keeps something else than a transcript at this path. Nothing is
    /// opened. A Codex transcript can be compressed, and is to be unpacked by the caller.
    /// `agy` writes `transcript.jsonl` beside a `transcript_full.jsonl` that says the same.
    /// Both have a reader, and the caller takes the full one if it is there.
    pub fn new(harness: Harness, path: &Path) -> Option<Self> {
        let file = path.file_name()?.to_str()?;
        let (form, about) = match harness {
            Harness::Claude => (Form::Claude(Default::default()), Some(claude::about(path)?)),
            Harness::Agy => (Form::Agy(agy::Agy::of(agy::about(path)?)), None),
            Harness::Codex => {
                let file = file.strip_suffix(".zst").unwrap_or(file);
                file.strip_suffix(".jsonl")?;
                (Form::Codex(Default::default()), None)
            }
            Harness::Pi => {
                file.strip_suffix(".jsonl")?;
                (Form::Pi(Default::default()), None)
            }
        };
        Some(Self {
            form,
            line: 0,
            number: None,
            about,
        })
    }

    /// None as long as nothing said whose transcript it is, or whether another session began
    /// it. So `parent` is final. The rest can be filled in by later lines, and what is there
    /// never changes.
    pub fn about(&self) -> Option<&About> {
        self.about.as_ref()
    }

    /// Codex's own number of the last line. It counts through all files of a session: after a
    /// rewind a second file goes on with the number that the person went back to, and the
    /// first one keeps its lines from there on, which were given up.
    pub fn number(&self) -> Option<u64> {
        self.number
    }

    /// The next line, without its line feed. One that is no JSON gives nothing.
    pub fn read(&mut self, line: &str) -> Vec<Event> {
        self.line = self.line.saturating_add(1);
        self.number = None;
        let Ok(line) = serde_json::from_str::<Value>(line) else {
            return vec![];
        };
        let mut out = Out {
            line: self.line,
            time: None,
            events: vec![],
        };
        if !line.is_object() {
            out.unknown(&line);
        } else if !is_gap(&line) {
            match &mut self.form {
                Form::Claude(form) => form.read(&line, &mut self.about, &mut out),
                Form::Codex(form) => {
                    self.number = line.get("ordinal").and_then(Value::as_u64);
                    form.read(&line, &mut self.about, &mut out);
                }
                Form::Agy(form) => form.read(&line, &mut self.about, &mut out),
                Form::Pi(form) => form.read(&line, &mut self.about, &mut out),
            }
        }
        out.events
    }
}

/// `recalld` stores this in place of a line that is too long.
fn is_gap(line: &Value) -> bool {
    line.as_object().is_some_and(|line| line.len() == 1) && line.get("recalld").is_some()
}

/// The events of one line.
struct Out {
    line: u64,
    time: Option<Timestamp>,
    events: Vec<Event>,
}

impl Out {
    fn push(&mut self, source: Source, what: What) {
        self.events.push(Event {
            line: self.line,
            time: self.time,
            source,
            what,
        });
    }
    /// Reads the time of the line, and takes the first one for the session's beginning. If
    /// there is none under this name, one that was read before stays.
    fn at(&mut self, line: &Value, name: &str, about: &mut Option<About>) {
        self.time = text(line, name).and_then(Timestamp::parse).or(self.time);
        if let Some(about) = about {
            about.started = about.started.or(self.time);
        }
    }
    fn say(&mut self, source: Source, text: &str) {
        if !text.trim().is_empty() {
            self.push(source, What::Text(text.to_owned()));
        }
    }
    /// What somebody asked, with the assignment that `onod` may have typed ahead of it.
    fn ask(&mut self, text: &str) {
        let (assignment, text) = split_assignment(text.to_owned());
        self.say(Source::System, assignment.as_deref().unwrap_or_default());
        self.say(Source::User, &text);
    }
    fn think(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.push(Source::Agent, What::Reasoning(text.to_owned()));
        }
    }
    fn call(&mut self, id: Option<&str>, tool: &str, input: &Value) {
        let input = match input {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            input => input.to_string(),
        };
        let (id, tool) = (id.map(str::to_owned), short(tool));
        self.push(Source::Agent, What::Call { id, tool, input });
    }
    fn result(&mut self, of: Option<&str>, tool: Option<&str>, text: String, failed: Option<bool>) {
        self.push(
            Source::Agent,
            What::Result {
                of: of.map(str::to_owned),
                tool: tool.map(short),
                text,
                is_error: failed,
                long: vec![],
            },
        );
    }
    fn rewind(&mut self, from: u64) {
        self.push(Source::User, What::Rewound { from });
    }
    /// Also if there is no string in it, since these lines are counted.
    fn unknown(&mut self, value: &Value) {
        let mut all = vec![];
        strings(value, &mut all);
        let all = all.into_iter().map(str::to_owned).collect();
        self.push(Source::System, What::Unknown(all));
    }
}

/// serde_json reads at most 128 levels, so this does not go deeper.
fn strings<'a>(value: &'a Value, all: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => all.push(text),
        Value::Array(values) => values.iter().for_each(|value| strings(value, all)),
        Value::Object(fields) => fields.values().for_each(|value| strings(value, all)),
        _ => {}
    }
}

/// The name of a tool. It comes from the model, so it can be anything, and one that a call
/// has is repeated in all its results.
fn short(tool: &str) -> String {
    tool.chars().take(200).collect()
}

/// Puts them one under the other.
fn stacked<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut all = String::new();
    for text in texts.into_iter().filter(|text| !text.is_empty()) {
        if !all.is_empty() && !all.ends_with('\n') {
            all.push('\n');
        }
        all.push_str(text);
    }
    all
}

/// A text, or a list with texts in it.
fn said(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let texts = blocks(content).iter().filter(|block| is_text(block));
    stacked(texts.filter_map(|block| text(block, "text")))
}

/// All strings of a value, one under the other.
fn all_said(value: &Value) -> String {
    let mut all = vec![];
    strings(value, &mut all);
    stacked(all)
}

/// What is empty says nothing.
fn filled<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    text(value, name).filter(|text| !text.is_empty())
}

/// The ID of a session, if it can be one. It becomes part of an address, and in Codex and
/// Pi it comes from the file. `.` and `..` are none, since they mean something in a path.
fn id(text: &str) -> Option<String> {
    let is_id = text.bytes().any(|byte| byte != b'.')
        && text.len() <= 200
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    is_id.then(|| text.to_owned())
}

fn name(path: Option<&Path>) -> Option<&str> {
    path?.file_name()?.to_str()
}

/// Stands for strings that are only compared. Nobody outside knows the keys, so no
/// transcript can be made to have two with the same number.
#[derive(Default)]
struct Digest(RandomState);
impl Digest {
    fn of(&self, value: impl Hash) -> u64 {
        self.0.hash_one(value)
    }
}
