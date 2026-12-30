//! What a fact proves about another moment, and what counts as a match in part.

use ono_handoff::facts::{ContentFact, Holder, MatchInPart, Observed, StartFact, Why};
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

fn every_start_fact() -> Vec<StartFact> {
    let in_part = MatchInPart::new(fields(&["key"]), fields(&["number"])).unwrap();
    vec![
        StartFact::NotStarted,
        StartFact::Queued,
        StartFact::Taken { ended: false },
        StartFact::Taken { ended: true },
        StartFact::Unknown(Why::Unconfirmed),
        StartFact::Unknown(Why::MatchedInPart(in_part)),
    ]
}

#[test]
fn a_later_answer_says_nothing_of_an_earlier_moment() {
    for fact in every_start_fact() {
        let seen = Observed { fact, at: THEN };
        assert_eq!(seen.as_of(BEFORE), None, "{seen:?}");
        assert_eq!(seen.as_of(THEN), Some(&seen.fact));
    }
}

#[test]
fn only_what_is_over_still_holds_later() {
    let lasting: Vec<StartFact> = every_start_fact()
        .into_iter()
        .filter(|fact| {
            Observed {
                fact: fact.clone(),
                at: THEN,
            }
            .as_of(AFTER)
            .is_some()
        })
        .collect();
    assert_eq!(
        lasting,
        [StartFact::NotStarted, StartFact::Taken { ended: true }]
    );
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
