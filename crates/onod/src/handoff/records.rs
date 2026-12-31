//! RFD 0016 §9. A head is a commitment, not a wake. Compare in the
//! prescribed order and keep the exact history used for the comparison.
use crate::handoff::{self, KnownOf, Ono, Pending, Refused, Untold, adapter::Asking};
use ono_handoff::{
    git::GitStore,
    history::{History, Verdict},
    names::{Digest, OperationId, ProjectId, Revision, Scope, Timestamp},
    offer::{self, NoOffer},
    record::{Contents, Record, Task},
    store::{
        Damage, Latest, Listed, PublishError, Receipt, Request, Store, Tip, Trouble, Wake, Whole,
    },
};
use ono_harnesses::inbox::{InboxAnswer, InboxQuery, RecordHead};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub task: Scope,
    pub operation: OperationId,
    pub expected: Option<Tip>,
    pub next: Contents,
}

#[derive(Debug, Serialize)]
pub struct Published {
    pub receipt: Receipt,
    pub note: &'static str,
}

pub fn supports(features: &[String]) -> bool {
    handoff::inbox::supports(features) && features.iter().any(|name| name == "records")
}

type Ask<'a> = dyn FnMut(InboxQuery) -> Result<InboxAnswer, String> + 'a;

struct Heads {
    session: String,
    tasks: BTreeMap<Scope, RecordHead>,
}

fn heads(ask: &mut Ask, only: Option<&Scope>) -> Result<Heads, Untold> {
    let query = InboxQuery::Heads {
        task: only.map(ToString::to_string),
    };
    let answer = ask(query).map_err(Untold::Store)?;
    if matches!(answer, InboxAnswer::Refused { .. }) {
        return Err(Refused::Moved.into());
    }
    let InboxAnswer::Heads { session, heads } = answer else {
        return Err(Untold::Store("missing record heads".into()));
    };
    let mut tasks = BTreeMap::new();
    for head in heads {
        let scope =
            Scope::try_from(head.task.as_str()).map_err(|why| Untold::Store(why.to_string()))?;
        if head.revision == 0
            || only.is_some_and(|name| *name != scope)
            || tasks.insert(scope, head).is_some()
        {
            return Err(Untold::Store("invalid record heads".into()));
        }
    }
    Ok(Heads { session, tasks })
}

fn matches_head(history: &History, head: Option<&RecordHead>) -> bool {
    match (history.tip(), head) {
        (None, None) => true,
        (Some((tip, op)), Some(head)) => {
            tip.revision.get() == head.revision
                && tip.record.as_str() == head.record
                && op.as_str() == head.operation
        }
        _ => false,
    }
}

fn describes(head: &RecordHead, request: &Request, record: &Record) -> bool {
    request.operation.as_str() == head.operation
        && record.revision().get() == head.revision
        && head.owner == String::from(record.contents().owner.clone())
        && record
            .to_stored()
            .is_ok_and(|bytes| Digest::of(&bytes).as_str() == head.record)
}

fn finish(store: &GitStore, request: &Request) -> Result<Receipt, Trouble> {
    for _ in 0..3 {
        match store.publish(request) {
            Ok(receipt) => return Ok(receipt),
            Err(
                PublishError::NotPublished(_)
                | PublishError::Unsure(_)
                | PublishError::Trouble(Trouble::Unavailable(_)),
            ) => continue,
            Err(error) => {
                return Err(Trouble::Broken {
                    at: None,
                    why: Damage::Corrupt(error.to_string()),
                });
            }
        }
    }
    Err(Trouble::Unavailable(
        "committed, not confirmed in the store yet. Retry the same request before any attempt"
            .into(),
    ))
}

fn recover(
    store: &GitStore,
    task: &Task,
    history: &History,
    head: &RecordHead,
) -> Result<(), Trouble> {
    let known = Revision::new(head.revision).ok_or(Trouble::Nothing)?;
    let readable = history.tip().map(|(tip, _)| tip.revision);
    let lost = || Trouble::Lost { known, readable };
    if readable.map_or(0, Revision::get) + 1 != head.revision {
        return Err(lost());
    }
    let digest = Digest::try_from(head.request.as_str()).map_err(|_| lost())?;
    let request = store.staged(&digest).map_err(|why| match why {
        Trouble::Unavailable(_) => why,
        _ => lost(),
    })?;
    if request.task != *task
        || !matches!(history.verdict(&request), Verdict::Next(ref next) if describes(head, &request, next))
    {
        return Err(Trouble::Diverged(known));
    }
    finish(store, &request).map(|_| ())
}

