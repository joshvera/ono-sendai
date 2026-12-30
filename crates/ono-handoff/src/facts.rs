//! What is asked about a record, and what follows from the answers.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::names::{SessionAddress, StartId, Timestamp};
use crate::record::{ContentRef, Item, Record, Start};

/// One answer of an ono tool, as it came. It is only looked at, and never stored: it can have a project's instructions in it.
#[derive(Clone, Debug)]
pub struct Reply {
    /// When the call was made, not when its answer came. An answer to a call from before the record was read does not count.
    pub asked_at: Timestamp,
    /// The `structuredContent` of the result, also if that is an error. The text of `agents_submission` can have a line after
    /// its JSON, so do not parse that.
    pub content: Value,
}

/// What ono was asked for one record. Whatever is missing here is not known.
#[derive(Clone, Debug, Default)]
pub struct OnoFacts {
    /// `projects_get` with the ID of the record's project.
    pub project: Option<Reply>,
    /// `agents_get` of the session that `project` names as the holder. For any role but the orchestrator it is needed: ono goes
    /// on naming a session that has ended.
    pub holder: Option<Reply>,
    /// `agents_submission` for each start that was a prompt, with the session and the request that the start names. Asked of
    /// the new holder instead, ono does not know the request.
    pub starts: BTreeMap<StartId, Reply>,
}

/// What only the product knows. It is asked while `assess` runs, so it has to look then, and not answer from memory.
pub trait ProductFacts {
    /// Whether the content that is there now has the digest.
    fn content(&self, item: &Item, content: &ContentRef) -> ContentFact;

    /// None if the product has nothing to say of this start.
    ///
    /// Say [`StartFact::NotStarted`] only if you have made sure that it can never start: that there is no receipt yet is not
    /// enough. It settles a prompt only where ono will never say more.
    fn start(&self, item: &Item, start: &Start) -> Option<StartFact>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentFact {
    Matches,
    Differs,
    Missing,
}

/// What is known of one attempt. None of these says that it is right to try again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartFact {
    /// It was not taken, and never will be.
    NotStarted,
    /// ono still has it to deliver. After a handover of the orchestrator role, the old holder may have read it as well.
    Queued,
    /// An agent took it. ono does not say which: after a handover it can be the new holder.
    Taken {
        /// Its turn is over. That is not the work: the turn may have failed, and what it began can still run.
        ended: bool,
    },
    Unknown(Why),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Why {
    /// Typed, and nobody can say whether the agent has it. A person has to decide in ono.
    Unconfirmed,
    /// Reported as taken, and no turn is known for it yet.
    NotLinked,
    /// ono knows no such agent or request. It says so too if the agent took it and was erased since.
    NotFound,
    /// Cancelled, but the holder before the last handover may have read it.
    CancelledAfterItMayHaveBeenRead,
    /// Nobody asked, or only before the record was read.
    Unread,
    /// The reply is about another agent or another request.
    AboutAnother,
    /// The reply cannot be understood, such as one from a later ono.
    Unreadable,
    /// ono and the product do not agree.
    Contradictory,
    /// ono has no evidence for a start of this kind, and the product says nothing.
    NoEvidence,
}

/// Who holds the role as of the reply. By the next call it can be somebody else, so a command to ono needs its own check, such
/// as `expectedSession`, or `revision` with [`Assessment::account_revision`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Holder {
    Session(SessionAddress),
    Vacant,
    Unknown(WhyNoHolder),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WhyNoHolder {
    /// Nobody asked, or only before the record was read.
    Unread,
    /// The reply is about another project or another session.
    AboutAnother,
    /// ono knows no such project.
    NoSuchProject,
    /// The project does not define this role.
    NoSuchRole,
    /// ono names a session that has ended, or that is no member of the project any more.
    Gone,
    /// The reply cannot be understood.
    Unreadable,
}

/// What a new holder can know of one item. Nothing in it permits anything, and that there is no hold does not either.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assessment {
    /// The latest revision, whichever the wake named.
    pub record: Record,
    pub holder: Holder,
    /// ono's directory revision in the reply about the project. It counts for the whole account and rises with any change to it,
    /// so the same holder under another revision can have lost the role and got it back.
    pub account_revision: Option<u64>,
    /// One for each start of the record, in its order.
    pub starts: Vec<StartFact>,
    /// What has to be cleared up first. All of them are about this item only.
    pub holds: Vec<Hold>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Hold {
    /// The content is not the one that the record means.
    Content(ContentRef, ContentFact),
    /// It is not known what became of this start.
    Start(StartId, Why),
    /// Nobody is known to hold the role.
    Holder,
}
