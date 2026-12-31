//! Which tasks are not finished. This is always made anew from the store and the product's facts.
//!
//! A product may keep a [`Pending`] to show it, and can delete that at any time. It can be written and not read back, since
//! nothing may be decided by an old one.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::facts::{ProductFacts, WorkFact};
use crate::names::{ProjectId, Revision, Timestamp};
use crate::record::Task;
use crate::store::{Listed, Store, Tip, Trouble, Wake};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Pending {
    /// In the order of the tasks.
    pub tasks: Vec<PendingTask>,
    /// What the store has where tasks are, and nobody can tell which. Any of them may be a pending task.
    pub unnamed: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PendingTask {
    pub task: Task,
    pub state: State,
}

/// A task that the product calls over is not in the list, but only if its history is sound. That is also the only way out for
/// a task that [`assess`](crate::facts::assess) holds for good. It is a decision of a person or of the owner, and no proof about
/// a start.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open(Tip),
    /// The product cannot say whether it is over, or said it only before this list was begun.
    Unknown(Tip),
    /// Also one that only a wake speaks of.
    Held(Trouble),
}

/// Reads every task that the store has, and every one that a wake speaks of. `now` is when the caller began: what the product
/// asked for before that, or in the same millisecond, does not count.
///
/// It fails if a task could be missing from the list. Trouble with one task only holds that one.
pub fn rebuild(
    store: &impl Store,
    wakes: &[Wake],
    product: &impl ProductFacts,
    now: Timestamp,
) -> Result<Pending, Trouble> {
    rebuild_where(store, wakes, product, now, |_| true)
}

/// The same for one project. Neither the tasks of others in this store are read, nor the wakes of others heeded. What has no name of
/// a task is in the list whosever it is, since nobody can tell.
pub fn rebuild_of(
    project: &ProjectId,
    store: &impl Store,
    wakes: &[Wake],
    product: &impl ProductFacts,
    now: Timestamp,
) -> Result<Pending, Trouble> {
    rebuild_where(store, wakes, product, now, |task| task.project == *project)
}

fn rebuild_where(
    store: &impl Store,
    wakes: &[Wake],
    product: &impl ProductFacts,
    now: Timestamp,
    is_meant: impl Fn(&Task) -> bool,
) -> Result<Pending, Trouble> {
    // Whether the store has it.
    let mut known: BTreeMap<Task, bool> = wakes
        .iter()
        .filter(|wake| is_meant(&wake.task))
        .map(|wake| (wake.task.clone(), false))
        .collect();
    let mut unnamed = BTreeSet::new();
    for listed in store.tasks()? {
        match listed {
            Listed::Task(task) if !is_meant(&task) => {}
            Listed::Task(task) => {
                known.insert(task, true);
            }
            Listed::Unnamed(name) => {
                unnamed.insert(name);
            }
        }
    }
    let mut tasks = Vec::new();
    for (task, is_listed) in known {
        let state = match store.read(&task, wakes, now) {
            Ok(latest) => {
                let work = product.work(&latest.record);
                match work.fact {
                    WorkFact::Over if work.is_since(now) => continue,
                    WorkFact::Open if work.is_since(now) => State::Open(latest.tip),
                    _ => State::Unknown(latest.tip),
                }
            }
            // It was there a moment ago.
            Err(Trouble::Nothing) if is_listed => State::Held(Trouble::Lost {
                known: Revision::FIRST,
                readable: None,
            }),
            Err(Trouble::Nothing) => continue,
            Err(trouble) => State::Held(trouble),
        };
        tasks.push(PendingTask { task, state });
    }
    Ok(Pending {
        tasks,
        unnamed: unnamed.into_iter().collect(),
    })
}
