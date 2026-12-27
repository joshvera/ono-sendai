//! What a prompt still does whose hook had given up before onod got to it
//! (specs/late-hook.spock).
mod common;
use common::*;
use ono_harnesses::event::*;
use ono_rex::{Change, RecordId, Removal, Status};
use onod::delivery::{Abandoned, Note, Receipt, Slot};

/// onod types "a", and no hook comes.
fn typing() -> Host {
    let mut h = Host::new(Harness::Claude);
    h.report(Status::Idle);
    h.tab.swallows = true;
    assert_eq!(h.send("a"), busy(BusyState::Typing));
    h.tab.blind = true;
    h
}
/// onod has given up on "a", and its text may still be in the composer.
fn held() -> Host {
    let mut h = typing();
    h.seconds(20);
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Abandoned));
    h
}
fn late(h: &mut Host, text: &str) -> bool {
    h.log.late_prompt("s", text, &mut h.tab, &h.time).unwrap()
}
fn is_submitted(h: &Host) -> bool {
    matches!(h.s().slot(), Slot::Submitted { after: Some(_), .. })
}

#[test]
fn a_late_prompt_is_taken_and_a_tab_that_works_is_free() {
    let mut h = held();
    h.report(Status::Working);
    assert!(late(&mut h, &typed_text("a")));
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
    assert_eq!(*h.s().slot(), Slot::Free);
    assert!(!h.s().awaiting_link());
}

/// It can be the end of a turn that the agent started by itself, or of a job, and the
/// prompt's turn is still to come.
#[test]
fn no_end_of_a_turn_frees_the_tab_of_a_late_prompt() {
    for status in [Status::Done, Status::Error, Status::Resting] {
        let mut h = held();
        h.report(status.clone());
        assert!(late(&mut h, &typed_text("a")));
        assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
        assert!(is_submitted(&h), "{status:?}: {:?}", h.s().slot());
        assert!(!h.s().awaiting_link(), "{status:?}");
        h.report(Status::Working);
        assert_eq!(*h.s().slot(), Slot::Free, "{status:?}");
    }
}

/// At rest beside a job, the agent went on by itself while onod typed, and the hook that
/// would have said so was late as well. That was not the turn of this prompt.
#[test]
fn a_turn_that_ran_while_onod_typed_proves_nothing_to_a_late_prompt() {
    for end in [Status::Resting, Status::Done] {
        let mut h = Host::new(Harness::Claude);
        h.report(Status::Idle);
        h.report(Status::Working);
        h.queue(RecordId::Named("shell".into()), Status::Working);
        h.flush();
        h.report(Status::Resting);
        h.tab.swallows = true;
        assert_eq!(h.send("a"), busy(BusyState::Typing));
        h.tab.blind = true;
        h.report(Status::Working);
        h.report(end.clone());
        // With a hook in time that turn would have been the prompt's.
        assert!(late(&mut h, &typed_text("a")));
        assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
        assert!(is_submitted(&h), "{end:?}: {:?}", h.s().slot());
        h.report(Status::Working);
        assert_eq!(*h.s().slot(), Slot::Free, "{end:?}");
    }
}

/// Issue 90, with a hook that gave up. The turn was over when onod heard of its prompt, and
/// an agent that waits for mail starts no other. onod saw that turn end after its last
/// Enter, so the tab frees itself as a held one does.
#[test]
fn a_late_prompt_whose_turn_onod_saw_end_frees_the_tab_after_two_looks() {
    for (gave_up, restarts) in [(false, false), (true, false), (false, true)] {
        let what = format!("gave up: {gave_up}, restarts: {restarts}");
        let mut h = Host::new(Harness::Claude);
        h.report(Status::Idle);
        assert_eq!(h.send("a"), busy(BusyState::Typing));
        h.report(Status::Working);
        h.report(Status::Done);
        if gave_up {
            h.seconds(10);
            assert_eq!(h.s().slot(), &Slot::Unconfirmed(key()), "{what}");
        }
        assert!(late(&mut h, &typed_text("a")));
        assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
        assert!(is_submitted(&h), "{what}: {:?}", h.s().slot());
        if restarts {
            h = h.reopen();
            h.read();
            assert!(is_submitted(&h), "{what}: {:?}", h.s().slot());
            h.seconds(2);
        } else {
            h.seconds(4);
            assert!(
                is_submitted(&h),
                "{what}: a turn that it starts would show first"
            );
            h.seconds(1);
            assert!(is_submitted(&h), "{what}: one look is not enough");
            h.seconds(1);
        }
        assert_eq!(*h.s().slot(), Slot::Free, "{what}");
        assert!(h.s().gate_open(), "{what}");
        assert_eq!(h.log.unresolved().count(), 0, "{what}");
        assert_eq!(h.send("b"), busy(BusyState::Typing), "{what}");
    }
}

