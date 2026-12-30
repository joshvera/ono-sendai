//! What is asked about a record, and what follows from the answers.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::names::{FieldName, SessionAddress, StartId, Timestamp};
use crate::record::{ContentRef, Item, Record, Start};

/// Something that was seen, and the span in which it was so.
///
/// The state was read at one moment between the two times, and nobody knows at which. So the fact held at some moment of the
/// span, and this says nothing of any other: a prompt that was taken when somebody looked may have been waiting a second before,
/// and a content that matched may have changed before the answer was there.
///
/// An unknown fact without an answer that counts has the time at which the record was read, twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observed<T> {
    pub fact: T,
    /// When the question was asked.
    pub asked_at: Timestamp,
    /// When the answer was there. Never before `asked_at`, and by the same clock.
    pub answered_at: Timestamp,
}

impl<T: Lasts> Observed<T> {
    /// What this proves about one given moment. None is unknown.
    ///
    /// Only what [lasts](Lasts) is known of any given moment, and only of one after the answer. Two things in one millisecond can
    /// have come in either order, so that of the answer itself is not after it.
    pub fn as_of(&self, moment: Timestamp) -> Option<&T> {
        (self.answered_at < moment && self.fact.lasts()).then_some(&self.fact)
    }
}

/// Whether what was seen once stays so.
pub trait Lasts {
    fn lasts(&self) -> bool;
}

/// One answer of an ono tool, as it came. It is only looked at, and never stored: it can have a project's instructions in it.
#[derive(Clone, Debug)]
pub struct Reply {
    /// When the call was made. The answer counts only if this is later than when the record was read. The same millisecond is not
    /// later.
    pub asked_at: Timestamp,
    /// When its answer came. The `updatedAt` of a prompt is no substitute: it is by another clock, and ono keeps no earlier
    /// states.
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
    /// on naming a session that has ended. It counts only if it was asked for when the answer of `project` was there, or later.
    /// An earlier one can be of a session that has ended since.
    pub holder: Option<Reply>,
    /// One for each start that was a prompt.
    pub starts: BTreeMap<StartId, AboutPrompt>,
}

/// What is known of one prompt from ono.
#[derive(Clone, Debug)]
pub struct AboutPrompt {
    /// `agents_submission`, with the session and the request that the start names. Asked of the new holder instead, ono does not
    /// know the request.
    pub reply: Reply,
    /// What is known of the machine that this very prompt was sent to. Another start of the item can have gone to another one.
    pub busy: Busy,
}

/// What only the product knows. It is asked while `assess` runs, so it has to look then, and not answer from memory. Its times
/// are by the clock of the process that asks, and are those of its own look. What it asked for before the record was read, or in
/// the same millisecond, does not count: then the content, the action or the work is unknown.
pub trait ProductFacts {
    /// Whether the content that is retained now has the digest.
    ///
    /// Only the product knows what "retained" means. For a commit, look whether the retained head is that commit or descends
    /// from it. That a commit exists, or was the head once, is not enough: an amended one can be there for a moment, and then
    /// be reset. This crate knows nothing of commits, so it cannot notice.
    ///
    /// If the look fails, that is [`ContentFact::Unknown`], and not `Missing`.
    fn content(&self, item: &Item, content: &ContentRef) -> Observed<ContentFact>;

    /// Every piece of evidence that the product has on what this start asked for, also if they contradict each other. Empty if it
    /// has none. `assess` weighs them, so leave nothing out.
    ///
    /// - [`ActionFact::Started`] only by something that is bound to this very attempt.
    /// - [`ActionFact::NotStarted`] only if you have made sure that it never ran and never can. That there is no receipt, that
    ///   the tree is clean or that the session is idle is no evidence at all.
    /// - [`Why::MatchedInPart`] if a receipt agrees with the start in some fields, and another one is not proved, such as a job
    ///   number that only a report names.
    ///
    /// Say nothing of what ono answers. That a prompt was cancelled or refused says nothing of a job.
    fn start(&self, item: &Item, start: &Start) -> Vec<Observed<ActionFact>>;

    /// Whether the item needs anybody any more, by the product's own decision. That every turn has ended does not say so. An
    /// answer from before the list was begun counts as [`WorkFact::Unknown`], since the product may have opened the item again.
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
    /// Another content is retained there now.
    Differs,
    /// The product looked, and nothing is retained there.
    Missing,
    /// Nobody looked, or only before the record was read, or the look failed.
    Unknown,
}

impl Lasts for ContentFact {
    fn lasts(&self) -> bool {
        false
    }
}

/// What ono's answer proves of a prompt: whether an agent got it. It never says what came of the work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PromptFact {
    /// ono still has it to deliver. It may have been delivered before as well.
    Queued,
    /// It was never typed, and never will be. Only for a prompt with delivery `turn`, and only with [`Busy::NeverTyped`].
    Refused,
    /// An agent took it. ono does not say which: after a handover it can be the new holder. ono will not send it again, but if it
    /// had sent it to two sessions, the other one can still get its copy, and no answer shows that.
    Taken {
        /// Its turn is over. That is not the work: the turn may have failed, and what it began can still run.
        ended: bool,
    },
    Unknown(Why),
}

