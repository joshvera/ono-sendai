//! What is asked about a record, and what follows from the answers.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::names::{FieldName, SessionAddress, StartId, Timestamp};
use crate::record::{ContentRef, How, Record, Start, Task};
use crate::replies::{self, Named};
use crate::store::Latest;

/// Something that was seen, and the span in which it was so.
///
/// The state was read at one moment between the two times, and nobody knows at which. So the fact held at some moment of the
/// span, and this says nothing of any other: a prompt that was taken when somebody looked may have been waiting a second before,
/// and a content that matched may have changed before the answer was there.
///
/// An unknown fact without an answer that counts has the time at which the record was read, twice. So has an action of which the
/// product has evidence for both, and one that it was asked for and did not answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observed<T> {
    pub fact: T,
    /// When the question was asked.
    pub asked_at: Timestamp,
    /// When the answer was there. By the same clock, and never before `asked_at`: otherwise the two are wrong, nobody knows how, and
    /// it does not count.
    pub answered_at: Timestamp,
}

/// Whether what was asked for then can only have been seen after `began`.
fn counts(asked_at: Timestamp, answered_at: Timestamp, began: Timestamp) -> bool {
    asked_at > began && answered_at >= asked_at
}

impl<T> Observed<T> {
    /// Whether it was looked for after the caller had begun.
    pub(crate) fn is_since(&self, began: Timestamp) -> bool {
        counts(self.asked_at, self.answered_at, began)
    }

    fn unread(fact: T, read_at: Timestamp) -> Self {
        Self {
            fact,
            asked_at: read_at,
            answered_at: read_at,
        }
    }
}

impl<T: Lasts> Observed<T> {
    /// What this proves about one given moment. None is unknown.
    ///
    /// Only what [lasts](Lasts) is known of any given moment, and only of one after the answer. Two things in one millisecond can
    /// have come in either order, so that of the answer itself is not after it.
    pub fn as_of(&self, moment: Timestamp) -> Option<&T> {
        let is_known = self.asked_at <= self.answered_at && self.answered_at < moment;
        (is_known && self.fact.lasts()).then_some(&self.fact)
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
    /// When its answer came. One from before `asked_at` does not count. The `updatedAt` of a prompt is no substitute: it is by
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
    /// `agents_get` of the session that `project` names as the holder. For any role but the orchestrator it is needed: an ono from
    /// before RFD 0018 goes on naming a session that has ended, and its answer does not say which ono it is. It counts only if it was asked for when the answer of `project` was there, or later.
    /// An earlier one can be of a session that has ended since.
    pub holder: Option<Reply>,
    /// One for each start that was a prompt. One for any other start is ignored.
    pub starts: BTreeMap<StartId, AboutPrompt>,
}

/// What is known of one prompt from ono.
#[derive(Clone, Debug)]
pub struct AboutPrompt {
    /// `agents_submission`, with the session and the request that the start names. Asked of the new holder instead, ono does not
    /// know the request.
    pub reply: Reply,
    /// `agents_get` of the session that the start names, whoever holds the role by now. Only a prompt that is `unconfirmed` needs it:
    /// see [`Hold::Start`]. It can be asked for before `reply` or after it.
    pub session: Option<Reply>,
    /// What is known of the machine that this very prompt was sent to. Another start of the task can have gone to another one.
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
    fn content(&self, task: &Task, content: &ContentRef) -> Observed<ContentFact>;

