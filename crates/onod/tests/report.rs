//! What onod answers to a report that it cannot place, or whose summary it does not take.
//! Whose a report is otherwise, and of which turn, is in `drive/report-status.spock`.
mod common;
#[path = "common/machine.rs"]
mod machine;
use common::*;
use machine::Machine;
use ono_harnesses::event::{Harness, ReportState};
use ono_rex::Status;
use onod::ipc::{self, Receiver, Request, Response};
use std::os::unix::net::UnixStream;

/// From this process, which runs in no tab that onod knows.
fn refusal(machine: &Machine, summary: &str) -> String {
    let onod = UnixStream::connect(ipc::socket(&machine.state())).unwrap();
    onod.set_read_timeout(Some(machine::LIMIT)).unwrap();
    let request = Request::ReportStatus {
        state: ReportState::Done,
        summary: summary.into(),
        marks: vec![],
    };
    ipc::send(&onod, &request).unwrap();
    match Receiver::new(&onod).receive().unwrap() {
        Some(Response::Error { message }) => message,
        other => panic!("expected a refusal: {other:?}"),
    }
}
fn started(host: Option<Host>) -> Machine {
    let mut machine = Machine::new(host);
    machine.start();
    machine
}

/// There is no Rex here, so onod cannot know who runs in the tab of its session.
#[test]
fn while_a_tab_is_not_known_yet_its_agent_is_told_to_try_again() {
    let mut host = Host::new(Harness::Claude);
    host.report(Status::Working);
    let machine = started(Some(host));
    assert_eq!(
        refusal(&machine, "All done."),
        "onod does not know this tab yet: try again in a few seconds"
    );
}

#[test]
fn one_that_runs_in_no_tab_is_told_so() {
    let refused = refusal(&started(None), "All done.");
    assert!(refused.contains("does not run in the tab"), "{refused}");
}

#[test]
fn onod_itself_checks_the_summary_whoever_sends_it() {
    let machine = started(None);
    assert_eq!(refusal(&machine, " \n "), "the summary is blank");
    let refused = refusal(&machine, "secret\u{1b}[2J");
    assert_eq!(refused, "the summary has the control character U+001B");
}
