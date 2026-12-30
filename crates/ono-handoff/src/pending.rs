//! Which items are not finished. This is always made anew from the store and the product's facts.
//!
//! A product may keep a [`Pending`] to show it, and can delete that at any time. It can be written and not read back, since
//! nothing may be decided by an old one.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::facts::{ProductFacts, WorkFact};
use crate::names::{Revision, Timestamp};
use crate::record::Item;
use crate::store::{Listed, Store, Tip, Trouble, Wake};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Pending {
    /// In the order of the items.
    pub items: Vec<PendingItem>,
    /// What the store has where items are, and nobody can tell which. Any of them may be a pending item.
    pub unnamed: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PendingItem {
    pub item: Item,
    pub state: State,
}

/// An item that the product calls over is not in the list, but only if its history is sound. That is also the only way out for
/// an item that [`assess`](crate::facts::assess) holds for good. It is a decision of a person or of the owner, and no proof about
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

/// Reads every item that the store has, and every one that a wake speaks of. `now` is when the caller began: what the product
/// asked for before that, or in the same millisecond, does not count.
///
/// It fails if an item could be missing from the list. Trouble with one item only holds that one.
pub fn rebuild(
    store: &impl Store,
    wakes: &[Wake],
    product: &impl ProductFacts,
    now: Timestamp,
) -> Result<Pending, Trouble> {
    // Whether the store has it.
    let mut known: BTreeMap<Item, bool> = wakes
        .iter()
        .map(|wake| (wake.item.clone(), false))
        .collect();
    let mut unnamed = BTreeSet::new();
    for listed in store.items()? {
        match listed {
            Listed::Item(item) => {
                known.insert(item, true);
            }
            Listed::Unnamed(name) => {
                unnamed.insert(name);
            }
        }
    }
    let mut items = Vec::new();
    for (item, is_listed) in known {
        let state = match store.read(&item, wakes, now) {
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
        items.push(PendingItem { item, state });
    }
    Ok(Pending {
        items,
        unnamed: unnamed.into_iter().collect(),
    })
}