    /// Every piece of evidence that the product has on what this start asked for, also if they contradict each other.
    ///
    /// **A product that has looked and found nothing returns one [`Why::NoEvidence`], with the times of its look.** An empty list says
    /// that nobody has looked. It becomes [`Why::Unread`] and holds the start, whatever ono says of it. If the product cannot tell, or
    /// its look failed, that is [`Why::NotAnswered`].
    ///
    /// `assess` weighs them in this order, so leave nothing out. The order of the list never decides whether a start is held:
    ///
    /// - If anything says that it was started, wholly or in part, and anything that it never can be, that is
    ///   [`Why::Contradictory`]. What does not count, since it was asked for too early, proves nothing. But it still speaks against
    ///   the opposite, so that work which was seen to run is never called "not started" by a later look.
    /// - Then [`Why::NotAnswered`], if it is anywhere in the list and whatever its times: what could not be asked may say the opposite.
    /// - Then a proof by a look that counts. If several say so, the span is that of the one which was answered first, since the fact is
    ///   known from then on.
    /// - Then, always by a look that counts, the first match in part, the first other reason in the list, and [`Why::NoEvidence`] only
    ///   if there is none: if one look found nothing and another could not tell, nobody knows.
    /// - If no look counts, it is [`Why::Unread`].
    ///
    /// What to say:
    ///
    /// - [`ActionFact::Started`] only by something that is bound to this very attempt.
    /// - [`ActionFact::NotStarted`] only if you have made sure that it never ran and never can. That there is no receipt, that
    ///   the tree is clean or that the session is idle is no evidence at all.
    /// - [`Why::MatchedInPart`] if a receipt agrees with the start in some fields, and another one is not proved, such as a job
    ///   number that only a report names.
    ///
    /// Say nothing of what ono answers. That a prompt was cancelled or refused says nothing of a job.
    fn start(&self, task: &Task, start: &Start) -> Vec<Observed<ActionFact>>;

