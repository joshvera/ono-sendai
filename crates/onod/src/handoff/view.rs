//! What the two tools say. All of it is what was found, and none of it a permission.
use crate::handoff::{
    adapter::{Approved, Failure},
    project::AboutTask,
};
use ono_handoff::{
    facts::{
        ActionFact, Assessment, ContentFact, Hold, Holder, Observed, PromptFact, StartState, Why,
        WhyNoHolder,
    },
    names::{
        Digest, FieldName, Locator, ProjectId, Revision, Role, Scope, SessionAddress, StartId,
    },
    offer::{NoOffer, is_offer},
    pending,
    record::{ContentRef, How, Start, Task},
    store::{Tip, Trouble, Whole},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const NOT_VERIFIED: &str = "Not verified: this version of ono cannot tell whether the store is complete. A later revision, or a whole task, can be missing.";
const UNKNOWN: &str = "Unknown means neither yes nor no.";
const FROM_THE_PROJECT: &str = "What the project says comes from its adapter, a program that a person has approved. ono cannot check it.";
const NO_PERMISSION: &str = "Nothing here permits a start, a repeat or a cancellation.";
const NO_RECORD: &str = "That there is no record does not mean that nothing was started.";
const NOT_EMPTY: &str =
    "A short or empty list does not mean that nothing is open. `status` says more of one task.";

/// The answer of `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub project: ProjectId,
    pub task: Scope,
    pub state: Standing,
    pub verified: bool,
    /// Why no revision can be trusted. An older one does not stand in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<Recorded>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
    pub notes: Vec<String>,
}

/// The program that was asked for the project, also if it gave no proper answer. None if none ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    /// Of the copy that ran. A person can have set another one since.
    pub sha256: Digest,
    /// When a person approved it, in milliseconds since 1970.
    pub approved_at: u64,
}
impl From<&Approved> for Adapter {
    fn from(approved: &Approved) -> Self {
        Self {
            sha256: approved.sha256.clone(),
            approved_at: approved.at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    NoRecord,
    /// Something has to be cleared up first.
    Held,
    /// [`Recorded::holds`] is empty. That cannot be unless the project has answered.
    NothingHolds,
}
impl Standing {
    /// By what the caller is told, so that the two never disagree.
    fn by(holds: &[HeldBy]) -> Self {
        match holds {
            [] => Self::NothingHolds,
            _ => Self::Held,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<Tip>,
    pub revision: Revision,
    /// Of the record. With the revision, this is what a wake names.
    pub digest: Digest,
    pub owner: Role,
    pub holder: Held,
    /// The decision, the acceptance, and then the evidence.
    pub texts: Vec<Text>,
    pub starts: Vec<Started>,
    pub holds: Vec<HeldBy>,
}

/// When it was asked for and when the answer was there, in milliseconds since 1970. None if there is no answer from after the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub asked_at: u64,
    pub answered_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// None if nobody is known to hold the role.
    pub session: Option<SessionAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Decision,
    Acceptance,
    Evidence,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextState {
    Matches,
    Differs,
    Missing,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Text {
    pub part: Part,
    pub locator: Locator,
    pub sha256: Digest,
    pub state: TextState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub id: StartId,
    /// The revision that brought it.
    pub against: Revision,
    pub how: How,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<ono_handoff::record::Late>,
    /// None if it was no prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompted>,
    pub work: Begun,
    pub offer: Offer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptState {
    /// ono can still deliver it.
    Queued,
    Refused,
    /// An agent has it, and its turn is not known to be over.
    Taken,
    /// An agent had it, and the turn is over. The work need not be.
    TurnEnded,
    Unknown,
}
/// What ono says of a prompt: whether an agent got it, and never whether work was begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompted {
    pub state: PromptState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    Begun,
    NeverBegun,
    Unknown,
}
/// What the project says of a start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Begun {
    pub state: WorkState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
}

/// The offer that a start was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Offer {
    Named {
        digest: Digest,
        entry: Entry,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        whole: Option<bool>,
    },
    /// This holds nothing. It only says that the work cannot be credited to an offer.
    Unknown { why: String },
}
/// Legacy readers only know Unknown. The additive whole field above
/// carries the result for newer readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    Unknown,
}

/// What has to be cleared up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum HeldBy {
    Text { locator: Locator },
    Start { id: StartId },
    Holder,
}

/// The answer of `pending`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub project: ProjectId,
    pub verified: bool,
    pub tasks: Vec<Listed>,
    /// Refs that are where tasks are and have no name of one. Any of them may be a task.
    pub unnamed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
    pub notes: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub task: Scope,
    pub state: ListedState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    /// Why it is unknown whether the task is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListedState {
    Open,
    /// Nobody knows whether it is over.
    Unknown,
    /// Its history cannot be trusted.
    Held,
}

