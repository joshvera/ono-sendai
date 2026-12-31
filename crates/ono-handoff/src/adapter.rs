//! How ono asks a project what only the project knows (RFD 0016, section 10): the lines between `onod` and the project's program,
//! which is called its adapter.
//!
//! An adapter in Rust implements [`Adapter`] for a type of its own and calls [`serve`]:
//!
//! ```no_run
//! use ono_handoff::adapter::{Adapter, Found, serve};
//! use ono_handoff::facts::{ContentFact, WorkFact};
//! use ono_handoff::record::{ContentRef, Record, Start, Task};
//!
//! struct Project;
//! impl Adapter for Project {
//!     fn content(&self, _: &Task, _: &ContentRef) -> ContentFact { ContentFact::Unknown }
//!     fn start(&self, _: &Task, _: &Start) -> Found { Found::Unknown }
//!     fn work(&self, _: &Record) -> WorkFact { WorkFact::Unknown }
//! }
//!
//! fn main() -> std::io::Result<()> {
//!     serve(&Project)
//! }
//! ```
//!
//! In any other language it reads one line of JSON after the other from its standard input, writes one line for each to its standard
//! output, and ends when its input ends. `id` is another one each time, and the answer repeats it. The three questions are:
//!
//! ```json
//! {"ask": "content", "id": "…", "task": {"project": "…", "scope": "…"}, "content": {"locator": "…", "sha256": "…"}}
//! {"ask": "start", "id": "…", "task": {"project": "…", "scope": "…"}, "start": {"id": "…", "against": 1, "how": {"create": {"key": "…"}}}}
//! {"ask": "work", "id": "…", "record": {"version": 1, "project": "…", "scope": "…", "revision": 1, "…": "…"}}
//! ```
//!
//! An answer has these two fields and no other:
//!
//! ```json
//! {"id": "…", "answer": "matches"}
//! {"id": "…", "answer": ["started", {"matched_in_part": {"by": ["key"], "unproved": ["number"]}}]}
//! {"id": "…", "answer": "over"}
//! ```
//!
//! - `content`: `matches`, `differs`, `missing` or `unknown`.
//! - `start`: a list of `started`, `not_started` and `matched_in_part`, or `unknown`. An empty list says that the project has looked and
//!   has no evidence.
//! - `work`: `open`, `over` or `unknown`.
//!
//! Whatever else comes back is no answer, and ends the run.

use std::io::{self, BufRead, Write};

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use crate::facts::{ActionFact, ContentFact, MatchInPart, Why, WorkFact};
use crate::record::{ContentRef, Record, Start, Task};

/// What a project says of the things that only it knows. These are the questions of [`ProductFacts`](crate::facts::ProductFacts), which
/// says what each answer means.
///
/// **Look anew for each question, and say nothing from memory.** An answer has no time here, since `onod` takes it to be from between
/// its question and this answer. An old one could clear a start that holds a task, or take a task off the list.
///
/// - **Say `Unknown` to whatever you do not know**: a look that failed, or a form of the project's own state that is newer than this
///   program. Once it is approved, an old copy goes on answering until a person sets another one. So give that state a version, and check
///   it here.
/// - **Whoever writes a record chooses what is in it.** Take a locator, a receipt or a key for a name to look up among the project's own
///   things. Never open it as a path or run it as a command. This program runs without the sandbox of the agent that wrote it.
/// - **Only read.** `onod` can end this at any time and cannot tell what was half done.
pub trait Adapter {
    /// Whether the content that is retained now has the digest. `onod` never asks this of an offer in the inbox.
    fn content(&self, task: &Task, content: &ContentRef) -> ContentFact;
    /// All evidence on what this start asked for, also if it is contradictory.
    fn start(&self, task: &Task, start: &Start) -> Found;
    /// Whether the task needs anybody any more.
    fn work(&self, record: &Record) -> WorkFact;
}

/// What a project has on a start.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "Answered", into = "Answered")]
pub enum Found {
    /// The project has looked, and this is all. If it is empty, there is none.
    Evidence(Vec<Evidence>),
    /// The project cannot say. This holds the start.
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Only by something that is bound to this very attempt.
    Started,
    /// Only if it never ran and never can.
    NotStarted,
    MatchedInPart(MatchInPart),
}

impl From<Evidence> for ActionFact {
    fn from(evidence: Evidence) -> Self {
        match evidence {
            Evidence::Started => Self::Started,
            Evidence::NotStarted => Self::NotStarted,
            Evidence::MatchedInPart(part) => Self::Unknown(Why::MatchedInPart(part)),
        }
    }
}