    /// Whether the task needs anybody any more, by the product's own decision. That every turn has ended does not say so. An
    /// answer from before the list was begun counts as [`WorkFact::Unknown`], since the product may have opened the task again.
    fn work(&self, record: &Record) -> Observed<WorkFact>;
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkFact {
    Open,
    /// The task leaves the pending view.
    Over,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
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
    /// The product has looked and found nothing. Only a product says so, with the times of its look.
    NoEvidence,
    /// The product was to be asked and gave no proper answer, or it says that it cannot tell. Nobody knows what it would have said, so
    /// this holds the start whatever else is known, and whatever its times are.
    NotAnswered,
    /// The product has a receipt that may be that of this start. That is no proof that it started, and enough to doubt that it
    /// did not.
    MatchedInPart(MatchInPart),
}

/// Which fields of a receipt agree with a start, and which are not proved. It has the names of the fields only.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Fields", into = "Fields")]
pub struct MatchInPart {
    by: Vec<FieldName>,
    unproved: Vec<FieldName>,
}

/// [`MatchInPart`] as it is written.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    by: Vec<FieldName>,
    unproved: Vec<FieldName>,
}

impl TryFrom<Fields> for MatchInPart {
    type Error = &'static str;
    fn try_from(Fields { by, unproved }: Fields) -> Result<Self, Self::Error> {
        Self::new(by, unproved).ok_or("this is no match in part")
    }
}

impl From<MatchInPart> for Fields {
    fn from(MatchInPart { by, unproved }: MatchInPart) -> Self {
        Self { by, unproved }
    }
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
    /// ono names a session that has ended since, or that is no member of the project any more. An older ono also names one that had
    /// ended before.
    Gone,
    /// The reply cannot be understood.
    Unreadable,
}

/// What a new holder can know of one task. Nothing in it permits anything, and that there is no hold does not either.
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
    /// What has to be cleared up first. All of them are about this task only.
    pub holds: Vec<Hold>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Hold {
    /// The content is not known to be the one that the record means. With [`ContentFact::Unknown`], nobody knows: the look failed,
    /// or was too early.
    Content(ContentRef, ContentFact),
    /// Something about this start is not cleared up.
    ///
    /// **No start is cleared before the product has answered about it, by a look that counts.** What is known of the action has to be
    /// asked for after the record was read, and to be that it was started, that it never can be, a match in part, or
    /// [`Why::NoEvidence`]. Everything else holds the start, also one that an agent took: otherwise nobody knows whether the product
    /// has evidence for the opposite.
    ///
    /// It is held too if the product's evidence contradicts itself, or if it proves that a prompt was started which ono says was
    /// refused: one of the two is wrong, and nobody here can tell which. Otherwise it is held unless this is so:
    ///
    /// - A prompt: ono will not deliver it any more, **and** it is known what became of it.
    ///   - The first is so only if ono says now that it was taken, `cancelled`, `failed` with `unknown`, or refused by a machine
    ///     that is vouched for. Every other reply leaves it open, and so does none: `queued`, `unconfirmed`, `not_linked`, `busy`
    ///     without a voucher, "not found", and what cannot be understood. For the one exception see below.
    ///   - The second is so if an agent is known to have taken it, if it was refused and no receipt matches it in part, or if the
    ///     product has proof that it was started or never can be.
    ///   - So a proof that it was started is not enough: ono may be about to deliver it once more.
    /// - A prompt that is still `unconfirmed`: it had delivery `turn`, its session has ended, **and** the product has proof that it was
    ///   started. What became of the prompt stays unknown.
    ///   - Only a turn is for its session alone. ono can give any other prompt to the next holder of the role, and its answers do not
    ///     show whether it will.
    ///   - The end needs an answer of its own, [`AboutPrompt::session`], and that has to say `unavailable`. One that is `archived` can
    ///     still live, so whoever archives the agent takes this proof away.
    ///   - It rests on ono's word that the session has ended. If its process lives on, nothing here shows that.
    /// - An `agents_create`: the product has proof that it was started. That it never can be is not enough: ono sends one without
    ///   an answer again whenever the machine connects, and no tool shows that.
    /// - A start by the product: it has proof that this was started, or never can be.
    ///
    /// A start is held for as long as the product does not answer. And no later answer can clear these, so they are held for good:
    ///
    /// - A prompt whose agent was erased, also one that took it and finished. So archive an agent that an open task names, and do
    ///   not erase it.
    /// - A prompt that was unconfirmed when its session ended, unless it is the one above.
    /// - A prompt that was published here and never sent, since the writer died in between.
    /// - A prompt that ended as `busy`, if nobody vouches for the machine.
    /// - A prompt that stays `not_linked`, as long as its session lives.
    /// - An `agents_create` that never opened an agent. To repeat it with the same key and arguments is safe in ono, and it is a
    ///   decision that is never made here.
    ///
    /// Only the product's word that the work is over takes such a task off the [pending list](crate::pending::rebuild). That is a
    /// decision, and no proof of what became of the start.
    Start(StartId),
    /// Nobody is known to hold the role.
    Holder,
}

/// What the answers prove of the latest revision. It asks the product, and ono only through what the caller has asked already.
///
/// An answer counts only if it was asked for in a later millisecond than the one in which `latest` was read. It must be about this
/// project, this session and this request. The role is that of the record.
pub fn assess(latest: &Latest, ono: &OnoFacts, product: &impl ProductFacts) -> Assessment {
    let Latest {
        record, read_at, ..
    } = latest;
    let contents = record.contents();
    let mut holds = Vec::new();

    let refs: Vec<&ContentRef> = [&contents.decision, &contents.acceptance]
        .into_iter()
        .chain(&contents.evidence)
        .collect();
    let seen: Vec<Observed<ContentFact>> = refs
        .iter()
        .map(|content| {
            let seen = product.content(record.task(), content);
            if seen.is_since(*read_at) {
                seen
            } else {
                Observed::unread(ContentFact::Unknown, *read_at)
            }
        })
        .collect();
    for (content, seen) in refs.into_iter().zip(&seen) {
        if seen.fact != ContentFact::Matches {
            holds.push(Hold::Content(content.clone(), seen.fact));
        }
    }

    let mut starts = Vec::new();
    for start in &contents.starts {
        let evidence = product.start(record.task(), start);
        let about = ono.starts.get(&start.id);
        let state = StartState {
            prompt: prompt(start, about, *read_at),
            action: action(&evidence, *read_at),
        };
        let has_answered = has_answered(&state.action, *read_at);
        let is_over = is_over_with_its_session(start, about, *read_at);
        if !has_answered || !is_clear(start, &state, &evidence, is_over) {
            holds.push(Hold::Start(start.id.clone()));
        }
        starts.push(state);
    }

    let (holder, account_revision) = holder(record, ono, *read_at);
    if !matches!(holder.fact, Holder::Session(_)) {
        holds.push(Hold::Holder);
    }
    Assessment {
        record: record.clone(),
        holder,
        account_revision,
        contents: seen,
        starts,
        holds,
    }
}

/// The session about which `agents_get` has to be asked for [`OnoFacts::holder`], by the answer about the project. None if the answer
/// about the project is enough, or says nothing.
pub fn whom_to_ask(record: &Record, project: &Reply) -> Option<SessionAddress> {
    let role = &record.contents().owner;
    match replies::holder(&project.content, &record.task().project, role).0 {
        Named::IfItLives(session) => Some(session),
        Named::Known(_) => None,
    }
}

/// The session about which `agents_get` has to be asked for [`AboutPrompt::session`], by the answer about the prompt of this start. None
/// if its end could clear nothing: the start was no prompt, the prompt is not `unconfirmed`, or it was not for its session alone.
pub fn whose_end_matters(start: &Start, reply: &Reply) -> Option<SessionAddress> {
    let How::Prompt { session, request } = &start.how else {
        return None;
    };
    let fact = replies::prompt(&reply.content, session, request, Busy::Unknown);
    let is_open = fact == PromptFact::Unknown(Why::Unconfirmed);
    (is_open && replies::is_for_its_session_alone(&reply.content)).then(|| session.clone())
}

fn holder(record: &Record, ono: &OnoFacts, read_at: Timestamp) -> (Observed<Holder>, Option<u64>) {
    let unread = Holder::Unknown(WhyNoHolder::Unread);
    let project = match &ono.project {
        Some(reply) if counts(reply.asked_at, reply.answered_at, read_at) => reply,
        _ => return (Observed::unread(unread, read_at), None),
    };
    let role = &record.contents().owner;
    let (named, revision) = replies::holder(&project.content, &record.task().project, role);
    let fact = match named {
        Named::Known(holder) => holder,
        Named::IfItLives(session) => match &ono.holder {
            // Whoever lived in the millisecond of the first answer had the role then as well, so the two can share it.
            Some(reply)
                if reply.asked_at >= project.answered_at && reply.answered_at >= reply.asked_at =>
            {
                replies::if_it_lives(&reply.content, session)
            }
            _ => unread,
        },
    };
    let holder = Observed {
        fact,
        asked_at: project.asked_at,
        answered_at: project.answered_at,
    };
    (holder, revision)
}

/// None if the start was no prompt, whatever the caller has asked.
fn prompt(
    start: &Start,
    about: Option<&AboutPrompt>,
    read_at: Timestamp,
) -> Option<Observed<PromptFact>> {
    let How::Prompt { session, request } = &start.how else {
        return None;
    };
    Some(match about {
        Some(AboutPrompt { reply, busy, .. })
            if counts(reply.asked_at, reply.answered_at, read_at) =>
        {
            Observed {
                fact: replies::prompt(&reply.content, session, request, *busy),
                asked_at: reply.asked_at,
                answered_at: reply.answered_at,
            }
        }
        _ => Observed::unread(PromptFact::Unknown(Why::Unread), read_at),
    })
}

/// A receipt that matches in part does so as well.
fn speaks_for_it(seen: &Observed<ActionFact>) -> bool {
    matches!(
        seen.fact,
        ActionFact::Started | ActionFact::Unknown(Why::MatchedInPart(_) | Why::Contradictory)
    )
}

fn speaks_against_it(seen: &Observed<ActionFact>) -> bool {
    matches!(
        seen.fact,
        ActionFact::NotStarted | ActionFact::Unknown(Why::Contradictory)
    )
}

/// What all of the evidence proves together: see [`ProductFacts::start`].
fn action(evidence: &[Observed<ActionFact>], read_at: Timestamp) -> Observed<ActionFact> {
    let unknown = |why| Observed::unread(ActionFact::Unknown(why), read_at);
    if evidence.iter().any(speaks_for_it) && evidence.iter().any(speaks_against_it) {
        return unknown(Why::Contradictory);
    }
    let has_no_answer = |seen: &Observed<_>| seen.fact == ActionFact::Unknown(Why::NotAnswered);
    if evidence.iter().any(has_no_answer) {
        return unknown(Why::NotAnswered);
    }
    let new = || evidence.iter().filter(|seen| seen.is_since(read_at));
    let proof = new()
        .filter(|seen| !matches!(seen.fact, ActionFact::Unknown(_)))
        .min_by_key(|seen| (seen.answered_at, Reverse(seen.asked_at)));
    let in_part = || new().find(|seen| speaks_for_it(seen));
    let reason = || new().find(|seen| seen.fact != ActionFact::Unknown(Why::NoEvidence));
    let found = proof
        .or_else(in_part)
        .or_else(reason)
        .or_else(|| new().next());
    found.cloned().unwrap_or_else(|| unknown(Why::Unread))
}

/// Whether the product has said by a look that counts what it has on a start, also if that is nothing. Without that nobody knows
/// whether it has evidence for the opposite, so no start is cleared.
fn has_answered(action: &Observed<ActionFact>, read_at: Timestamp) -> bool {
    let is_an_answer = matches!(
        action.fact,
        ActionFact::Started
            | ActionFact::NotStarted
            | ActionFact::Unknown(Why::MatchedInPart(_) | Why::NoEvidence)
    );
    is_an_answer && action.is_since(read_at)
}

/// Whether an unconfirmed prompt can reach nobody any more: it was for its session alone, and that one has ended.
fn is_over_with_its_session(
    start: &Start,
    about: Option<&AboutPrompt>,
    read_at: Timestamp,
) -> bool {
    let (How::Prompt { session, .. }, Some(about)) = (&start.how, about) else {
        return false;
    };
    let has_ended = about.session.as_ref().is_some_and(|reply| {
        counts(reply.asked_at, reply.answered_at, read_at)
            && replies::has_ended(&reply.content, session)
    });
    has_ended && replies::is_for_its_session_alone(&about.reply.content)
}

/// Whether nothing about this start is left to clear up, once the product [has answered](has_answered): see [`Hold::Start`].
fn is_clear(
    start: &Start,
    state: &StartState,
    evidence: &[Observed<ActionFact>],
    is_over_with_its_session: bool,
) -> bool {
    let action = &state.action.fact;
    let is_proved = !matches!(action, ActionFact::Unknown(_));
    match (&start.how, &state.prompt) {
        (How::Create { .. }, _) => *action == ActionFact::Started,
        (How::Product { .. }, _) => is_proved,
        (How::Prompt { .. }, None) => false,
        (How::Prompt { .. }, Some(prompt)) => match &prompt.fact {
            PromptFact::Taken { .. } => true,
            // Not even by a look that was too early to count.
            PromptFact::Refused => !evidence.iter().any(speaks_for_it),
            PromptFact::Unknown(Why::Cancelled | Why::EndedUnknown) => is_proved,
            // What became of the prompt stays unknown.
            PromptFact::Unknown(Why::Unconfirmed) => {
                is_over_with_its_session && *action == ActionFact::Started
            }
            // ono can still deliver it, or nobody can tell.
            PromptFact::Queued | PromptFact::Unknown(_) => false,
        },
    }
}
