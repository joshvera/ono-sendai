//! What a project's adapter says, as facts for `ono-handoff`: with the times of onod, and "not answered" for whatever is no answer.
use crate::handoff::{
    Ono,
    adapter::{Asking, Failure},
    wait_until_after,
};
use ono_handoff::{
    adapter::{Found, OfContent, OfStart, OfWork, Question},
    facts::{ActionFact, ContentFact, Observed, ProductFacts, Why, WorkFact},
    names::{Scope, StartId, Timestamp},
    offer::is_offer,
    record::{ContentRef, Record, Start, Task},
    store::Latest,
};
use std::{cell::RefCell, collections::BTreeMap};

/// Asks in a later millisecond than `after`. The times are from before the question was written and after the answer was read.
fn look<Q: Question>(
    question: &Q,
    after: Timestamp,
    adapter: &mut Asking,
    ono: &mut impl Ono,
) -> Result<Observed<Q::Answer>, Failure> {
    wait_until_after(after, ono);
    let asked_at = ono.now();
    let fact = adapter.ask(question)?;
    let answered_at = ono.now();
    Ok(Observed {
        fact,
        asked_at,
        answered_at,
    })
}

/// Nobody has looked, so it has no time but that of the record.
fn unseen<T>(fact: T, read_at: Timestamp) -> Observed<T> {
    Observed {
        fact,
        asked_at: read_at,
        answered_at: read_at,
    }
}

/// What the project says of one task: of its texts and its starts. It was all asked for after the record was read.
pub struct AboutTask {
    read_at: Timestamp,
    /// Each text once.
    pub(crate) offers: BTreeMap<ono_handoff::names::Digest, ContentFact>,
    contents: Vec<(ContentRef, Observed<ContentFact>, Option<Failure>)>,
    starts: BTreeMap<StartId, (Vec<Observed<ActionFact>>, Option<Failure>)>,
}

impl AboutTask {
    /// The record was read then, and nobody has asked anything yet.
    pub fn new(read_at: Timestamp) -> Self {
        Self {
            read_at,
            offers: BTreeMap::new(),
            contents: vec![],
            starts: BTreeMap::new(),
        }
    }

    /// Asks about all of the record.
    pub fn ask(latest: &Latest, adapter: &mut Asking, ono: &mut impl Ono) -> Self {
        let (task, of) = (latest.record.task(), latest.record.contents());
        let mut said = Self::new(latest.read_at);
        for content in [&of.decision, &of.acceptance]
            .into_iter()
            .chain(&of.evidence)
        {
            // The inbox is onod's own.
            if !is_offer(content) && said.of_content(content).is_none() {
                said.ask_content(task, content, adapter, ono);
            }
        }
        for start in &of.starts {
            said.ask_start(task, start, adapter, ono);
        }
        said
    }

    /// Only a committed offer on this task, with its checked local
    /// contents, can stand in for text. Older offers are for display.
    pub fn offers(
        &mut self,
        whole: &ono_handoff::store::Whole,
        git: &ono_handoff::git::GitStore,
        ono: &mut impl Ono,
    ) -> Result<(), crate::handoff::Refused> {
        use ono_handoff::offer::named_by;
        use ono_harnesses::inbox::{InboxAnswer, InboxQuery, InboxWrite};
        let latest = &whole.latest.record;
        let task = latest.task();
        let names = latest
            .contents()
            .starts
            .iter()
            .filter_map(|s| whole.offer_behind(s).ok())
            .chain(named_by(latest).ok())
            .collect::<std::collections::BTreeSet<_>>();
        if names.is_empty() {
            return Ok(());
        }
        wait_until_after(self.read_at, ono);
        let asked_at = ono.now();
        let tasks = match ono.records(InboxQuery::Task {
            task: task.scope.to_string(),
        }) {
            Ok(InboxAnswer::Snapshot { tasks }) => tasks,
            Ok(InboxAnswer::Refused { .. }) => return Err(crate::handoff::Refused::Moved),
            _ => return Ok(()),
        };
        for digest in names {
            let committed = tasks.iter().any(|t| {
                t.task == task.scope.as_str()
                    && t.entries.iter().any(|e| {
                        e.digest == digest.as_str()
                            && matches!(
                                e.write,
                                InboxWrite::Offer { .. } | InboxWrite::Amend { .. }
                            )
                    })
            });
            let fact = if !committed {
                ContentFact::Missing
            } else {
                match git.entry(&task.project, &digest) {
                    Ok(entry)
                        if entry.request().task == task.scope
                            && matches!(
                                entry.request().write,
                                ono_handoff::inbox::Write::Offer(_)
                            ) =>
                    {
                        ContentFact::Matches
                    }
                    Err(ono_handoff::store::Trouble::Nothing) => ContentFact::Missing,
                    Err(ono_handoff::store::Trouble::Unavailable(_)) => ContentFact::Unknown,
                    _ => ContentFact::Differs,
                }
            };
            let found = Observed {
                fact,
                asked_at,
                answered_at: ono.now(),
            };
            self.offers.insert(digest.clone(), fact);
            if let Some(content) = latest
                .contents()
                .evidence
                .iter()
                .find(|c| is_offer(c) && c.sha256 == digest)
                && named_by(latest).ok().as_ref() == Some(&digest)
            {
                self.contents.push((content.clone(), found, None));
            }
        }
        Ok(())
    }

