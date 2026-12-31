//! `status` and `pending`, the two reading tools of `ono_handoff` (RFD 0016, section 6): who may read, what ono is asked, and what
//! the caller is told. The rules are `specs/handoff-reads.spock`. What a history and an answer are worth decides `ono-handoff`.
//!
//! There is no way to ask a project yet (section 10), so whatever only a project knows is unknown here. Every task is held then,
//! and none leaves the list. There are no heads to compare with either (section 9), so no answer is called verified.
#[cfg(test)]
mod tests;
mod view;

pub use view::*;

use crate::{
    caller::{self, Caller, Refusal, Roots},
    config::Config,
    log::Log,
};
use ono_handoff::{
    facts::{
        AboutPrompt, ActionFact, Busy, ContentFact, Observed, OnoFacts, ProductFacts, Reply, Why,
        WorkFact, assess, whom_to_ask,
    },
    git::GitStore,
    names::{Digest, ProjectId, RequestId, Revision, Scope, SessionAddress, Timestamp},
    pending,
    record::{ContentRef, How, Record, Start, Task},
    store::{Latest, Store, Trouble, Wake},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt, path::Path, thread, time::Duration};

/// What harnesses call the server. Hooks and permissions go by it.
pub const SERVER: &str = "ono_handoff";

/// Why somebody is told nothing. The model reads it.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Caller(Refusal),
    /// onod is still getting to know the tabs.
    TooEarly,
    NotAdopted,
    NoProject,
    /// ono says that the session is in another project by now, or has ended.
    Moved,
}
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Caller(Refusal::Unidentified) => "onod cannot tell which process runs this",
            Self::Caller(Refusal::NoTab | Refusal::OtherCodex) => {
                "this does not run in the tab of an agent that ono knows"
            }
            Self::Caller(Refusal::Nested) => {
                "the agent of this tab has not started this itself, and only that agent is answered"
            }
            Self::TooEarly => "onod does not know this tab yet: try again in a few seconds",
            Self::NotAdopted => "nobody has adopted this agent in ono, so it is in no project",
            Self::NoProject => "this session is in no project, and tasks belong to one",
            Self::Moved => "ono says that this session is not in that project any more: try again",
        })
    }
}

/// Why there is no answer. None of these says anything of a task.
#[derive(Debug, PartialEq, Eq)]
pub enum Untold {
    Refused(Refused),
    /// Nobody has said where this project has its records.
    NoStore(ProjectId),
    Config(String),
    Store(String),
}
impl From<Refused> for Untold {
    fn from(refused: Refused) -> Self {
        Self::Refused(refused)
    }
}
impl fmt::Display for Untold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) => why.fmt(f),
            Self::NoStore(project) => write!(
                f,
                "nobody has set up a store for the records of project {project} on this machine. A person names it in onod's config.json, under `handoffs`"
            ),
            Self::Config(why) => write!(f, "onod cannot read its config.json: {why}"),
            Self::Store(why) => write!(f, "the store of the records does not answer: {why}"),
        }
    }
}

/// Whose call this is, and about which project it can be. As with a report, the tab's root process itself has to have started
/// the caller. Any session of a project may read, so neither its role nor its harness matters, nor which agent in the tab asks.
pub fn whose<'a>(
    log: &Log,
    roots: &'a Roots,
    caller: &Caller,
) -> Result<(&'a str, ProjectId), Refused> {
    let id = caller::started_by(caller, roots).map_err(Refused::Caller)?;
    let session = log.session(id).ok().filter(|s| !s.ended());
    let session = session.ok_or(Refused::Caller(Refusal::NoTab))?;
    if !session.is_managed() {
        return Err(Refused::NotAdopted);
    }
    let project = session.assignment().and_then(|a| a.project_id.as_deref());
    let project = project.and_then(|project| ProjectId::try_from(project).ok());
    Ok((id, project.ok_or(Refused::NoProject)?))
}

/// The store of this project, where a person has said that it is. onod never makes one.
pub fn open(state: &Path, project: &ProjectId) -> Result<GitStore, Untold> {
    let config = Config::load(state).map_err(Untold::Config)?;
    let store = config.handoffs.get(project);
    let store = store.ok_or_else(|| Untold::NoStore(project.clone()))?;
    if !store.is_absolute() {
        let why = format!("{}: the path is not absolute", store.display());
        return Err(Untold::Store(why));
    }
    GitStore::open(store).map_err(|trouble| Untold::Store(trouble.to_string()))
}

/// What a caller passes of a wake. Its project is that of the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    pub revision: Revision,
    /// The digest of that record.
    pub record: Digest,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownOf {
    pub task: Scope,
    pub revision: Revision,
    pub record: Digest,
}
impl KnownOf {
    fn wake(self, project: &ProjectId) -> Wake {
        let Self {
            task: scope,
            revision,
            record,
        } = self;
        let project = project.clone();
        Wake {
            task: Task { project, scope },
            revision,
            record,
        }
    }
}

