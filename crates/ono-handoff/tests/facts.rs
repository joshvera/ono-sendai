//! What a fact proves about another moment, and what counts as a match in part.

use std::collections::BTreeSet;

use ono_handoff::facts::{
    ActionFact, Busy, ContentFact, Holder, Lasts, MatchInPart, Observed, PromptFact, Why,
};
use ono_handoff::names::{FieldName, Timestamp};

const ASKED: Timestamp = Timestamp(1_000);
const ANSWERED: Timestamp = Timestamp(1_005);
/// Before the question, at it, between the two, at the answer, and after it.
const MOMENTS: [u64; 5] = [999, 1_000, 1_002, 1_005, 1_006];

fn fields(names: &[&str]) -> Vec<FieldName> {
    names
        .iter()
        .map(|name| FieldName::try_from(*name).unwrap())
        .collect()
}

fn in_part() -> Why {
    Why::MatchedInPart(MatchInPart::new(fields(&["key"]), fields(&["number"])).unwrap())
}

fn prompt_facts() -> Vec<PromptFact> {
    vec![
        PromptFact::Queued,
        PromptFact::Refused,
        PromptFact::Taken { ended: false },
        PromptFact::Taken { ended: true },
        PromptFact::Unknown(Why::Cancelled),
        PromptFact::Unknown(Why::EndedUnknown),
        PromptFact::Unknown(Why::Unconfirmed),
    ]
}

fn action_facts() -> Vec<ActionFact> {
    vec![
        ActionFact::NotStarted,
        ActionFact::Started,
        ActionFact::Unknown(in_part()),
    ]
}

fn seen<T>(fact: T) -> Observed<T> {
    Observed {
        fact,
        asked_at: ASKED,
        answered_at: ANSWERED,
    }
}

/// The given moments of which the fact is known.
fn known_at<T: Lasts>(fact: T) -> BTreeSet<u64> {
    let seen = seen(fact);
    MOMENTS
        .into_iter()
        .filter(|moment| seen.as_of(Timestamp(*moment)).is_some())
        .collect()
}

const NEVER: BTreeSet<u64> = BTreeSet::new();

/// Also not at the moment of the answer: the state was read before that, or in the same millisecond.
#[test]
fn what_is_over_is_known_only_after_the_answer() {
    let after = BTreeSet::from([1_006]);
    for fact in prompt_facts() {
        let is_over = matches!(
            fact,
            PromptFact::Refused | PromptFact::Taken { ended: true }
        );
        let expected = if is_over { &after } else { &NEVER };
        assert_eq!(&known_at(fact.clone()), expected, "{fact:?}");
    }
    for fact in action_facts() {
        let is_known = !matches!(fact, ActionFact::Unknown(_));
        let expected = if is_known { &after } else { &NEVER };
        assert_eq!(&known_at(fact.clone()), expected, "{fact:?}");
    }
}

/// It was so at some moment of the span, and nobody can say at which.
#[test]
fn what_can_change_is_known_of_no_given_moment() {
    let contents = [
        ContentFact::Matches,
        ContentFact::Differs,
        ContentFact::Missing,
        ContentFact::Unknown,
    ];
    for fact in contents {
        assert_eq!(known_at(fact), NEVER, "{fact:?}");
    }
    let session = "h:session-b".try_into().unwrap();
    for fact in [Holder::Session(session), Holder::Vacant] {
        assert_eq!(known_at(fact.clone()), NEVER, "{fact:?}");
    }
}

/// Somebody has to vouch for a machine before its refusal counts.
#[test]
fn a_busy_answer_is_worth_nothing_by_default() {
    assert_eq!(Busy::default(), Busy::Unknown);
}

#[test]
fn a_match_in_part_says_what_agrees_and_what_is_not_proved() {
    let found =
        MatchInPart::new(fields(&["key", "time", "size"]), fields(&["job_number"])).unwrap();
    assert_eq!(found.by(), fields(&["key", "time", "size"]));
    assert_eq!(found.unproved(), fields(&["job_number"]));
}

#[test]
fn a_whole_match_or_none_is_no_match_in_part() {
    assert_eq!(
        MatchInPart::new(fields(&["key"]), vec![]),
        None,
        "all is proved"
    );
    assert_eq!(
        MatchInPart::new(vec![], fields(&["job_number"])),
        None,
        "nothing agrees"
    );
    assert_eq!(
        MatchInPart::new(fields(&["key"]), fields(&["key"])),
        None,
        "a field cannot be both"
    );
}