// Damage belongs to one task. A refusal belongs to the whole call, even
// when it arrives on the last lookup of the last task of a pending list.
enum CompareError {
    Access(Refused),
    Task(Trouble),
}

impl From<Trouble> for CompareError {
    fn from(why: Trouble) -> Self {
        Self::Task(why)
    }
}

impl From<Untold> for CompareError {
    fn from(error: Untold) -> Self {
        match error {
            Untold::Refused(why) => Self::Access(why),
            other => Self::Task(Trouble::Unavailable(other.to_string())),
        }
    }
}

// A later account look can disprove a local lead. Only an earlier one
// can prove a loss. A concurrent writer can keep us busy but cannot be
// grounds to hold the task.
fn compare(
    store: &GitStore,
    task: &Task,
    found: &mut Heads,
    ask: &mut Ask,
) -> Result<History, CompareError> {
    let name = &task.scope;
    for _ in 0..3 {
        let head = found.tasks.get(name);
        let mut history = store.history(task)?;
        let local = history.tip().map_or(0, |(tip, _)| tip.revision.get());
        if let Some(head) = head
            && local < head.revision
        {
            recover(store, task, &history, head)?;
            history = store.history(task)?;
        }
        let local = history.tip().map_or(0, |(tip, _)| tip.revision.get());
        if local > head.map_or(0, |h| h.revision) {
            let mut later = heads(ask, Some(name))?;
            if later.session != found.session {
                return Err(CompareError::Access(Refused::Moved));
            }
            if let Some(new) = later.tasks.remove(name) {
                found.tasks.insert(name.clone(), new);
            } else {
                found.tasks.remove(name);
            }
            if found
                .tasks
                .get(name)
                .is_some_and(|new| new.revision > local)
            {
                continue;
            }
        }
        if matches_head(&history, found.tasks.get(name)) {
            return Ok(history);
        }
        let revision = Revision::new(local).unwrap_or(Revision::FIRST);
        if local > found.tasks.get(name).map_or(0, |head| head.revision) {
            return Err(Trouble::NotCommitted(revision).into());
        }
        return Err(Trouble::Diverged(revision).into());
    }
    Err(Trouble::Unavailable("not verified while other writers are publishing".into()).into())
}

fn receipt(receipt: Receipt, next: &Contents) -> Published {
    let late = next
        .starts
        .iter()
        .any(|s| s.against == receipt.tip.revision && s.late.is_some());
    Published {
        receipt,
        note: if late {
            "Late start. If the project called this work over, it must look again. This receipt permits no attempt."
        } else {
            "Check the project and the task again before any attempt. This receipt does not say whether an attempt was made."
        },
    }
}

pub fn publish(
    store: &GitStore,
    project: &ProjectId,
    proposal: Proposal,
    mut ask: impl FnMut(InboxQuery) -> Result<InboxAnswer, String>,
) -> Result<Published, String> {
    let task = Task {
        project: project.clone(),
        scope: proposal.task,
    };
    let mut found = heads(&mut ask, Some(&task.scope)).map_err(|e| e.to_string())?;
    let identity =
        serde_json::to_vec(&(&found.session, proposal.operation)).map_err(|e| e.to_string())?;
    let operation =
        OperationId::try_from(Digest::of(&identity).as_str()).map_err(|e| e.to_string())?;
    let request = Request {
        task,
        operation,
        next: proposal.next,
        expected: proposal.expected,
    };
    for attempt in 0..2 {
        if attempt > 0 {
            let again = heads(&mut ask, Some(&request.task.scope)).map_err(|e| e.to_string())?;
            if again.session != found.session {
                return Err("Session changed".into());
            }
            found = again;
        }
        let history =
            compare(store, &request.task, &mut found, &mut ask).map_err(
                |problem| match problem {
                    CompareError::Access(why) => why.to_string(),
                    CompareError::Task(why) => format!("Cannot verify record: {why}"),
                },
            )?;
        let record = match history.verdict(&request) {
            Verdict::Published(done) => return Ok(receipt(done, &request.next)),
            Verdict::Refused(why) => return Err(why.to_string()),
            Verdict::Next(next) => next,
        };
        let offer = match offer::named_by(&record) {
            Ok(digest) => Some(digest.to_string()),
            Err(NoOffer::None) => None,
            Err(_) => {
                return Err(
                    "Name at most one ono-offer:<digest> in evidence, with that same sha256".into(),
                );
            }
        };
        let ordinary = request
            .next
            .starts
            .iter()
            .any(|s| s.against == record.revision() && s.late.is_none());
        let staged = store.stage(&request).map_err(|e| e.to_string())?;
        let head = RecordHead {
            task: request.task.scope.to_string(),
            revision: record.revision().get(),
            operation: request.operation.to_string(),
            owner: request.next.owner.clone().into(),
            record: Digest::of(&record.to_stored()?).to_string(),
            request: staged.to_string(),
        };
        let query = InboxQuery::Record {
            session: found.session.clone(),
            head,
            previous: record.previous().map(ToString::to_string),
            ordinary,
            offer,
        };
        match ask(query)
            .map_err(|why| format!("{why}. Commit uncertain. Retry this exact request."))?
        {
            InboxAnswer::Changed => continue,
            InboxAnswer::Refused { reason } => return Err(reason),
            InboxAnswer::Recorded { request: saved } if saved == staged.as_str() => {
                let done = finish(store, &request).map_err(|why| why.to_string())?;
                return Ok(receipt(done, &request.next));
            }
            _ => return Err("Commit uncertain. Retry this exact request.".into()),
        }
    }
    Err("Head changed twice. Not verified. Retry the same request.".into())
}

