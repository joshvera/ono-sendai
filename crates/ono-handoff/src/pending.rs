//! Which items are not finished. This is always made anew from the store and the product's facts.
//!
//! A product may keep a [`Pending`] to show it, and can delete that at any time. It can be written and not read back, since
//! nothing may be decided by an old one.

use serde::Serialize;

use crate::record::Item;
use crate::store::{Tip, Trouble};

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

/// An item that the product calls over is not in the list, but only if its history is sound.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open(Tip),
    /// The product cannot say whether it is over, or said it only before this list was begun.
    Unknown(Tip),
    /// Also one that only a wake speaks of.
    Held(Trouble),
}