/// Without a turn that onod saw end with `done`, or with text in the composer, it stays
/// as it is until the agent works or a person decides.
#[test]
fn a_late_prompt_frees_no_tab_without_such_a_turn_or_with_text_in_the_composer() {
    for end in [None, Some(Status::Error), Some(Status::Idle)] {
        let mut h = Host::new(Harness::Claude);
        h.report(Status::Idle);
        assert_eq!(h.send("a"), busy(BusyState::Typing));
        if let Some(end) = &end {
            h.report(Status::Working);
            h.report(end.clone());
        }
        assert!(late(&mut h, &typed_text("a")));
        h.seconds(100);
        assert!(is_submitted(&h), "{end:?}: {:?}", h.s().slot());
    }
    let mut h = Host::new(Harness::Claude);
    h.report(Status::Idle);
    assert_eq!(h.send("a"), busy(BusyState::Typing));
    h.report(Status::Working);
    h.report(Status::Done);
    assert!(late(&mut h, &typed_text("a")));
    h.tab.composer = "a draft".into();
    h.seconds(100);
    assert!(is_submitted(&h), "{:?}", h.s().slot());
    h.tab.composer.clear();
    h.seconds(4);
    assert_eq!(*h.s().slot(), Slot::Free);
}

/// A person said `read` while the text was still there. That answer outlasts the prompt
/// that comes late, as a turn does.
#[test]
fn a_read_outlasts_a_late_prompt() {
    let mut h = given_up();
    assert!(h.settle(settle()).is_some());
    assert_eq!(h.s().slot(), &Slot::Dirty(key()));
    assert!(late(&mut h, &typed_text("a")));
    assert!(is_submitted(&h), "{:?}", h.s().slot());
    h.seconds(100);
    assert!(is_submitted(&h), "its text is still in the composer");
    h.tab.composer.clear();
    h.seconds(4);
    assert_eq!(*h.s().slot(), Slot::Free);
    assert!(h.s().gate_open());
}

/// The prompt comes late while the agent rests beside a shell, in the turn that onod saw
/// work since its Enter. The tab is free once that turn is over.
#[test]
fn a_late_prompt_beside_a_job_frees_the_tab_once_the_turn_is_over() {
    let shell = || RecordId::Named("shell".into());
    let mut h = Host::new(Harness::Claude);
    h.report(Status::Idle);
    assert_eq!(h.send("a"), busy(BusyState::Typing));
    h.report(Status::Working);
    h.queue(shell(), Status::Working);
    h.flush();
    h.report(Status::Resting);
    assert!(late(&mut h, &typed_text("a")));
    h.seconds(100);
    assert!(is_submitted(&h), "{:?}", h.s().slot());
    let ended = Change::Removed {
        record: shell(),
        why: Removal::Cleared,
    };
    h.tab.records.remove(&shell());
    h.log.change("s", ended, &h.time).unwrap();
    h.report(Status::Done);
    h.seconds(3);
    assert_eq!(*h.s().slot(), Slot::Free);
}

/// A `read` that still waits for its second look is given when the prompt comes, and kept.
#[test]
fn a_read_between_its_looks_outlasts_a_late_prompt() {
    let mut h = given_up();
    h.tab.composer.clear();
    assert_eq!(h.settle(settle()), None);
    assert!(late(&mut h, &typed_text("a")));
    assert!(is_submitted(&h), "{:?}", h.s().slot());
    h.seconds(4);
    assert!(is_submitted(&h), "a turn that it starts would show first");
    h.seconds(3);
    assert_eq!(*h.s().slot(), Slot::Free);
    let given = HostReport::Settled {
        key: key(),
        gate_open: false,
    };
    let answers = h.log.drain_reports();
    let times = answers.iter().filter(|a| **a == given).count();
    assert_eq!(times, 1, "the answer is given once: {answers:?}");
}

/// onod ticks often while a second look is due. A first look that something else has
/// overtaken asks for that no longer.
#[test]
fn a_tab_that_is_freed_between_its_two_looks_is_in_no_hurry() {
    for by_a_clear in [false, true] {
        let what = format!("by a clear: {by_a_clear}");
        let mut h = Host::new(Harness::Claude);
        h.report(Status::Idle);
        assert_eq!(h.send("a"), busy(BusyState::Typing));
        h.report(Status::Working);
        h.report(Status::Done);
        assert!(late(&mut h, &typed_text("a")));
        assert!(
            !h.s().is_urgent(),
            "{what}: the first look is five seconds away"
        );
        h.tick(5000);
        assert!(is_submitted(&h), "{what}: {:?}", h.s().slot());
        assert!(
            h.s().is_urgent(),
            "{what}: the second look is due in a second"
        );
        if by_a_clear {
            h.clear(clear("a"));
        } else {
            h.report(Status::Working);
        }
        assert_eq!(*h.s().slot(), Slot::Free, "{what}");
        assert!(!h.s().is_urgent(), "{what}");
    }
}