// Only compared histories reach assessment. In particular a local-only
// task cannot disappear because the project says its work is over.
struct Snapshot {
    listed: Vec<Listed>,
    histories: BTreeMap<Task, Result<History, Trouble>>,
}

fn for_snapshot(
    result: Result<History, CompareError>,
) -> Result<Result<History, Trouble>, Refused> {
    match result {
        Ok(history) => Ok(Ok(history)),
        Err(CompareError::Task(why)) => Ok(Err(why)),
        Err(CompareError::Access(why)) => Err(why),
    }
}

impl Store for Snapshot {
    fn publish(&self, _: &Request) -> Result<Receipt, PublishError> {
        Err(PublishError::NotPublished("read only".into()))
    }
    fn read(&self, task: &Task, wakes: &[Wake], now: Timestamp) -> Result<Latest, Trouble> {
        Ok(self.read_through(task, wakes, now)?.latest)
    }
    fn read_through(&self, task: &Task, wakes: &[Wake], now: Timestamp) -> Result<Whole, Trouble> {
        self.histories
            .get(task)
            .ok_or(Trouble::Nothing)?
            .as_ref()
            .map_err(Clone::clone)?
            .whole(wakes, now)
    }
    fn tasks(&self) -> Result<Vec<Listed>, Trouble> {
        Ok(self.listed.clone())
    }
}

pub fn pending(
    store: &GitStore,
    project: &ProjectId,
    known: Vec<KnownOf>,
    ono: &mut impl Ono,
    adapter: &mut Asking,
) -> Result<Pending, Untold> {
    let mut ask = |query| ono.records(query);
    let mut found = heads(&mut ask, None)?;
    let mut listed = store.tasks().map_err(|e| Untold::Store(e.to_string()))?;
    listed.extend(found.tasks.keys().cloned().map(|scope| {
        Listed::Task(Task {
            project: project.clone(),
            scope,
        })
    }));
    // A wake might be the only surviving evidence of a revision.
    listed.extend(known.iter().map(|wake| {
        Listed::Task(Task {
            project: project.clone(),
            scope: wake.task.clone(),
        })
    }));
    let mut histories = BTreeMap::new();
    let mut unseen = BTreeMap::new();
    for item in &listed {
        if let Listed::Task(task) = item
            && task.project == *project
            && !histories.contains_key(task)
        {
            let result = for_snapshot(compare(store, task, &mut found, &mut ask))?;
            if let Err(Trouble::Unavailable(why)) = &result {
                unseen.insert(task.scope.clone(), why.clone());
            }
            histories.insert(task.clone(), result);
        }
    }
    let snapshot = Snapshot { listed, histories };
    let mut answer = handoff::pending(&snapshot, project, known, ono, adapter)?;
    answer.compared(unseen);
    Ok(answer)
}

pub fn status(
    store: &GitStore,
    project: &ProjectId,
    scope: &Scope,
    known: Vec<handoff::Known>,
    ono: &mut impl Ono,
    adapter: &mut Asking,
) -> Result<handoff::Status, Untold> {
    let task = Task {
        project: project.clone(),
        scope: scope.clone(),
    };
    let mut ask = |query| ono.records(query);
    let mut found = heads(&mut ask, Some(scope))?;
    let history = for_snapshot(compare(store, &task, &mut found, &mut ask))?;
    let snapshot = Snapshot {
        listed: vec![],
        histories: BTreeMap::from([(task, history)]),
    };
    let mut answer =
        handoff::status_with_entries(&snapshot, project, scope, known, ono, adapter, Some(store))?;
    answer.compared();
    Ok(answer)
}