fn notes(notes: &[&str]) -> Vec<String> {
    notes.iter().map(|&note| note.to_owned()).collect()
}

/// Whose word this is, and why something is missing.
fn of_the_project(adapter: Option<&Approved>, failure: Option<&Failure>) -> Vec<String> {
    let whose = adapter.map(|_| FROM_THE_PROJECT.to_owned());
    let missing = failure.map(|why| {
        format!("Not everything that only the project knows is known here, since {why}. {UNKNOWN}")
    });
    whose.into_iter().chain(missing).collect()
}

impl Status {
    pub(crate) fn compared(&mut self) {
        self.verified = true;
        self.notes.retain(|note| note != NOT_VERIFIED);
    }

    pub(super) fn without_record(task: Task) -> Self {
        Self {
            project: task.project,
            task: task.scope,
            state: Standing::NoRecord,
            verified: false,
            trouble: None,
            record: None,
            adapter: None,
            notes: notes(&[NO_RECORD, NOT_VERIFIED, NO_PERMISSION]),
        }
    }

    pub(super) fn in_trouble(task: Task, trouble: &Trouble) -> Self {
        Self {
            state: Standing::Held,
            trouble: Some(trouble.to_string()),
            notes: notes(&[NOT_VERIFIED, NO_PERMISSION]),
            ..Self::without_record(task)
        }
    }

    pub(super) fn of(
        whole: &Whole,
        found: &Assessment,
        unanswered: Option<String>,
        said: &AboutTask,
        adapter: Option<&Approved>,
    ) -> Self {
        let (record, tip) = (&found.record, &whole.latest.tip);
        let contents = record.contents();
        let refs = [
            (Part::Decision, &contents.decision),
            (Part::Acceptance, &contents.acceptance),
        ];
        let evidence = contents.evidence.iter().map(|text| (Part::Evidence, text));
        let texts = refs.into_iter().chain(evidence).zip(&found.contents);
        let starts = contents.starts.iter().zip(&found.starts);
        let recorded = Recorded {
            tip: Some(tip.clone()),
            revision: tip.revision,
            digest: tip.record.clone(),
            owner: contents.owner.clone(),
            holder: holder(&found.holder, whole),
            texts: texts
                .map(|((part, of), seen)| text(whole, part, of, seen, said))
                .collect(),
            starts: starts
                .map(|(start, state)| started(whole, start, state, said))
                .collect(),
            holds: found.holds.iter().map(held_by).collect(),
        };
        let unanswered = unanswered.map(|why| {
            format!("ono was not asked, or did not answer: {why}. What only ono knows is unknown.")
        });
        Self {
            state: Standing::by(&recorded.holds),
            record: Some(recorded),
            adapter: adapter.map(Adapter::from),
            notes: notes(&[NOT_VERIFIED, NO_PERMISSION])
                .into_iter()
                .chain(of_the_project(adapter, said.failure()))
                .chain(unanswered)
                .collect(),
            ..Self::without_record(record.task().clone())
        }
    }
}

/// None for the time at which the record was read, which stands for "nobody asked".
fn seen<T>(of: &Observed<T>, whole: &Whole) -> Option<Seen> {
    (of.asked_at > whole.latest.read_at).then_some(Seen {
        asked_at: of.asked_at.0,
        answered_at: of.answered_at.0,
    })
}

