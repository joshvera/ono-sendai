//! What a fact proves about another moment, and what counts as a match in part.

use ono_handoff::facts::{
    ActionFact, Busy, ContentFact, Holder, Lasts, MatchInPart, Observed, OnoFacts, PromptFact, Why,
};
use ono_handoff::names::{FieldName, Timestamp};

const BEFORE: Timestamp = Timestamp(999);
const THEN: Timestamp = Timestamp(1_000);
const AFTER: Timestamp = Timestamp(1_001);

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

/// Those of the facts, seen then, that say something of the moment.
fn known_at<T: Lasts + Clone>(facts: Vec<T>, moment: Timestamp) -> Vec<T> {
    let seen = facts.into_iter().map(|fact| Observed { fact, at: THEN });
    seen.filter_map(|seen| seen.as_of(moment).cloned())
        .collect()
}

#[test]
fn a_later_answer_says_nothing_of_an_earlier_moment() {
    assert_eq!(known_at(prompt_facts(), BEFORE), []);
    assert_eq!(known_at(action_facts(), BEFORE), []);
    assert_eq!(known_at(prompt_facts(), THEN), prompt_facts());
    assert_eq!(known_at(action_facts(), THEN), action_facts());
}

#[test]
fn only_what_is_over_still_holds_later() {
    let prompts = [PromptFact::Refused, PromptFact::Taken { ended: true }];
    assert_eq!(known_at(prompt_facts(), AFTER), prompts);
    assert_eq!(
        known_at(action_facts(), AFTER),
        [ActionFact::NotStarted, ActionFact::Started]
    );
}

/// Somebody has to vouch for a machine before its refusal counts.
#[test]
fn a_busy_answer_is_worth_nothing_by_default() {
    assert_eq!(OnoFacts::default().busy, Busy::Unknown);
}

#[test]
fn a_holder_and_a_content_can_change_at_any_time() {
    let holder = Observed {
        fact: Holder::Vacant,
        at: THEN,
    };
    let content = Observed {
        fact: ContentFact::Matches,
        at: THEN,
    };
    assert_eq!((holder.as_of(BEFORE), holder.as_of(AFTER)), (None, None));
    assert_eq!((content.as_of(BEFORE), content.as_of(AFTER)), (None, None));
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
