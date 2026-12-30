//! What the product publishes about one item of work.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::names::{
    CreateKey, Digest, Locator, ProjectId, RequestId, Revision, Role, Scope, SessionAddress,
    StartId,
};

const VERSION: u32 = 1;

/// Which work this is. Each item has revisions of its own, and trouble with one says nothing about another.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub project: ProjectId,
    pub scope: Scope,
}

/// One content that the product retains as it is. It has to be about this item alone: a digest of a whole queue would differ
/// with every change to any other item.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContentRef {
    pub locator: Locator,
    /// Of the exact bytes.
    pub sha256: Digest,
}

/// What the product decides about a revision. Whether the work was accepted or declined is not here: that stays in the
/// product's own record, to which `decision` leads.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Contents {
    pub owner: Role,
    pub decision: ContentRef,
    pub acceptance: ContentRef,
    pub evidence: Vec<ContentRef>,
    /// Every start of this item so far, also those against earlier revisions, and also those that are over.
    pub starts: Vec<Start>,
}

/// One attempt to have something done. It goes unchanged into every later revision.
///
/// Publish it before you make the attempt. If the process dies in between, the next holder at least knows that there may have
/// been one.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub id: StartId,
    /// The revision that it was made against. A later revision does not change that.
    pub against: Revision,
    pub how: How,
}

/// How it was made, with what it takes to ask about this very attempt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum How {
    /// By `agents_prompt`.
    Prompt {
        /// The agent that the prompt was addressed to. Another one can have received it: see [`Reaches::Role`].
        session: SessionAddress,
        request: RequestId,
        reaches: Reaches,
    },
    /// By `agents_create`. No tool of ono shows the key, so only the product can say what became of it.
    Create { key: CreateKey },
    /// By the product itself. ono knows nothing of it.
    Product { kind: String, receipt: String },
}

/// Who can receive a prompt. This decides what `cancelled` is worth.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reaches {
    /// Only the session that it names: that one did not hold the orchestrator role, or the delivery was `turn`.
    Session,
    /// Whoever holds the orchestrator role when it is delivered. After a handover ono queues the prompt again, although the old
    /// holder may have read it, and can then report it as cancelled. If you are not sure, it is this one.
    Role,
}

/// One revision. It is valid on its own. Whether it continues the one before it is for whoever has both.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Record {
    item: Item,
    revision: Revision,
    previous: Option<Digest>,
    contents: Contents,
}

impl Record {
    /// `previous` is the digest of the record before, as it is stored.
    pub fn new(
        item: Item,
        revision: Revision,
        previous: Option<Digest>,
        contents: Contents,
    ) -> Result<Self, Invalid> {
        if previous.is_some() != (revision > Revision::FIRST) {
            return Err(Invalid::Previous(revision));
        }
        for (n, start) in contents.starts.iter().enumerate() {
            if start.against > revision {
                return Err(Invalid::StartFromLater(start.id.clone()));
            }
            // Under two IDs, one attempt would look like two.
            if contents.starts[..n]
                .iter()
                .any(|other| other.id == start.id || other.how == start.how)
            {
                return Err(Invalid::StartTwice(start.id.clone()));
            }
        }
        Ok(Self {
            item,
            revision,
            previous,
            contents,
        })
    }

    pub fn item(&self) -> &Item {
        &self.item
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn previous(&self) -> Option<&Digest> {
        self.previous.as_ref()
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }
}

/// Why something is no record.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Invalid {
    /// Written by a later version of this crate.
    Version(u32),
    /// Only the first revision has none before it.
    Previous(Revision),
    /// It says that it was made against a revision that does not exist yet.
    StartFromLater(StartId),
    /// Another start has the same ID, or is the same attempt.
    StartTwice(StartId),
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(version) => write!(f, "version {version} of a record is not known"),
            Self::Previous(revision) => {
                write!(
                    f,
                    "revision {revision} must name the one before it, unless it is the first"
                )
            }
            Self::StartFromLater(id) => write!(f, "start {id} was made against a later revision"),
            Self::StartTwice(id) => write!(f, "start {id} is there twice"),
        }
    }
}

impl std::error::Error for Invalid {}

/// A record as it is stored.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u32,
    project: ProjectId,
    scope: Scope,
    revision: Revision,
    /// Always there, so that a record that has lost it is no first revision.
    #[serde(deserialize_with = "Option::deserialize")]
    previous: Option<Digest>,
    owner: Role,
    decision: ContentRef,
    acceptance: ContentRef,
    evidence: Vec<ContentRef>,
    starts: Vec<Start>,
}

impl TryFrom<Stored> for Record {
    type Error = Invalid;
    fn try_from(stored: Stored) -> Result<Self, Invalid> {
        let Stored {
            version,
            project,
            scope,
            revision,
            previous,
            owner,
            decision,
            acceptance,
            evidence,
            starts,
        } = stored;
        if version != VERSION {
            return Err(Invalid::Version(version));
        }
        Self::new(
            Item { project, scope },
            revision,
            previous,
            Contents {
                owner,
                decision,
                acceptance,
                evidence,
                starts,
            },
        )
    }
}

impl From<Record> for Stored {
    fn from(record: Record) -> Self {
        let Record {
            item,
            revision,
            previous,
            contents,
        } = record;
        let Contents {
            owner,
            decision,
            acceptance,
            evidence,
            starts,
        } = contents;
        Self {
            version: VERSION,
            project: item.project,
            scope: item.scope,
            revision,
            previous,
            owner,
            decision,
            acceptance,
            evidence,
            starts,
        }
    }
}