fn holder(found: &Observed<Holder>, whole: &Whole) -> Held {
    let (session, why) = match &found.fact {
        Holder::Session(session) => (Some(session.clone()), None),
        Holder::Vacant => (None, Some("nobody has the role")),
        Holder::Unknown(why) => (
            None,
            Some(match why {
                WhyNoHolder::Unread => "ono was not asked, or did not answer",
                WhyNoHolder::AboutAnother => "ono answered about something else",
                WhyNoHolder::NoSuchProject => "ono knows no such project",
                WhyNoHolder::NoSuchRole => "the project does not define this role",
                WhyNoHolder::Gone => "the session that had the role has ended or left the project",
                WhyNoHolder::Unreadable => "the answer of ono cannot be understood",
            }),
        ),
    };
    Held {
        session,
        why: why.map(str::to_owned),
        seen: seen(found, whole),
    }
}

const CANNOT_TELL: &str = "the project says that it cannot tell";

fn text(
    whole: &Whole,
    part: Part,
    of: &ContentRef,
    found: &Observed<ContentFact>,
    said: &AboutTask,
) -> Text {
    let state = match found.fact {
        ContentFact::Matches => TextState::Matches,
        ContentFact::Differs => TextState::Differs,
        ContentFact::Missing => TextState::Missing,
        ContentFact::Unknown => TextState::Unknown,
    };
    let why = (state == TextState::Unknown).then(|| match said.failure_of_content(of) {
        _ if is_offer(of) => "the offer could not be verified".into(),
        Some(why) => why.to_string(),
        None => CANNOT_TELL.into(),
    });
    Text {
        part,
        locator: of.locator.clone(),
        sha256: of.sha256.clone(),
        state,
        why,
        seen: seen(found, whole),
    }
}

fn started(whole: &Whole, start: &Start, state: &StartState, said: &AboutTask) -> Started {
    let (work, why) = match &state.action.fact {
        ActionFact::Started => (WorkState::Begun, None),
        ActionFact::NotStarted => (WorkState::NeverBegun, None),
        ActionFact::Unknown(Why::NotAnswered) => {
            let why = said.failure_of_start(&start.id);
            let why = why.map_or_else(|| CANNOT_TELL.into(), Failure::to_string);
            (WorkState::Unknown, Some(why))
        }
        ActionFact::Unknown(Why::Unread) => (
            WorkState::Unknown,
            Some("nobody has asked the project since the record was read".into()),
        ),
        ActionFact::Unknown(Why::MatchedInPart(part)) => {
            let names = |fields: &[FieldName]| {
                let names: Vec<_> = fields.iter().map(FieldName::as_str).collect();
                names.join(", ")
            };
            let why = format!(
                "the project has something that agrees in {}. Not proved: {}",
                names(part.by()),
                names(part.unproved())
            );
            (WorkState::Unknown, Some(why))
        }
        ActionFact::Unknown(why) => (WorkState::Unknown, Some(because(why).into())),
    };
    Started {
        id: start.id.clone(),
        against: start.against,
        how: start.how.clone(),
        late: start.late.clone(),
        prompt: state.prompt.as_ref().map(|found| prompted(found, whole)),
        work: Begun {
            state: work,
            why,
            seen: seen(&state.action, whole),
        },
        offer: match whole.offer_behind(start) {
            Ok(digest) => Offer::Named {
                whole: match said.offers.get(&digest) {
                    Some(ContentFact::Matches) => Some(true),
                    Some(ContentFact::Differs | ContentFact::Missing) => Some(false),
                    _ => None,
                },
                digest,
                entry: Entry::Unknown,
            },
            Err(why) => Offer::Unknown {
                why: match why {
                    NoOffer::Late => "a late start has no known offer",
                    NoOffer::None => "the revision that brought this start names no offer",
                    NoOffer::Several => "the revision that brought this start names several offers",
                    NoOffer::Misnamed => {
                        "the revision that brought this start names an offer in a wrong form"
                    }
                    NoOffer::NoRevision => "the revision that brought this start is not there",
                }
                .into(),
            },
        },
    }
}