/// What freed the tab of one attempt says nothing about the next one, whichever way the
/// tab got free.
#[test]
fn the_next_attempt_starts_without_the_turn_of_the_one_before() {
    for by_a_clear in [false, true] {
        let what = format!("by a clear: {by_a_clear}");
        let mut h = Host::new(Harness::Claude);
        h.report(Status::Idle);
        assert_eq!(h.send("a"), busy(BusyState::Typing));
        h.report(Status::Working);
        h.report(Status::Done);
        assert!(late(&mut h, &typed_text("a")));
        assert!(is_submitted(&h), "{what}: {:?}", h.s().slot());
        if by_a_clear {
            h.clear(clear("a"));
        } else {
            h.report(Status::Working);
            h.report(Status::Done);
        }
        assert_eq!(*h.s().slot(), Slot::Free, "{what}");
        assert_eq!(h.send("b"), busy(BusyState::Typing), "{what}");
        h.seconds(100);
        assert_eq!(h.s().slot(), &Slot::Unconfirmed(key_of("b")), "{what}");
    }
}

/// The agent has the message already when its next attempt is between its two Enters.
#[test]
fn a_late_prompt_of_an_earlier_attempt_stops_the_next_one() {
    let mut h = given_up();
    let first = h.tab.pastes[0].clone();
    h.settle(release());
    h.clear(clear("a"));
    h.seconds(3);
    h.log.drain_notes();
    assert_eq!(h.deliver(&again("b", None)), busy(BusyState::Typing));
    assert!(late(&mut h, &first));
    h.tick(5000);
    assert_eq!(h.tab.enters, 0);
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
    let earlier = Note::Abandoned {
        key: Unresolved {
            attempt: "b".into(),
            ..key()
        },
        enters: 1,
        why: Abandoned::EarlierTaken,
    };
    let notes = h.log.drain_notes();
    assert!(notes.contains(&earlier), "{notes:?}");
}

/// For anything it asks Rex, every tab waits behind it, so it is to ask only for the
/// attempt that has the tab. This says which prompts those are. That the engine waits for
/// no other is not measured: no test has a Rex that lags.
#[test]
fn only_a_late_prompt_of_the_attempt_that_has_the_tab_asks_rex() {
    let asks = |h: &Host, text: &str| h.log.asks_rex_about("s", text).unwrap();
    let h = held();
    assert!(asks(&h, &typed_text("a")));
    assert!(!asks(&h, "a person's"));

    // The text of an earlier attempt is taken without a look at the tab.
    let mut h = given_up();
    let first = h.tab.pastes[0].clone();
    h.settle(release());
    h.clear(clear("a"));
    h.seconds(3);
    assert_eq!(h.deliver(&again("b", None)), busy(BusyState::Typing));
    assert!(!asks(&h, &first));
    assert!(asks(&h, &h.tab.pastes[1]));
}

#[test]
fn it_counts_the_same_if_rex_answers_only_later() {
    let mut h = held();
    h.tab.timeout = true;
    h.queue(RecordId::Main, Status::Done);
    assert!(late(&mut h, &typed_text("a")));
    assert!(matches!(h.s().slot(), Slot::Submitted { after: None, .. }));
    h.tab.timeout = false;
    h.flush();
    h.seconds(6);
    assert!(is_submitted(&h), "{:?}", h.s().slot());
    h.report(Status::Working);
    assert_eq!(*h.s().slot(), Slot::Free);
}

#[test]
fn a_prompt_that_onod_did_not_type_changes_nothing() {
    let mut h = held();
    let before = h.s().slot().clone();
    assert!(!late(&mut h, "a person's"));
    assert_eq!(*h.s().slot(), before);
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Abandoned));
}

/// onod heard it in time and expects its turn. Whatever comes of that hook later changes
/// nothing, or the next prompt's turn would be linked to this one.
#[test]
fn a_prompt_that_was_heard_in_time_is_not_heard_again() {
    let mut h = typing();
    assert!(h.hook(&typed_text("a")));
    let before = h.s().slot().clone();
    assert!(matches!(before, Slot::Submitted { after: Some(_), .. }));
    assert!(h.s().awaiting_link());
    h.report(Status::Done);
    assert!(!late(&mut h, &typed_text("a")));
    assert_eq!(*h.s().slot(), before);
    assert!(h.s().awaiting_link());
    h.report(Status::Working);
    assert_eq!(*h.s().slot(), Slot::Free);
    assert!(!h.s().awaiting_link());
}