impl Lasts for PromptFact {
    fn lasts(&self) -> bool {
        match self {
            Self::Refused | Self::Taken { ended: true } => true,
            Self::Queued | Self::Taken { ended: false } | Self::Unknown(_) => false,
        }
    }
}

/// What the product's evidence proves of what a start asked for. ono's answers have no part in it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActionFact {
    /// It never ran, and never can. An agent may have the prompt all the same.
    NotStarted,
    /// Somebody took up this very attempt. That is no result.
    Started,
    Unknown(Why),
}

impl Lasts for ActionFact {
    fn lasts(&self) -> bool {
        match self {
            Self::NotStarted | Self::Started => true,
            Self::Unknown(_) => false,
        }
    }
}

/// What is known of one attempt. The two outcomes stay apart, and neither says that it is right to try again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartState {
    /// None if the start was no prompt.
    pub prompt: Option<Observed<PromptFact>>,
    pub action: Observed<ActionFact>,
}

/// What the answer `busy` to a prompt with delivery `turn` is worth.
///
/// It is a refusal only from an onod that stores what it types before it types it, and answers a repeated attempt from that. The
/// one in this repository was read to do so: see `docs/research/2026-12-30-what-ono-answers-a-new-holder.md`. No tool of ono
/// says which onod answered, so whoever runs it has to know.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Busy {
    #[default]
    Unknown,
    NeverTyped,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Why {
    /// Typed, and nobody can say whether the agent has it. A person has to decide in ono.
    Unconfirmed,
    /// Reported as taken, and no turn is known for it yet.
    NotLinked,
    /// ono will not deliver it any more. An agent may have had it before: the role moved, or a person resent or released it, and
    /// ono keeps no trace of that. It says so too if the session just ended, and nobody cancelled anything.
    Cancelled,
    /// `failed` with `unknown`: the session ended, and ono will not deliver it any more. An agent may have had it, and ono says the
    /// same if a person only said so and was wrong. As with [`PromptFact::Taken`], a second copy can still be on its way.
    EndedUnknown,
    /// Refused, by an onod that nobody vouches for: see [`Busy`]. An agent can have it, or still get it.
    Busy,
    /// ono knows no such agent or request. It says so too if the agent took it and was erased since, if the prompt still waits for
    /// the next holder of the role, and if it was not sent yet.
    NotFound,
    /// Nobody asked, or only before the record was read.
    Unread,
    /// The reply is about another agent or another request.
    AboutAnother,
    /// The reply cannot be understood, such as one from a later ono.
    Unreadable,
    /// The product has evidence for both.
    Contradictory,
    /// The product has no evidence.
    NoEvidence,
    /// The product has a receipt that may be that of this start. That is no proof that it started, and enough to doubt that it
    /// did not.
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

/// Who held the role at some moment of the span. By now it can be somebody else, so a command to ono needs its own check, such as
/// `expectedSession`, or `revision` with [`Assessment::account_revision`].
///
/// For a role that the project defines, this takes two answers, and the span is that of the first, about the project. A session
/// that has ended never lives again. So one that lived when the second was asked for had the role and lived in the span of the
/// first. The second proves nothing of who has the role by then.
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
/// Each fact has the span of the answer that it rests on. See [`Holder`] for the one that rests on two.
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
    pub starts: Vec<StartState>,
    /// What has to be cleared up first. All of them are about this item only.
    pub holds: Vec<Hold>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Hold {
    /// The content is not the one that the record means.
    Content(ContentRef, ContentFact),
    /// Something about this start is not cleared up. It is held if the product's evidence contradicts itself, and otherwise
    /// unless this is so:
    ///
    /// - A prompt: ono will not deliver it any more, **and** it is known what became of it.
    ///   - The first is so only if ono says now that it was taken, `cancelled`, `failed` with `unknown`, or refused by a machine
    ///     that is vouched for. Every other reply leaves it open, and so does none: `queued`, `unconfirmed`, `not_linked`, `busy`
    ///     without a voucher, "not found", and what cannot be understood.
    ///   - The second is so if an agent is known to have taken it, if it was refused and no receipt matches it in part, or if the
    ///     product has proof that it was started or never can be.
    ///   - So a proof that it was started is not enough: ono may be about to deliver it once more.
    /// - An `agents_create`: the product has proof that it was started. That it never can be is not enough: ono sends one without
    ///   an answer again whenever the machine connects, and no tool shows that.
    /// - A start by the product: it has proof that this was started, or never can be.
    Start(StartId),
    /// Nobody is known to hold the role.
    Holder,
}