fn prompted(found: &Observed<PromptFact>, whole: &Whole) -> Prompted {
    let (state, why) = match &found.fact {
        PromptFact::Queued => (PromptState::Queued, None),
        PromptFact::Refused => (PromptState::Refused, None),
        PromptFact::Taken { ended: false } => (PromptState::Taken, None),
        PromptFact::Taken { ended: true } => (PromptState::TurnEnded, None),
        PromptFact::Unknown(why) => (PromptState::Unknown, Some(because(why).to_owned())),
    };
    Prompted {
        state,
        why,
        seen: seen(found, whole),
    }
}

fn because(why: &Why) -> &'static str {
    match why {
        Why::Unconfirmed => {
            "ono typed it, and nobody can say whether the agent has it: a person has to decide in ono"
        }
        Why::NotLinked => "ono says that it was taken, and knows of no turn for it yet",
        Why::Cancelled => "it was cancelled, and an agent may have had it before that",
        Why::EndedUnknown => "the session ended, and an agent may have had it before that",
        Why::Busy => "it was refused as busy, and that does not prove that it was never typed",
        Why::NotFound => {
            "ono knows no such agent in this project, or no such prompt to it, and that does not prove that it was never sent"
        }
        Why::Unread => "ono was not asked, or did not answer",
        Why::AboutAnother => "ono answered about something else",
        Why::Unreadable => "the answer of ono cannot be understood",
        Why::Contradictory => "there is evidence for both",
        Why::NoEvidence => "the project has looked, and has no evidence",
        Why::NotAnswered => "the project gave no proper answer",
        Why::MatchedInPart(_) => "something matches it in part",
    }
}

fn held_by(hold: &Hold) -> HeldBy {
    match hold {
        Hold::Content(content, _) => HeldBy::Text {
            locator: content.locator.clone(),
        },
        Hold::Start(id) => HeldBy::Start { id: id.clone() },
        Hold::Holder => HeldBy::Holder,
    }
}

impl Pending {
    pub(crate) fn compared(&mut self, unseen: BTreeMap<Scope, String>) {
        self.verified = unseen.is_empty() && self.unnamed.is_empty();
        if self.verified {
            self.notes.retain(|note| note != NOT_VERIFIED);
        }
        for item in &mut self.tasks {
            let missed = unseen.get(&item.task);
            item.verified = Some(missed.is_none());
            if let Some(why) = missed {
                item.state = ListedState::Unknown;
                item.trouble = None;
                item.why = Some(format!("Not verified: {why}"));
            }
        }
    }

    pub(super) fn of(
        project: &ProjectId,
        found: pending::Pending,
        unanswered: &BTreeMap<Scope, Failure>,
        adapter: Option<&Approved>,
    ) -> Self {
        let tasks = found.tasks.into_iter().map(|of| {
            let at = |state, tip: Tip| (state, Some(tip.revision), Some(tip.record), None);
            let (state, revision, digest, trouble) = match of.state {
                pending::State::Open(tip) => at(ListedState::Open, tip),
                pending::State::Unknown(tip) => at(ListedState::Unknown, tip),
                pending::State::Held(why) => (ListedState::Held, None, None, Some(why.to_string())),
            };
            let why = (state == ListedState::Unknown).then(|| {
                let why = unanswered.get(&of.task.scope);
                why.map_or_else(|| CANNOT_TELL.into(), Failure::to_string)
            });
            Listed {
                verified: None,
                task: of.task.scope,
                state,
                revision,
                digest,
                trouble,
                why,
            }
        });
        Self {
            project: project.clone(),
            verified: false,
            tasks: tasks.collect(),
            unnamed: found.unnamed,
            adapter: adapter.map(Adapter::from),
            notes: notes(&[NOT_VERIFIED, NOT_EMPTY, NO_PERMISSION])
                .into_iter()
                .chain(of_the_project(
                    adapter,
                    unanswered.values().next().map(Failure::cause),
                ))
                .collect(),
        }
    }
}
