//! `agy` says `idle` once while it starts, between taking its launch prompt and sending it
//! (docs/research/2026-12-29-agy-startup-idle.md). Every order of its reports is in
//! drive/agy-start.spock.
mod common;
use common::*;
use ono_harnesses::event::*;
use ono_rex::{Change, RecordId, Removal, Status};
use onod::{delivery::Unrest, log::Log, process::ProcessIdentity};
use std::fs;

const PROMPT: Option<&str> = Some("Review the branch.");

/// Its tab has just been opened with a launch prompt.
fn prompted() -> Host {
    Host::launched(Harness::Agy, PROMPT)
}

/// The stray `idle` was its last report, after a `working`.
fn sending() -> Host {
    let mut h = prompted();
    h.report(Status::Working);
    h.report(Status::Idle);
    h
}

/// Every event so far, one word each.
fn told(h: &Host) -> String {
    let word = |event: &Lifecycle| match event {
        Lifecycle::Ready => "ready".to_owned(),
        Lifecycle::Working => "working".to_owned(),
        Lifecycle::Blocked { .. } => "blocked".to_owned(),
        Lifecycle::Unblocked { .. } => "unblocked".to_owned(),
        Lifecycle::TurnEnded { outcome, .. } => format!("{outcome:?}").to_lowercase(),
        Lifecycle::Ended { stranded: true, .. } => "stranded".to_owned(),
        Lifecycle::Ended { .. } => "ended".to_owned(),
        other => panic!("unexpected event {other:?}"),
    };
    let events: Vec<_> = h.s().events().iter().map(|e| word(&e.event)).collect();
    events.join(" ")
}

#[test]
fn a_launch_prompt_has_one_turn_that_no_idle_interrupts() {
    let mut h = sending();
    let turn = h.s().turn().map(str::to_owned);
    assert!(turn.is_some());
    h.report(Status::Working);
    assert_eq!(h.s().turn().map(str::to_owned), turn);
    h.report(Status::Done);
    assert_eq!(told(&h), "working completed ready");
}

#[test]
fn an_agy_that_says_idle_first_is_not_ready_before_its_turn_is_over() {
    let mut h = prompted();
    h.report(Status::Idle);
    assert_eq!(told(&h), "");
    h.report(Status::Working);
    h.report(Status::Done);
    assert_eq!(told(&h), "working completed ready");
}

#[test]
fn an_agy_without_a_launch_prompt_gets_ready_without_a_turn() {
    // A blank one is not passed on to it.
    for prompt in [None, Some(" \n")] {
        let mut h = Host::launched(Harness::Agy, prompt);
        h.report(Status::Working);
        assert_eq!(told(&h), "");
        h.report(Status::Idle);
        assert_eq!(told(&h), "ready", "{prompt:?}");
        h.report(Status::Working);
        h.report(Status::Idle);
        assert_eq!(told(&h), "ready working interrupted ready");
    }
}

#[test]
fn an_esc_is_told_at_once_when_the_launch_prompt_has_been_sent() {
    let mut h = sending();
    h.report(Status::Working);
    h.report(Status::Idle);
    assert_eq!(told(&h), "working interrupted ready");
}

#[test]
fn nothing_is_typed_or_stopped_while_agy_starts() {
    let mut h = prompted();
    let starting = Some(Unrest::Busy(BusyState::Starting));
    for status in [Status::Working, Status::Idle] {
        h.report(status);
        assert_eq!(h.send("a"), busy(BusyState::Starting));
        assert_eq!(h.log.unrest_known("s", &h.time).unwrap(), starting);
        let turn = h.s().turn().unwrap().to_owned();
        assert_eq!(h.stop(&turn), StopResult::Unavailable);
    }
    assert!(h.tab.pastes.is_empty());
    assert_eq!(h.tab.escapes, 0);

    // The `working` that ends the start is on its way. A stop that finds it presses Esc.
    h.queue(RecordId::Main, Status::Working);
    let turn = h.s().turn().unwrap().to_owned();
    assert_eq!(h.stop(&turn), StopResult::Sent);
    h.report(Status::Done);
    assert_eq!(h.send("a"), busy(BusyState::Typing));
    assert_eq!((h.tab.pastes.len(), h.tab.escapes), (1, 1));

    let mut h = Host::launched(Harness::Agy, None);
    h.report(Status::Working);
    assert_eq!(h.send("a"), busy(BusyState::Starting));
    assert_eq!(h.log.unrest_known("s", &h.time).unwrap(), starting);
    h.report(Status::Idle);
    assert_eq!(h.send("a"), busy(BusyState::Typing));
}

#[test]
fn a_launch_prompt_that_agy_never_sends_is_lost_after_fifteen_seconds() {
    let mut h = sending();
    h.tick(14_999);
    assert_eq!(told(&h), "working");
    h.tick(1);
    assert_eq!(told(&h), "working unknown ready");

    // Also if it has said nothing but `idle`.
    let mut h = prompted();
    h.report(Status::Idle);
    h.tick(14_999);
    assert_eq!(told(&h), "");
    h.tick(1);
    assert_eq!(told(&h), "unknown ready");
}

#[test]
fn a_start_is_not_over_until_rex_answers() {
    let mut h = sending();
    h.tab.timeout = true;
    h.tick(15_000);
    h.seconds(20);
    assert_eq!(told(&h), "working");
    h.tab.timeout = false;
    h.seconds(5);
    assert_eq!(told(&h), "working unknown ready");
}