/// [`Found`] as it is written.
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum Answered {
    Evidence(Vec<Evidence>),
    Word(Word),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Word {
    Unknown,
}

impl From<Answered> for Found {
    fn from(answered: Answered) -> Self {
        match answered {
            Answered::Evidence(all) => Self::Evidence(all),
            Answered::Word(Word::Unknown) => Self::Unknown,
        }
    }
}

impl From<Found> for Answered {
    fn from(found: Found) -> Self {
        match found {
            Found::Evidence(all) => Self::Evidence(all),
            Found::Unknown => Self::Word(Word::Unknown),
        }
    }
}

// ─── The side that asks ──────────────────────────────────────────────────────

/// One of the three questions.
pub trait Question: Serialize {
    type Answer: DeserializeOwned;
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "ask", rename = "content")]
pub struct OfContent<'a> {
    pub task: &'a Task,
    pub content: &'a ContentRef,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "ask", rename = "start")]
pub struct OfStart<'a> {
    pub task: &'a Task,
    pub start: &'a Start,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "ask", rename = "work")]
pub struct OfWork<'a> {
    pub record: &'a Record,
}

impl Question for OfContent<'_> {
    type Answer = ContentFact;
}

impl Question for OfStart<'_> {
    type Answer = Found;
}

impl Question for OfWork<'_> {
    type Answer = WorkFact;
}

/// The line that asks this. Nobody may be able to guess the ID: otherwise the program could answer before it was asked, by what it saw
/// then.
pub fn asked(id: &str, question: &impl Question) -> Result<Vec<u8>, String> {
    #[derive(Serialize)]
    struct Asking<'a, T> {
        id: &'a str,
        #[serde(flatten)]
        question: &'a T,
    }
    line(&Asking { id, question }).map_err(|error| error.to_string())
}

/// Why a line is no answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoAnswer {
    /// It is an answer to something else, or to nothing.
    AnotherId,
    /// It has a field or a word that there is not, or lacks one, or is no JSON.
    Unreadable,
}

/// The answer in this line, if it is one to the question with this ID.
pub fn answer_to<Q: Question>(id: &str, line: &[u8]) -> Result<Q::Answer, NoAnswer> {
    #[derive(Deserialize)]
    struct Named {
        id: String,
    }
    let unreadable = |_| NoAnswer::Unreadable;
    let named: Named = serde_json::from_slice(line).map_err(unreadable)?;
    if named.id != id {
        return Err(NoAnswer::AnotherId);
    }
    let said: Answer<Q::Answer> = serde_json::from_slice(line).map_err(unreadable)?;
    Ok(said.answer)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Answer<T> {
    id: String,
    answer: T,
}

fn line(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}

// ─── The side that answers ───────────────────────────────────────────────────

/// Answers what is asked on standard input, until that ends. This is all that the `main` of an adapter has to do.
pub fn serve(adapter: &impl Adapter) -> io::Result<()> {
    answer(adapter, io::stdin().lock(), io::stdout().lock())
}

/// The same with any input and output.
pub fn answer(
    adapter: &impl Adapter,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    /// The rest can be from a later version, and is read after this.
    #[derive(Deserialize)]
    struct Asked {
        id: String,
        ask: String,
    }
    let mut question = Vec::new();
    loop {
        question.clear();
        input.read_until(b'\n', &mut question)?;
        // Whoever asks has gone, perhaps in the middle of a line.
        if question.last() != Some(&b'\n') {
            return Ok(());
        }
        let Asked { id, ask } = serde_json::from_slice(&question)?;
        let answer = match ask.as_str() {
            "content" => said(id, &question, |AContent { task, content, .. }| {
                adapter.content(&task, &content)
            }),
            "start" => said(id, &question, |AStart { task, start, .. }| {
                adapter.start(&task, &start)
            }),
            "work" => said(id, &question, |AWork { record, .. }| adapter.work(&record)),
            _ => unknown(id),
        }?;
        output.write_all(&answer)?;
        output.flush()?;
    }
}

// What the three questions have. A field that is not here is from a later version, and can change what is asked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AContent {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "ask")]
    _ask: IgnoredAny,
    task: Task,
    content: ContentRef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AStart {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "ask")]
    _ask: IgnoredAny,
    task: Task,
    start: Start,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AWork {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "ask")]
    _ask: IgnoredAny,
    record: Record,
}

/// The line that answers this. A question that cannot be read is about something that this version does not know.
fn said<Q: DeserializeOwned, A: Serialize>(
    id: String,
    question: &[u8],
    look: impl FnOnce(Q) -> A,
) -> io::Result<Vec<u8>> {
    match serde_json::from_slice(question) {
        Ok(question) => line(&Answer {
            id,
            answer: look(question),
        }),
        Err(_) => unknown(id),
    }
}

/// Every kind of question has this word.
fn unknown(id: String) -> io::Result<Vec<u8>> {
    line(&Answer {
        id,
        answer: Word::Unknown,
    })
}
