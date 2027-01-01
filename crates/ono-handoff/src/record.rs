//! What the product publishes about one task.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::names::{
    ActionKind, CreateKey, Digest, Locator, ProjectId, ReceiptId, RequestId, Revision, Role, Scope,
    SessionAddress, StartId,
};

const VERSION: u32 = 1;

/// Which work this is. Each task has revisions of its own, and trouble with one says nothing about another.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub project: ProjectId,
    pub scope: Scope,
}

/// One content that the product retains as it is. It has to be about this task alone: a digest of a whole queue would differ
/// with every change to any other task.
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
    /// Every start of this task so far, also those that are over. First all of the revision before, in their order and unchanged,
    /// and then the new ones.
    pub starts: Vec<Start>,
}

/// One attempt to have something done. It goes unchanged into every later revision.
///
/// Publish it before you make the attempt. If the process dies in between, the next holder at least knows that there may have
/// been one. It is held then, and for good if it was a prompt that was never sent: ono cannot say that it never will be.
///
/// A forgotten start is marked late. It is held on the same terms as an ordinary start.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub id: StartId,
    /// The first revision to include the start. For an ordinary start it is also the revision it was made against.
    pub against: Revision,
    pub how: How,
    /// Present only for an attempt learned of later. Its origin is a
    /// claim, never evidence that it was made for a particular offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<Late>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Late {
    pub claimed: Option<Revision>,
}

/// How it was made, with what it takes to ask about this very attempt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum How {
    /// By `agents_prompt`.
    Prompt {
        /// The agent that the prompt was addressed to. Another one can have received it: what is sent to the orchestrator is for
        /// whoever has that role when it is delivered, and no reply says who got it.
        session: SessionAddress,
        request: RequestId,
    },
    /// By `agents_create`. No tool of ono shows the key, so only the product can say what became of it.
    Create { key: CreateKey },
    /// By the product itself. ono knows nothing of it.
    Product {
        kind: ActionKind,
        receipt: ReceiptId,
    },
}

/// One revision. It is valid on its own. Whether it continues the one before it is for whoever has both.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct Record {
    task: Task,
    revision: Revision,
    previous: Option<Digest>,
    contents: Contents,
}

impl Record {
    /// `previous` is the digest of the record before, as it is stored.
    pub fn new(
        task: Task,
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
            if let Some(claimed) = start.late.as_ref().and_then(|late| late.claimed)
                && claimed >= start.against
            {
                return Err(Invalid::ClaimNotEarlier(start.id.clone()));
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
            task,
            revision,
            previous,
            contents,
        })
    }

    /// The very bytes that are stored, and that every digest of a record is of.
    pub fn to_stored(&self) -> Result<Vec<u8>, String> {
        stored(self)
    }

    pub(crate) fn from_stored(bytes: &[u8]) -> Result<Self, Unreadable> {
        /// The rest can look different in another version.
        #[derive(Deserialize)]
        struct Versioned {
            version: u32,
        }
        let text = |error: serde_json::Error| Unreadable::Text(error.to_string());
        let Versioned { version } = serde_json::from_slice(bytes).map_err(text)?;
        if version != VERSION {
            return Err(Unreadable::Invalid(Invalid::Version(version)));
        }
        let stored: Stored = serde_json::from_slice(bytes).map_err(text)?;
        Self::try_from(stored).map_err(Unreadable::Invalid)
    }

    pub fn task(&self) -> &Task {
        &self.task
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

/// Every file that is stored has this form.
pub(crate) fn stored(value: &impl Serialize) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) enum Unreadable {
    Text(String),
    Invalid(Invalid),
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
    /// A late start can claim only an earlier revision.
    ClaimNotEarlier(StartId),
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
            Self::ClaimNotEarlier(id) => {
                write!(f, "late start {id} must claim an earlier revision")
            }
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
            Task { project, scope },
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
            task,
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
            project: task.project,
            scope: task.scope,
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