    pub fn ask_content(
        &mut self,
        task: &Task,
        content: &ContentRef,
        adapter: &mut Asking,
        ono: &mut impl Ono,
    ) {
        let read_at = self.read_at;
        let question = OfContent { task, content };
        let (seen, failure) = match look(&question, read_at, adapter, ono) {
            Ok(seen) => (seen, None),
            Err(why) => (unseen(ContentFact::Unknown, read_at), Some(why)),
        };
        self.contents.push((content.clone(), seen, failure));
    }

    pub fn ask_start(
        &mut self,
        task: &Task,
        start: &Start,
        adapter: &mut Asking,
        ono: &mut impl Ono,
    ) {
        let read_at = self.read_at;
        let not_answered = || vec![unseen(ActionFact::Unknown(Why::NotAnswered), read_at)];
        let question = OfStart { task, start };
        let found = match look(&question, read_at, adapter, ono) {
            Ok(seen) => (evidence(seen).unwrap_or_else(not_answered), None),
            Err(why) => (not_answered(), Some(why)),
        };
        self.starts.insert(start.id.clone(), found);
    }

    fn of_content(
        &self,
        content: &ContentRef,
    ) -> Option<&(ContentRef, Observed<ContentFact>, Option<Failure>)> {
        self.contents.iter().find(|(of, _, _)| of == content)
    }

    /// Why nothing is known of this text. None if the project has answered.
    pub fn failure_of_content(&self, content: &ContentRef) -> Option<&Failure> {
        self.of_content(content)?.2.as_ref()
    }

    /// Why nothing is known of this start. None if the project has answered.
    pub fn failure_of_start(&self, start: &StartId) -> Option<&Failure> {
        self.starts.get(start)?.1.as_ref()
    }

    /// Why not every question was answered.
    pub fn failure(&self) -> Option<&Failure> {
        let contents = self.contents.iter().map(|(_, _, failure)| failure);
        let starts = self.starts.values().map(|(_, failure)| failure);
        contents.chain(starts).flatten().next().map(Failure::cause)
    }
}

/// None if the project cannot say. An empty list says that it has looked, and has no time of its own.
fn evidence(seen: Observed<Found>) -> Option<Vec<Observed<ActionFact>>> {
    let Observed {
        fact,
        asked_at,
        answered_at,
    } = seen;
    let at = |fact| Observed {
        fact,
        asked_at,
        answered_at,
    };
    match fact {
        Found::Unknown => None,
        Found::Evidence(all) if all.is_empty() => {
            Some(vec![at(ActionFact::Unknown(Why::NoEvidence))])
        }
        Found::Evidence(all) => Some(all.into_iter().map(|one| at(one.into())).collect()),
    }
}

impl ProductFacts for AboutTask {
    fn content(&self, _: &Task, content: &ContentRef) -> Observed<ContentFact> {
        let unknown = || unseen(ContentFact::Unknown, self.read_at);
        self.of_content(content)
            .map_or_else(unknown, |(_, seen, _)| *seen)
    }
    fn start(&self, _: &Task, start: &Start) -> Vec<Observed<ActionFact>> {
        let unread = || vec![unseen(ActionFact::Unknown(Why::Unread), self.read_at)];
        self.starts
            .get(&start.id)
            .map_or_else(unread, |(evidence, _)| evidence.clone())
    }
    /// Only a list asks for it.
    fn work(&self, _: &Record) -> Observed<WorkFact> {
        unseen(WorkFact::Unknown, self.read_at)
    }
}

/// What the project says of whether tasks are over. It is asked as the list is made.
pub struct AboutWork<'a, 'b, O> {
    began: Timestamp,
    way: RefCell<(&'a mut Asking<'b>, &'a mut O)>,
    unanswered: RefCell<BTreeMap<Scope, Failure>>,
}

impl<'a, 'b, O: Ono> AboutWork<'a, 'b, O> {
    pub fn new(began: Timestamp, adapter: &'a mut Asking<'b>, ono: &'a mut O) -> Self {
        Self {
            began,
            way: RefCell::new((adapter, ono)),
            unanswered: RefCell::default(),
        }
    }

    /// Of which tasks the project said nothing, and why.
    pub fn unanswered(self) -> BTreeMap<Scope, Failure> {
        self.unanswered.into_inner()
    }
}

impl<O: Ono> ProductFacts for AboutWork<'_, '_, O> {
    fn work(&self, record: &Record) -> Observed<WorkFact> {
        let (adapter, ono) = &mut *self.way.borrow_mut();
        look(&OfWork { record }, self.began, adapter, *ono).unwrap_or_else(|why| {
            let scope = record.task().scope.clone();
            self.unanswered.borrow_mut().insert(scope, why);
            unseen(WorkFact::Unknown, self.began)
        })
    }
    /// Only `status` asks for these two.
    fn content(&self, _: &Task, _: &ContentRef) -> Observed<ContentFact> {
        unseen(ContentFact::Unknown, self.began)
    }
    fn start(&self, _: &Task, _: &Start) -> Vec<Observed<ActionFact>> {
        vec![unseen(ActionFact::Unknown(Why::Unread), self.began)]
    }
}
