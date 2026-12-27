//! What a prompt still does whose hook had given up before onod got to it
//! (specs/late-hook.spock). In here Rex counts instead of telling the time.
mod common;
use common::*;
use ono_harnesses::event::*;
use ono_rex::{RecordId, Status};
use onod::delivery::{Receipt, Slot};

/// onod has given up on "a", and its text may still be in the composer.
fn held() -> Host {
    let mut h = Host::new(Harness::Claude);
    h.report(Status::Idle);
    h.tab.swallows = true;
    assert_eq!(h.send("a"), busy(BusyState::Typing));
    h.tab.blind = true;
    h.seconds(20);
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Abandoned));
    h
}
fn now(h: &Host) -> u64 {
    h.s().records()[&RecordId::Main].updated_at
}
fn late(h: &mut Host, text: &str, gave_up_at: u64) -> bool {
    h.log
        .late_prompt("s", text, gave_up_at, &mut h.tab, &h.time)
        .unwrap()
}

#[test]
fn a_turn_that_ended_after_the_hook_gave_up_frees_the_tab() {
    for status in [Status::Done, Status::Error, Status::Resting] {
        let mut h = held();
        let gave_up_at = now(&h);
        h.report(status.clone());
        assert!(late(&mut h, &typed_text("a"), gave_up_at));
        assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
        assert_eq!(*h.s().slot(), Slot::Free, "{status:?}");
    }
}

/// The agent may be about to work on it.
#[test]
fn a_turn_that_ended_before_does_not() {
    let mut h = held();
    h.report(Status::Done);
    let gave_up_at = now(&h);
    assert!(late(&mut h, &typed_text("a"), gave_up_at));
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Taken));
    assert!(matches!(h.s().slot(), Slot::Submitted { .. }));
    h.report(Status::Working);
    assert_eq!(*h.s().slot(), Slot::Free);
}

#[test]
fn it_counts_the_same_if_rex_answers_only_later() {
    let mut h = held();
    let gave_up_at = now(&h);
    h.tab.timeout = true;
    h.queue(RecordId::Main, Status::Done);
    assert!(late(&mut h, &typed_text("a"), gave_up_at));
    assert!(matches!(h.s().slot(), Slot::Submitted { after: None, .. }));
    h.tab.timeout = false;
    h.flush();
    h.seconds(6);
    assert_eq!(*h.s().slot(), Slot::Free);
}

#[test]
fn a_prompt_that_onod_did_not_type_changes_nothing() {
    let mut h = held();
    let before = h.s().slot().clone();
    assert!(!late(&mut h, "a person's", 0));
    assert_eq!(*h.s().slot(), before);
    assert_eq!(h.s().receipt(&key()), Some(Receipt::Abandoned));
}

/// onod was at it when the hook gave up, and Rex answered after that.
#[test]
fn a_hook_can_give_up_while_onod_hears_it() {
    let mut h = Host::new(Harness::Claude);
    h.report(Status::Idle);
    h.send("a");
    let gave_up_at = now(&h);
    h.report(Status::Done);
    h.hook(&typed_text("a"));
    assert!(matches!(h.s().slot(), Slot::Submitted { .. }));
    assert!(late(&mut h, &typed_text("a"), gave_up_at));
    assert_eq!(*h.s().slot(), Slot::Free);
}
