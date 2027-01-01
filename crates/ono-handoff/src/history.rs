//! All revisions of one task, whatever keeps them: whether they are one sound history, and what follows from it for a request
//! and for a wake.

use crate::names::{Digest, OperationId, Position, Revision};
use crate::record::{Record, Start, Task, Unreadable};
use crate::store::{Damage, PublishError, Receipt, Request, Tip, Trouble, Wake};

struct Entry {
    operation: OperationId,
    record: Record,
    tip: Tip,
}

/// Every revision continues the one before it. Without any, nothing was published.
pub struct History {
    task: Task,
    entries: Vec<Entry>,
}

pub enum Verdict {
    /// It is there, now or since long ago.
    Published(Receipt),
    Refused(PublishError),
    /// Nothing is in the way of this record.
    Next(Record),
}

impl History {
    pub(crate) fn new(task: Task) -> Self {
        Self {
            task,
            entries: Vec::new(),
        }
    }

    /// Adds what is stored as the next revision, if it is one.
    pub(crate) fn push(
        &mut self,
        position: Position,
        operation: OperationId,
        bytes: &[u8],
    ) -> Result<(), Damage> {
        let record = Record::from_stored(bytes).map_err(|error| match error {
            Unreadable::Text(reason) => Damage::Corrupt(reason),
            Unreadable::Invalid(invalid) => Damage::Invalid(invalid),
        })?;
        if let Some(earlier) = self.find(&operation) {
            let at = earlier.tip.revision;
            return Err(Damage::Corrupt(format!(
                "its operation is that of revision {at}"
            )));
        }
        let before = self.entries.last();
        let revision = match before {
            None => Some(Revision::FIRST),
            Some(entry) => entry.tip.revision.next(),
        };
        if record.task() != &self.task || Some(record.revision()) != revision {
            return Err(Damage::Misplaced);
        }
        let starts = before.map_or(&[][..], |entry| &entry.record.contents().starts);
        if record.previous() != before.map(|entry| &entry.tip.record)
            || complaint(starts, &record.contents().starts, record.revision()).is_some()
        {
            return Err(Damage::Discontinuous);
        }
        let tip = Tip {
            revision: record.revision(),
            record: Digest::of(bytes),
            position,
        };
        self.entries.push(Entry {
            operation,
            record,
            tip,
        });
        Ok(())
    }

    /// The latest revision, if the history has what each wake names.
    pub(crate) fn latest(&self, wakes: &[Wake]) -> Result<(Record, Tip), Trouble> {
        let last = self.entries.last();
        let mine = || wakes.iter().filter(|wake| wake.task == self.task);
        let readable = last.map(|entry| entry.tip.revision);
        if let Some(known) = mine().map(|wake| wake.revision).max()
            && Some(known) > readable
        {
            return Err(Trouble::Lost { known, readable });
        }
        let others = mine().filter(|wake| {
            self.at(wake.revision)
                .is_none_or(|entry| entry.tip.record != wake.record)
        });
        if let Some(revision) = others.map(|wake| wake.revision).min() {
            return Err(Trouble::Diverged(revision));
        }
        let entry = last.ok_or(Trouble::Nothing)?;
        Ok((entry.record.clone(), entry.tip.clone()))
    }

    /// The operation is part of the comparison with the account, although
    /// it is deliberately absent from a wake.
    pub fn tip(&self) -> Option<(&Tip, &OperationId)> {
        self.entries
            .last()
            .map(|entry| (&entry.tip, &entry.operation))
    }

    pub fn whole(
        &self,
        wakes: &[Wake],
        read_at: crate::names::Timestamp,
    ) -> Result<crate::store::Whole, Trouble> {
        let (record, tip) = self.latest(wakes)?;
        Ok(crate::store::Whole {
            latest: crate::store::Latest {
                record,
                tip,
                read_at,
            },
            earlier: self.earlier(),
        })
    }

    /// Those before the latest one, from the first on.
    pub(crate) fn earlier(&self) -> Vec<Record> {
        let before = self
            .entries
            .split_last()
            .map_or(&[][..], |(_, before)| before);
        before.iter().map(|entry| entry.record.clone()).collect()
    }

    /// What becomes of a request by this history. The same before anything is written and after that: nobody knows here whether
    /// the request was tried before.
    pub fn verdict(&self, request: &Request) -> Verdict {
        if request.task != self.task {
            return Verdict::Refused(PublishError::Trouble(Trouble::Broken {
                at: None,
                why: Damage::Misplaced,
            }));
        }
        match self.judge(request) {
            Ok(verdict) => verdict,
            Err(refusal) => Verdict::Refused(refusal),
        }
    }

    fn judge(&self, request: &Request) -> Result<Verdict, PublishError> {
        let last = self.entries.last();
        if let Some(expected) = &request.expected {
            let known = expected.revision;
            let there = self.at(known).ok_or(PublishError::Trouble(Trouble::Lost {
                known,
                readable: last.map(|entry| entry.tip.revision),
            }))?;
            if there.tip != *expected {
                return Err(PublishError::Trouble(Trouble::Diverged(known)));
            }
        }
        let revision = match &request.expected {
            None => Revision::FIRST,
            Some(expected) => expected
                .revision
                .next()
                .ok_or_else(|| PublishError::NotPublished("no revision is left".to_owned()))?,
        };
        let next = Record::new(
            self.task.clone(),
            revision,
            request.expected.as_ref().map(|tip| tip.record.clone()),
            request.next.clone(),
        );
        if let Some(entry) = self.find(&request.operation) {
            // The record has its revision and the digest of the one before, so it is the same only after the same tip.
            return match next {
                Ok(next) if next == entry.record => Ok(Verdict::Published(Receipt {
                    task: self.task.clone(),
                    operation: entry.operation.clone(),
                    tip: entry.tip.clone(),
                })),
                _ => Err(PublishError::OperationReused(entry.tip.clone())),
            };
        }
        if let Some(entry) = last
            && request.expected.as_ref() != Some(&entry.tip)
        {
            return Err(PublishError::Stale(entry.tip.clone()));
        }
        let before = last.map_or(&[][..], |entry| &entry.record.contents().starts);
        if let Some(complaint) = complaint(before, &request.next.starts, revision) {
            return Err(complaint);
        }
        next.map(Verdict::Next).map_err(PublishError::Invalid)
    }

    fn at(&self, revision: Revision) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.tip.revision == revision)
    }

    fn find(&self, operation: &OperationId) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.operation == *operation)
    }
}

/// What is wrong with the starts of a revision, by those of the one before. Those come first and as they were, and each new one is
/// against this very revision.
fn complaint(before: &[Start], now: &[Start], revision: Revision) -> Option<PublishError> {
    let has_id = |starts: &[Start], start: &Start| starts.iter().any(|other| other.id == start.id);
    if let Some(lost) = before.iter().find(|start| !has_id(now, start)) {
        return Some(PublishError::LostStart(lost.id.clone()));
    }
    if let Some(changed) = before.iter().find(|start| !now.contains(start)) {
        return Some(PublishError::ChangedStart(changed.id.clone()));
    }
    let moved = before
        .iter()
        .enumerate()
        .find(|(n, start)| now.get(*n) != Some(start));
    if let Some((_, moved)) = moved {
        return Some(PublishError::MovedStart(moved.id.clone()));
    }
    now.iter()
        .find(|start| start.against != revision && !has_id(before, start))
        .map(|late| PublishError::LateStart(late.id.clone()))
}