#[test]
fn a_report_that_the_last_read_brings_gives_agy_its_time_again() {
    let mut h = prompted();
    h.report(Status::Working);
    h.queue(RecordId::Main, Status::Idle);
    h.tick(15_000);
    assert_eq!(told(&h), "working");
    h.tick(14_999);
    assert_eq!(told(&h), "working");
    h.tick(1);
    assert_eq!(told(&h), "working unknown ready");
}

#[test]
fn only_the_main_record_moves_the_deadline() {
    let mut h = sending();
    h.tick(10_000);
    h.queue(RecordId::Named("task".into()), Status::Working);
    h.flush();
    h.tick(5_000);
    assert_eq!(told(&h), "working unknown ready");
}

#[test]
fn agy_may_ask_a_person_for_as_long_as_it_takes() {
    let mut h = sending();
    let kind = "permission".to_owned();
    h.report(Status::Blocked { kind });
    h.seconds(60);
    assert_eq!(told(&h), "working blocked");
    // It had taken its prompt before, so this sends it.
    h.report(Status::Working);
    h.report(Status::Idle);
    assert_eq!(
        told(&h),
        "working blocked unblocked interrupted ready",
        "the start was over"
    );
}

#[test]
fn a_start_that_loses_its_status_goes_on() {
    let mut h = prompted();
    h.report(Status::Working);
    h.tab.records.clear();
    let (record, why) = (RecordId::Main, Removal::ByRex);
    h.log
        .change("s", Change::Removed { record, why }, &h.time)
        .unwrap();
    h.seconds(60);
    h.report(Status::Idle);
    assert_eq!(told(&h), "working unknown");
    h.report(Status::Working);
    h.report(Status::Done);
    assert_eq!(told(&h), "working unknown working completed ready");
}

#[test]
fn a_start_outlasts_a_restart_of_onod() {
    let mut h = sending();
    h.tick(14_000);
    let mut h = h.reopen();
    h.read();
    // The time that has passed does not count.
    h.tick(14_999);
    assert_eq!(told(&h), "working");
    h.report(Status::Working);
    h.report(Status::Done);
    assert_eq!(told(&h), "working completed ready");

    let mut h = sending().reopen();
    h.read();
    h.tick(15_000);
    assert_eq!(told(&h), "working unknown ready");

    // The stray one came while onod was down.
    let mut h = prompted();
    h.report(Status::Working);
    let mut h = h.reopen();
    h.queue(RecordId::Main, Status::Idle);
    h.tab.pending.clear();
    h.read();
    assert_eq!(told(&h), "working");
    h.report(Status::Working);
    h.report(Status::Done);
    assert_eq!(told(&h), "working completed ready");

    let mut h = Host::launched(Harness::Agy, None);
    h.report(Status::Working);
    let mut h = h.reopen();
    h.read();
    h.report(Status::Idle);
    assert_eq!(told(&h), "ready");
}

#[test]
fn an_exit_before_the_launch_prompt_is_done_is_stranded() {
    let exit = || Change::ChildExited {
        exit_code: 0,
        error: None,
    };
    let mut h = prompted();
    h.log.change("s", exit(), &h.time).unwrap();
    assert_eq!(told(&h), "stranded");
    let mut h = sending();
    h.log.change("s", exit(), &h.time).unwrap();
    assert_eq!(told(&h), "working stranded");
    h.seconds(20);
    assert_eq!(told(&h), "working stranded");
    let mut h = Host::launched(Harness::Agy, None);
    h.report(Status::Working);
    h.log.change("s", exit(), &h.time).unwrap();
    assert_eq!(told(&h), "ended");
}

#[test]
fn only_an_agy_that_onod_has_opened_has_a_start() {
    for harness in [Harness::Claude, Harness::Codex, Harness::Pi] {
        let mut h = Host::launched(harness, PROMPT);
        h.report(Status::Working);
        h.report(Status::Idle);
        let is_held = harness == Harness::Claude;
        let expected = if is_held { "" } else { " ready" };
        assert_eq!(told(&h), format!("working interrupted{expected}"));
    }
    let agent = ProcessIdentity::of(std::process::id());
    let mut h = Host::with_agent(Harness::Agy, agent);
    h.tab.reporter = agent.map(|agent| agent.pid);
    h.report(Status::Working);
    h.report(Status::Idle);
    assert_eq!(told(&h), "working interrupted ready");
}

/// Changes the one session file as another onod would have written it.
fn rewrite(h: Host, change: impl FnOnce(&mut serde_json::Value)) -> Host {
    let Host {
        log,
        dir,
        tab,
        time,
    } = h;
    drop(log);
    let files = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().path());
    let mut files = files.filter(|path| path.extension().is_some_and(|x| x == "session"));
    let file = files.next().unwrap();
    let mut state = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    change(&mut state);
    fs::write(&file, state.to_string()).unwrap();
    let log = Log::open(&dir.0).unwrap();
    Host {
        log,
        dir,
        tab,
        time,
    }
}

#[test]
fn a_session_file_from_before_has_no_start() {
    let mut h = prompted();
    h.report(Status::Working);
    let mut h = rewrite(h, |state| {
        let start = state.as_object_mut().unwrap().remove("start");
        assert_eq!(start, Some("prompted".into()));
    });
    h.read();
    h.report(Status::Idle);
    assert_eq!(told(&h), "working interrupted ready");
}