/// One question to ono. The worker answers each as the MCP tool of that name does, with less in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "tool",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Wanted {
    /// Of the caller's project.
    ProjectsGet,
    AgentsGet {
        agent_id: SessionAddress,
    },
    AgentsSubmission {
        agent_id: SessionAddress,
        submission_id: RequestId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unanswered {
    /// The session is not in the project any more, so it is told nothing of it.
    Moved,
    /// Such as no connection. The caller is told the rest.
    Because(String),
}

/// How much the worker takes at once: see `MOST_LOOK_UPS` in packages/ono-worker/src/protocol.ts. It hangs up on the whole host if
/// there is more, and a record can have any number of starts.
const MOST_LOOK_UPS: usize = 100;

/// The way to ono, for one call.
pub trait Ono {
    fn now(&mut self) -> Timestamp;
    /// One answer for each, in their order. No more than [`MOST_LOOK_UPS`] of them.
    fn look_up(&mut self, wanted: Vec<Wanted>) -> Result<Vec<Value>, Unanswered>;
}

/// Nobody has asked the project. That is not the same as a project that has looked and has no evidence.
struct Unasked;

fn unasked<T>(fact: T) -> Observed<T> {
    // From before everything, so it never counts as a look.
    Observed {
        fact,
        asked_at: Timestamp(0),
        answered_at: Timestamp(0),
    }
}
impl ProductFacts for Unasked {
    fn content(&self, _: &Task, _: &ContentRef) -> Observed<ContentFact> {
        unasked(ContentFact::Unknown)
    }
    fn start(&self, _: &Task, _: &Start) -> Vec<Observed<ActionFact>> {
        vec![unasked(ActionFact::Unknown(Why::Unread))]
    }
    fn work(&self, _: &Record) -> Observed<WorkFact> {
        unasked(WorkFact::Unknown)
    }
}

/// The tool `status`: one task, its latest record, and what ono can say of it.
pub fn status(
    store: &impl Store,
    project: &ProjectId,
    scope: &Scope,
    known: Vec<Known>,
    ono: &mut impl Ono,
) -> Result<Status, Untold> {
    let task = Task {
        project: project.clone(),
        scope: scope.clone(),
    };
    let wakes = known.into_iter().map(|Known { revision, record }| Wake {
        task: task.clone(),
        revision,
        record,
    });
    let wakes: Vec<_> = wakes.collect();
    let now = ono.now();
    let whole = match store.read_through(&task, &wakes, now) {
        Ok(whole) => whole,
        Err(Trouble::Unavailable(why)) => return Err(Untold::Store(why)),
        Err(Trouble::Nothing) => return Ok(Status::without_record(task)),
        Err(trouble) => return Ok(Status::in_trouble(task, &trouble)),
    };
    // Only now: what was asked for before the record was read proves nothing.
    let (facts, unanswered) = ask(&whole.latest, ono)?;
    let found = assess(&whole.latest, &facts, &Unasked);
    Ok(Status::of(&whole, &found, unanswered))
}

/// The tool `pending`: every task of the project that is not known to be over.
pub fn pending(
    store: &impl Store,
    project: &ProjectId,
    known: Vec<KnownOf>,
    ono: &mut impl Ono,
) -> Result<Pending, Untold> {
    let wakes: Vec<_> = known.into_iter().map(|known| known.wake(project)).collect();
    let now = ono.now();
    match pending::rebuild_of(project, store, &wakes, &Unasked, now) {
        Ok(found) => Ok(Pending::of(project, found)),
        Err(trouble) => Err(Untold::Store(trouble.to_string())),
    }
}

/// What ono knows of this record, and why something of it is missing.
fn ask(latest: &Latest, ono: &mut impl Ono) -> Result<(OnoFacts, Option<String>), Refused> {
    let mut facts = OnoFacts::default();
    // The same millisecond is not later.
    for _ in 0..10 {
        if ono.now() > latest.read_at {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    let mut look_up = |wanted: Vec<Wanted>| -> Result<Result<Vec<Reply>, String>, Refused> {
        let count = wanted.len();
        let asked_at = ono.now();
        let answers = match ono.look_up(wanted) {
            Ok(answers) => answers,
            Err(Unanswered::Moved) => return Err(Refused::Moved),
            Err(Unanswered::Because(why)) => return Ok(Err(why)),
        };
        let answered_at = ono.now();
        if answers.len() != count {
            return Ok(Err("ono gave another number of answers".into()));
        }
        let reply = |content| Reply {
            asked_at,
            answered_at,
            content,
        };
        Ok(Ok(answers.into_iter().map(reply).collect()))
    };

    match look_up(vec![Wanted::ProjectsGet])? {
        Ok(replies) => facts.project = replies.into_iter().next(),
        Err(why) => return Ok((facts, Some(why))),
    }
    let holder = facts.project.as_ref();
    let holder = holder.and_then(|project| whom_to_ask(&latest.record, project));
    let has_holder = holder.is_some();
    let holder = holder.map(|agent_id| Wanted::AgentsGet { agent_id });
    let starts = &latest.record.contents().starts;
    let prompts = starts.iter().filter_map(|start| match &start.how {
        How::Prompt { session, request } => {
            let wanted = Wanted::AgentsSubmission {
                agent_id: session.clone(),
                submission_id: request.clone(),
            };
            Some((start.id.clone(), wanted))
        }
        How::Create { .. } | How::Product { .. } => None,
    });
    let (ids, prompts): (Vec<_>, Vec<_>) = prompts.unzip();
    let wanted: Vec<_> = holder.into_iter().chain(prompts).collect();
    let mut replies = Vec::new();
    let mut unanswered = None;
    for part in wanted.chunks(MOST_LOOK_UPS) {
        match look_up(part.to_vec())? {
            Ok(answered) => replies.extend(answered),
            // What was answered before that stays known.
            Err(why) => {
                unanswered = Some(why);
                break;
            }
        }
    }
    let mut replies = replies.into_iter();
    if has_holder {
        facts.holder = replies.next();
    }
    // Nobody vouches for the onod that said `busy`.
    let about = |reply| AboutPrompt {
        reply,
        // Nobody asks whether the session of a start has ended. That only holds more, and without an adapter every start is held.
        session: None,
        busy: Busy::Unknown,
    };
    facts.starts = ids.into_iter().zip(replies.map(about)).collect();
    Ok((facts, unanswered))
}
