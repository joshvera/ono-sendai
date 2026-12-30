//! What is asked about a record, and what follows from the answers.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::names::{FieldName, SessionAddress, StartId, Timestamp};
use crate::record::{ContentRef, Item, Record, Start};

/// Something that was seen, and when.
///
/// It says nothing of any earlier moment: a prompt that was taken when somebody looked may have been waiting a second before.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observed<T> {
    pub fact: T,
    /// When the answer was there. The state was read before that, and nobody knows how long before.
    pub at: Timestamp,
}

impl<T: Lasts> Observed<T> {
    /// What this proves about a moment. None is unknown: it was seen only later, or it was seen earlier and can have changed.
    pub fn as_of(&self, moment: Timestamp) -> Option<&T> {
        let holds = self.at == moment || (self.at < moment && self.fact.lasts());
        holds.then_some(&self.fact)
    }
}

/// Whether what was seen once stays so.
pub trait Lasts {
    fn lasts(&self) -> bool;
}

/// One answer of an ono tool, as it came. It is only looked at, and never stored: it can have a project's instructions in it.
#[derive(Clone, Debug)]
pub struct Reply {
    /// When the call was made. An answer to a call from before the record was read does not count.
    pub asked_at: Timestamp,
    /// When its answer came. This is when its facts were observed. The `updatedAt` of a prompt is no substitute: it is by
    /// another clock, and ono keeps no earlier states.
    pub answered_at: Timestamp,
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

/// What only the product knows. It is asked while `assess` runs, so it has to look then, and not answer from memory. What it
/// saw before the record was read does not count.
pub trait ProductFacts {
    /// Whether the content that is retained now has the digest.
    ///
    /// Only the product knows what "retained" means. For a commit, look whether the retained head is that commit or descends
    /// from it. That a commit exists, or was the head once, is not enough: an amended one can be there for a moment, and then
    /// be reset. This crate knows nothing of commits, so it cannot notice.
    fn content(&self, item: &Item, content: &ContentRef) -> Observed<ContentFact>;

    /// None if the product has nothing to say of this start.
    ///
    /// Say [`Why::MatchedInPart`] if there is a receipt that agrees with the start in some fields, and another one is not
    /// proved, such as a job number that only a report names. Do not round that up to [`StartFact::Taken`], and do not leave
    /// it out.
    ///
    /// Say [`StartFact::NotStarted`] only if you have made sure that it can never start: that there is no receipt yet is not
    /// enough. It settles a prompt only where ono will never say more.
    fn start(&self, item: &Item, start: &Start) -> Option<Observed<StartFact>>;

    /// Whether the item needs anybody any more, by the product's own decision. That every turn has ended does not say so.
    fn work(&self, record: &Record) -> Observed<WorkFact>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkFact {
    Open,
    /// The item leaves the pending view.
    Over,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentFact {
    Matches,
    Differs,
    Missing,
}

impl Lasts for ContentFact {
    fn lasts(&self) -> bool {
        false
    }
}

/// What is known of one attempt. None of these says that it is right to try again.
#[derive(Clone, Debug, Eq, PartialEq)]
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

impl Lasts for StartFact {
    fn lasts(&self) -> bool {
        match self {
            Self::NotStarted | Self::Taken { ended: true } => true,
            Self::Queued | Self::Taken { ended: false } | Self::Unknown(_) => false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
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
    /// The product has a receipt that may be that of this start. That is no proof that it started, and enough to doubt that it
    /// did not: with it, a prompt that ono calls cancelled or refused is unknown as well.
    MatchedInPart(MatchInPart),
}

/// Which fields of a receipt agree with a start, and which are not proved. It has the names of the fields only.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchInPart {
    by: Vec<FieldName>,
    unproved: Vec<FieldName>,
}

impl MatchInPart {
    /// None if it is no match in part: nothing agrees, nothing is left to prove, or a field is said to be both.
    pub fn new(by: Vec<FieldName>, unproved: Vec<FieldName>) -> Option<Self> {
        let is_in_part = !by.is_empty()
            && !unproved.is_empty()
            && !by.iter().any(|field| unproved.contains(field));
        is_in_part.then_some(Self { by, unproved })
    }

    /// Such as the key of an admission, its time and its size.
    pub fn by(&self) -> &[FieldName] {
        &self.by
    }

    /// Such as the number of a job.
    pub fn unproved(&self) -> &[FieldName] {
        &self.unproved
    }
}

/// Who holds the role as of the reply. By the next call it can be somebody else, so a command to ono needs its own check, such
/// as `expectedSession`, or `revision` with [`Assessment::account_revision`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Holder {
    Session(SessionAddress),
    Vacant,
    Unknown(WhyNoHolder),
}

impl Lasts for Holder {
    fn lasts(&self) -> bool {
        false
    }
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
///
/// Each fact has the time of the answer that it rests on, or of the later one if it rests on two. If nobody looked, it is
/// unknown as of when the record was read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assessment {
    /// The latest revision, whichever the wake named.
    pub record: Record,
    pub holder: Observed<Holder>,
    /// ono's directory revision in the reply about the project. It counts for the whole account and rises with any change to it,
    /// so the same holder under another revision can have lost the role and got it back.
    pub account_revision: Option<u64>,
    /// The decision, the acceptance, and then the evidence in its order.
    pub contents: Vec<Observed<ContentFact>>,
    /// One for each start of the record, in its order.
    pub starts: Vec<Observed<StartFact>>,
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
