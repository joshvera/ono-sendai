//! Where the revisions of each item are, whatever keeps them. By default that is Git: see [`crate::git`].

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::names::{Digest, OperationId, Position, Revision, StartId, Timestamp};
use crate::record::{Contents, Invalid, Item, Record};

/// Keeps every revision of every item. A revision is never changed, and each item goes on by itself.
pub trait Store {
    /// Adds one revision, if the tip of the item is still the expected one.
    ///
    /// Trying the same request again is always safe, also after a crash or an error. If it was published before, the answer is
    /// the first receipt, even if there are later revisions by now. The store never moves a request to a newer tip.
    ///
    /// It looks in this order: whether the history can be trusted and has the expected tip, whether it has the operation, whether
    /// the tip is still the expected one, and whether the starts continue those of the revision before: first all of those, in
    /// their order and as they were, and then the new ones, each against the revision that this request makes.
    fn publish(&self, request: &Request) -> Result<Receipt, PublishError>;

    /// The latest revision, after the whole history behind it was checked, and that it has what each wake names. Wakes of other
    /// items do not count. An old one does: after a loss, it may be the only one that shows it.
    ///
    /// It is the latest one also if every wake names an earlier one. `now` is when the caller began: see [`Latest::read_at`].
    fn read(&self, item: &Item, wakes: &[Wake], now: Timestamp) -> Result<Latest, Trouble>;

    /// Every item that has anything in the store, also one that cannot be read. An error if the list may lack one.
    fn items(&self) -> Result<Vec<Listed>, Trouble>;
}

/// What is to be published. Write it down first, and keep it until there is an answer that says how it ended.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub item: Item,
    /// Names this request among all of the item. For other contents, or after another tip, take another one.
    pub operation: OperationId,
    /// The tip that the writer has read, or None if there was no revision.
    pub expected: Option<Tip>,
    pub next: Contents,
}

/// One revision in the store.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tip {
    pub revision: Revision,
    /// SHA-256 of the record, as it is stored. The next record has it as `previous`.
    pub record: Digest,
    /// What the store calls this revision. It is no digest of the record, and means nothing in another store.
    pub position: Position,
}

/// Proof that a request was published, and as what.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub item: Item,
    pub operation: OperationId,
    pub tip: Tip,
}

impl Receipt {
    pub fn wake(&self) -> Wake {
        Wake {
            item: self.item.clone(),
            revision: self.tip.revision,
            record: self.tip.record.clone(),
        }
    }
}

/// Says that there is something to look at. It can come late, twice or never, and nobody has to answer it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    pub item: Item,
    /// The latest when it was sent.
    pub revision: Revision,
    /// The digest of that record, which has the digest of the one before. A history that does not have it there has lost
    /// something. It says nothing of the operation, so the same record under another one is as good.
    pub record: Digest,
}

/// The latest revision of an item, with a sound history behind it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Latest {
    pub record: Record,
    pub tip: Tip,
    /// What was asked before this, or in the same millisecond, does not count for it.
    pub read_at: Timestamp,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Listed {
    Item(Item),
    /// Something that is where items are, and whose name is not that of one.
    Unnamed(String),
}

/// Why an item has no latest revision that can be trusted. It holds this item, and an older revision does not stand in.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// There is no revision, and nobody spoke of one.
    Nothing,
    /// A wake names a later revision than there is.
    Lost {
        known: Revision,
        readable: Option<Revision>,
    },
    /// Another record is at the revision that a wake names.
    Diverged(Revision),
    /// Something in the history is wrong. Without a revision, it is not clear where.
    Broken { at: Option<Revision>, why: Damage },
    /// The store does not answer. This says nothing of the item.
    Unavailable(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Damage {
    /// It is not there, it cannot be read, or it is not what the store once stored.
    Corrupt(String),
    Invalid(Invalid),
    /// The record is about another item or another revision than its place says.
    Misplaced,
    /// It does not continue the revision before: that has another digest, or the starts are not those of before, in their order and
    /// as they were, followed by new ones against this very revision.
    Discontinuous,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublishError {
    /// The history went on after the expected tip, and this is its tip now. The request was not published and never will be.
    /// Read, and decide again.
    Stale(Tip),
    /// The operation is at this revision, with another record or after another tip.
    OperationReused(Tip),
    /// A start of the revision before is missing.
    LostStart(StartId),
    /// It is there, and not as it was.
    ChangedStart(StartId),
    /// It is as it was, and not in its place: a new one comes before it, or an earlier one after it.
    MovedStart(StartId),
    /// It is new, and against another revision than the one that this request makes.
    LateStart(StartId),
    Invalid(Invalid),
    /// The history cannot be continued. Also if the expected tip is not in it any more: then something was lost.
    Trouble(Trouble),
    /// The tip is still the expected one. This is only for now: if an earlier try of this very request was cut off, that one can
    /// still succeed. Keep the request, and try the same one again. If that does not help, a person has to look: a writer that was killed can leave a
    /// lock, and only a person can know that it is dead.
    NotPublished(String),
    /// It may have been published, and that could not be looked up. Try the same request again.
    Unsure(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("there is no revision"),
            Self::Lost {
                known,
                readable: None,
            } => write!(f, "revision {known} is known, and there is none"),
            Self::Lost {
                known,
                readable: Some(readable),
            } => {
                write!(
                    f,
                    "revision {known} is known, and the last one there is {readable}"
                )
            }
            Self::Diverged(revision) => {
                write!(f, "revision {revision} is another one than is known")
            }
            Self::Broken {
                at: Some(revision),
                why,
            } => write!(f, "revision {revision} {why}"),
            Self::Broken { at: None, why } => write!(f, "a revision {why}"),
            Self::Unavailable(reason) => write!(f, "the store does not answer: {reason}"),
        }
    }
}

impl fmt::Display for Damage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corrupt(reason) => write!(f, "cannot be read: {reason}"),
            Self::Invalid(reason) => write!(f, "is not valid: {reason}"),
            Self::Misplaced => f.write_str("is about something else"),
            Self::Discontinuous => f.write_str("does not continue the one before it"),
        }
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale(tip) => write!(f, "the tip is revision {} by now", tip.revision),
            Self::OperationReused(tip) => {
                write!(f, "the operation was used for revision {}", tip.revision)
            }
            Self::LostStart(id) => write!(f, "start {id} is missing"),
            Self::ChangedStart(id) => write!(f, "start {id} was changed"),
            Self::MovedStart(id) => write!(f, "start {id} is not in its place"),
            Self::LateStart(id) => write!(f, "start {id} is new, and against another revision"),
            Self::Invalid(reason) => reason.fmt(f),
            Self::Trouble(trouble) => trouble.fmt(f),
            Self::NotPublished(reason) => write!(f, "it was not published: {reason}"),
            Self::Unsure(reason) => write!(f, "it may have been published: {reason}"),
        }
    }
}

impl std::error::Error for Trouble {}
impl std::error::Error for PublishError {}
