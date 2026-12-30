//! Where records are: `<root>/<project>/<scope>/<revision>.json`, each written once.
//!
//! The root is the product's, and is private: a record names sessions and contents. Keep it out of every public checkout.

use std::{fmt, io};

use serde::{Deserialize, Serialize};

use crate::names::{Digest, Revision, StartId, Timestamp};
use crate::record::{Invalid, Item, Record};

/// Says that there is something to look at. It can come late, twice or never, and nobody has to answer it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    pub item: Item,
    /// The latest when it was sent. If the files end before it, some are missing.
    pub revision: Revision,
}

/// The latest revision of an item, with a sound history behind it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Latest {
    pub record: Record,
    /// Of its file.
    pub digest: Digest,
    /// What was asked before this does not count for it.
    pub read_at: Timestamp,
}

/// Why an item has no latest revision that can be trusted. It holds this item, and an older revision does not stand in.
#[derive(Debug)]
pub enum Trouble {
    /// There is no revision at all.
    Nothing,
    /// There are later ones, or a wake names one.
    Missing(Revision),
    /// The file is no record.
    Corrupt(Revision, String),
    Invalid(Revision, Invalid),
    /// The file is about another item or another revision than its path says.
    Misplaced(Revision),
    /// It does not continue the one before it: that has another digest, or a start is gone or was changed.
    Conflicting(Revision),
    Unreadable(io::Error),
}

#[derive(Debug)]
pub enum PublishError {
    /// Somebody else has published this revision. Read theirs, and decide again.
    Taken(Revision),
    /// A start of the revision before is missing.
    LostStart(StartId),
    /// It is there, and not as it was.
    ChangedStart(StartId),
    Invalid(Invalid),
    /// The history cannot be continued.
    History(Trouble),
    /// Nothing was published.
    NotWritten(io::Error),
    /// It has its number, but may not survive a power failure. Read before you go on.
    Unsure(Revision, io::Error),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("there is no revision"),
            Self::Missing(revision) => write!(f, "revision {revision} is missing"),
            Self::Corrupt(revision, reason) => {
                write!(f, "revision {revision} is no record: {reason}")
            }
            Self::Invalid(revision, reason) => {
                write!(f, "revision {revision} is not valid: {reason}")
            }
            Self::Misplaced(revision) => {
                write!(f, "the file of revision {revision} is about something else")
            }
            Self::Conflicting(revision) => {
                write!(f, "revision {revision} does not continue the one before it")
            }
            Self::Unreadable(error) => write!(f, "the files cannot be read: {error}"),
        }
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Taken(revision) => write!(f, "somebody else has published revision {revision}"),
            Self::LostStart(id) => write!(f, "start {id} is missing"),
            Self::ChangedStart(id) => write!(f, "start {id} was changed"),
            Self::Invalid(reason) => reason.fmt(f),
            Self::History(trouble) => trouble.fmt(f),
            Self::NotWritten(error) => write!(f, "nothing was published: {error}"),
            Self::Unsure(revision, error) => write!(f, "revision {revision} may not last: {error}"),
        }
    }
}

impl std::error::Error for Trouble {}
impl std::error::Error for PublishError {}
