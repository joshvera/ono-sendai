//! `ono restart` (RFD 0010). For each session: look, close, wait for the end, ask the worker
//! to restore it, wait for the new one. Once a tab is closed this goes on by itself, whether
//! or not `ono` is still there.
use crate::caller::Caller;
use crate::{
    daemon::{Shared, WORKER_ANSWERS, change, first_look, gone, wait_for_hello},
    decision::MAX_WAIT_S,
    delivery::Unrest,
    engine::{Action, CloseOf, HostCommand, Next, Question, Refused, Restarted, Told, new_id},
    ipc::{self, Candidate, Holder, Outcome, Recovery, Response, Targets},
    restarted::{CANCELLED, RestartStep, Successor, close_for_restart, not_closed},
};
use ono_harnesses::event::HostReport;
use std::{
    io,
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};

const AGAIN: Duration = Duration::from_millis(500);
/// Rex can keep a closed tab for a minute or two.
const END_WITHIN: Duration = Duration::from_secs(180);
const UP_WITHIN: Duration = Duration::from_secs(120);
/// How often the worker is asked meanwhile whether it still has the new session.
const ASK_EVERY: Duration = Duration::from_secs(3);
/// How often the worker is asked to restore the role. Asking again changes nothing more.
const TRIES: u8 = 6;
const BETWEEN_TRIES: Duration = Duration::from_secs(5);

/// Which orchestrators `targets` means, with what stands in the way of each.
pub(super) fn plan(
    shared: &Shared,
    targets: &Targets,
    caller: &Caller,
) -> io::Result<Vec<Candidate>> {
    let candidates = shared.engine()?.restart_candidates(targets);
    let mut plan = Vec::new();
    for mut candidate in candidates {
        let session = &candidate.session;
        let worker = ask(shared, session, false)?;
        // A former orchestrator is still told that it is one until it ends.
        if matches!(&worker, Ok(said) if said.role != Holder::Same) {
            continue;
        }
        candidate.refusal = shared
            .engine()?
            .restart_refusal(session, caller)
            .or(match worker {
                Ok(said) => said.error,
                Err(why) => Some(why),
            });
        plan.push(candidate);
    }
    Ok(plan)
}

/// Restarts what the approval names, and says how it went for each.
pub(super) fn run(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    approval: &str,
) -> io::Result<()> {
    let approval = match change(shared, |engine| engine.start_restart(approval))? {
        Ok(approval) => approval,
        Err(Refused::NotApproved) => return ipc::send(stream, &Response::NotApproved),
        Err(Refused::Busy) => {
            return ipc::send(stream, &Response::RestartUnderWay);
        }
    };
    let _underway = Underway(shared);
    let wait = Duration::from_secs(approval.wait_s.min(MAX_WAIT_S));
    all(shared, stream, caller, approval.sessions, wait)
}

/// The one restart at a time, until it is dropped.
struct Underway<'a>(&'a Shared);
impl Drop for Underway<'_> {
    fn drop(&mut self) {
        // Without the engine onod stops, and then this is over too.
        if let Ok(mut engine) = self.0.engine() {
            engine.end_restart();
        }
    }
}

/// Deliveries to a session wait, until this is dropped.
struct Hold<'a>(&'a Shared, &'a str);
impl<'a> Hold<'a> {
    fn on(shared: &'a Shared, session: &'a str) -> io::Result<Self> {
        change(shared, |engine| engine.hold_for_restart(session, true))?;
        Ok(Self(shared, session))
    }
}
impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let Self(shared, session) = *self;
        // A failure here is one of the disk, on which `change` stops onod.
        let _ = change(shared, |engine| engine.hold_for_restart(session, false));
    }
}

fn all(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    sessions: Vec<String>,
    wait: Duration,
) -> io::Result<()> {
    for session in sessions {
        stream.set_nonblocking(true)?;
        // Nobody is told of the ones that have not started, so they are not.
        if gone(stream) {
            return Ok(());
        }
        let outcome = one(shared, stream, caller, &session, wait)?;
        let how = outcome.error.as_deref().unwrap_or("done");
        let note = format!("restart of {session}: {how} (role: {:?})", outcome.role);
        shared.engine()?.note(&note);
        stream.set_nonblocking(false)?;
        let outcome = Box::new(outcome);
        // It may be gone by now. The rest is still in the log.
        let _ = ipc::send(stream, &Response::Restarted { outcome });
    }
    let _ = ipc::send(stream, &Response::Done);
    Ok(())
}

fn one(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    session: &str,
    wait: Duration,
) -> io::Result<Outcome> {
    let mut outcome = Outcome {
        session: session.to_owned(),
        project_id: String::new(),
        project_name: String::new(),
        successor: None,
        closed: false,
        opened: false,
        role: Holder::Unknown,
        recovery: Recovery::Unverified,
        error: None,
    };
    let targets = Targets::AllOrchestrators;
    let found = shared.engine()?.restart_candidates(&targets);
    let Some(candidate) = found.into_iter().find(|c| c.session == session) else {
        outcome.role = role_now(shared, session)?;
        outcome.error = Some("it is not an open orchestrator any more".into());
        return Ok(outcome);
    };
    outcome.project_id = candidate.project_id;
    outcome.project_name = candidate.project_name;
    // Its own statement, so that the engine is free again for `role_now`.
    let refusal = shared.engine()?.restart_refusal(session, caller);
    if let Some(why) = refusal {
        (outcome.role, outcome.error) = (role_now(shared, session)?, Some(why));
        return Ok(outcome);
    }
    if let Err((role, why)) = may_restart(shared, session)? {
        (outcome.role, outcome.error) = (role, Some(why));
        return Ok(outcome);
    }
    // Over the whole of it: a tab that Rex closes late gets nothing typed meanwhile.
    let _hold = Hold::on(shared, session)?;
    if close(shared, stream, caller, session, wait, &mut outcome)? {
        follow_up(shared, session, &mut outcome)?;
    } else {
        outcome.role = role_now(shared, session)?;
    }
    Ok(outcome)
}

/// Where the worker says the role is.
fn role_now(shared: &Shared, session: &str) -> io::Result<Holder> {
    Ok(ask(shared, session, false)?.map_or(Holder::Unknown, |said| said.role))
}

/// Whether the worker would restart it, as of now.
fn may_restart(shared: &Shared, session: &str) -> io::Result<Result<(), (Holder, String)>> {
    Ok(match ask(shared, session, false)? {
        Err(why) => Err((Holder::Unknown, why)),
        Ok(Restarted {
            role,
            error: Some(why),
            ..
        }) => Err((role, why)),
        Ok(said) if said.role != Holder::Same => {
            Err((said.role, "it is not the orchestrator any more".into()))
        }
        Ok(_) => Ok(()),
    })
}

/// Waits for rest, then closes. True if the tab is closed, or may be.
fn close(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    session: &str,
    wait: Duration,
    outcome: &mut Outcome,
) -> io::Result<bool> {
    let deadline = Instant::now() + wait;
    let command = HostCommand {
        request: new_id()?,
        session: session.to_owned(),
        action: Action::Delete { erase: false },
    };
    let mut rested = false;
    // However short the wait is, the tab is looked at.
    let mut looked = false;
    let mut last = Unrest::Unread;
    loop {
        stream.set_nonblocking(true)?;
        let refused = if gone(stream) {
            Some(CANCELLED.to_owned())
        } else if looked && !rested && Instant::now() >= deadline {
            Some(format!("it was not at rest in time: {last}"))
        } else {
            None
        };
        if refused.is_some() {
            outcome.error = refused;
            return Ok(false);
        }
        if !rested {
            looked = true;
            match first_look(shared, |engine| engine.unrest(session), Option::is_none)? {
                None => rested = true,
                Some(Unrest::Ended) => {
                    outcome.error = Some("it ended by itself".into());
                    return Ok(false);
                }
                Some(why) => {
                    last = why;
                    thread::sleep(AGAIN);
                }
            }
            continue;
        }
        rested = false;
        if let Err((_, why)) = may_restart(shared, session)? {
            outcome.error = Some(why);
            return Ok(false);
        }
        // The worker may have taken a while, and much can change in that.
        if gone(stream) {
            continue;
        }
        // The last checks and the close are one step, so nothing of onod's comes between.
        let next = change(shared, |engine| {
            if let Some(why) = engine.restart_refusal(session, caller) {
                return Ok(RestartStep::Refused(why));
            }
            let steps = &mut CloseOf {
                engine,
                command: &command,
            };
            close_for_restart(steps, stream)
        })?;
        match next {
            RestartStep::Refused(why) => {
                outcome.error = Some(why);
                return Ok(false);
            }
            RestartStep::Wait(why) => last = why,
            RestartStep::Started(Next::Rex(work)) => {
                let finished = work.run();
                let report = change(shared, |engine| engine.complete(finished))?;
                let confirmed = matches!(
                    report,
                    Some(HostReport::HostResult {
                        result: ono_harnesses::event::HostResult::Ok,
                        ..
                    })
                );
                // Or may be: Rex can have taken the close and not said so.
                outcome.closed = true;
                if !confirmed {
                    outcome.error = Some("Rex did not confirm that it closed the tab".into());
                }
                return Ok(true);
            }
            RestartStep::Started(Next::Done(report)) => {
                outcome.error = Some(not_closed(&report));
                return Ok(false);
            }
            RestartStep::Started(Next::Wait | Next::Unknown) => shared.wait_for_change(AGAIN)?,
        }
    }
}

/// From the close to the new session.
fn follow_up(shared: &Shared, session: &str, outcome: &mut Outcome) -> io::Result<()> {
    let told = until(shared, END_WITHIN, |engine| {
        engine.end_is_told(session).then_some(())
    })?;
    if told.is_none() {
        outcome.role = role_now(shared, session)?;
        outcome.error.get_or_insert_with(|| {
            "its end was not reported to the worker in time, see `ono ls`".into()
        });
        return Ok(());
    }
    // It has ended, so it was closed, whatever Rex said.
    outcome.error = None;
    let mut answer = ask(shared, session, true)?;
    for _ in 1..TRIES {
        if answer.is_ok() {
            break;
        }
        thread::sleep(BETWEEN_TRIES);
        answer = ask(shared, session, true)?;
    }
    let said = match answer {
        Ok(said) => said,
        Err(why) => {
            outcome.error = Some(why);
            return Ok(());
        }
    };
    let Some(successor) = said.successor.clone() else {
        outcome.role = said.role;
        outcome.error = Some(
            said.error
                .unwrap_or_else(|| "the worker did not reopen the conversation".into()),
        );
        return Ok(());
    };
    let mut pending = Reopening::new(outcome, said);
    await_successor(shared, session, &successor, &mut pending)
}

/// Only the worker's explanation of the role is superseded by a later answer.
/// A refusal to apply the restart and a failed last lookup are independent failures.
struct Reopening<'a> {
    outcome: &'a mut Outcome,
    apply_error: Option<String>,
    lookup_error: Option<String>,
}

impl<'a> Reopening<'a> {
    fn new(outcome: &'a mut Outcome, mut said: Restarted) -> Self {
        let apply_error = if said.apply_failed {
            said.error.take()
        } else {
            None
        };
        outcome.successor = said.successor;
        outcome.role = said.role;
        outcome.recovery = said.recovery;
        outcome.error = said.error;
        Self {
            outcome,
            apply_error,
            lookup_error: None,
        }
    }

    /// False when the worker has dropped this successor or found a different one.
    fn refresh(&mut self, answer: Result<Restarted, String>) -> bool {
        let outcome = &mut self.outcome;
        self.lookup_error = None;
        match answer {
            Err(why) => {
                self.lookup_error = Some(why);
                outcome.role = Holder::Unknown;
                outcome.recovery = Recovery::Unverified;
            }
            Ok(said) if said.successor != outcome.successor => {
                outcome.role = if said.successor.is_some() {
                    Holder::Unknown
                } else {
                    said.role
                };
                outcome.recovery = Recovery::Unverified;
                return false;
            }
            Ok(said) => {
                outcome.role = said.role;
                outcome.recovery = said.recovery;
                if said.recovery != Recovery::Unverified || outcome.error.is_none() {
                    outcome.error = said.error;
                }
            }
        }
        true
    }

    fn arrived(&mut self, state: Successor) {
        self.outcome.arrived(state);
        for why in [self.lookup_error.take(), self.apply_error.take()]
            .into_iter()
            .flatten()
        {
            self.outcome.error = Some(match self.outcome.error.take() {
                Some(other) => format!("{why}. {other}"),
                None => why,
            });
        }
    }
}

/// Waits for the new tab. A failed open is the worker's to know: it drops the session, and the
/// role with it.
fn await_successor(
    shared: &Shared,
    session: &str,
    successor: &str,
    pending: &mut Reopening<'_>,
) -> io::Result<()> {
    let deadline = Instant::now() + UP_WITHIN;
    let mut state = Successor::NotYet;
    loop {
        until(shared, ASK_EVERY, |engine| {
            state = engine.successor(successor);
            matches!(state, Successor::Up | Successor::Gone).then_some(())
        })?;
        if !pending.refresh(ask(shared, session, false)?) {
            state = Successor::Gone;
            break;
        }
        let is_answered = state == Successor::Up && pending.outcome.role != Holder::Unknown;
        if is_answered || Instant::now() >= deadline {
            break;
        }
        if state == Successor::Up {
            thread::sleep(AGAIN);
        }
        // It has ended, and the worker has yet to hear of it.
        if state == Successor::Gone {
            thread::sleep(AGAIN);
        }
    }
    pending.arrived(state);
    Ok(())
}

/// Asks `ready` after each change until it answers or the time is over.
fn until<T>(
    shared: &Shared,
    within: Duration,
    mut ready: impl FnMut(&crate::engine::Engine) -> Option<T>,
) -> io::Result<Option<T>> {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ready(&*shared.engine()?) {
            return Ok(Some(found));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        shared.wait_for_change(AGAIN)?;
    }
}

/// Asks the worker, and waits for its answer. The error says why there is none.
fn ask(shared: &Shared, session: &str, apply: bool) -> io::Result<Result<Restarted, String>> {
    let question = Question::Restart {
        session: session.to_owned(),
        apply,
    };
    wait_for_hello(shared, || true)?;
    let request = match change(shared, |engine| engine.pose(question))? {
        Ok(request) => request,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let told = until_told(shared, &request)?;
    shared.engine()?.forget_question(&request);
    Ok(match told {
        Some(Ok(Told::Restart(said))) => Ok(said),
        Some(Err(why)) => Err(why),
        Some(Ok(_)) => Err("unexpected answer from the worker".into()),
        None => Err("the worker did not answer".into()),
    })
}

fn until_told(shared: &Shared, request: &str) -> io::Result<Option<Result<Told, String>>> {
    let deadline = Instant::now() + WORKER_ANSWERS;
    loop {
        if let Some(told) = shared.engine()?.told(request) {
            return Ok(Some(told));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        shared.wait_for_change(AGAIN)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::restarted::Finish;

    fn answer(recovery: Recovery, why: &str) -> Restarted {
        Restarted {
            successor: Some("new".into()),
            role: Holder::Vacant,
            recovery,
            error: Some(why.into()),
            apply_failed: false,
        }
    }

    fn report(applied: Restarted, latest: Result<Restarted, String>) -> Outcome {
        let mut outcome = Outcome {
            session: "old".into(),
            project_id: "p".into(),
            project_name: "star".into(),
            successor: None,
            closed: true,
            opened: false,
            role: Holder::Unknown,
            recovery: Recovery::Unverified,
            error: None,
        };
        let mut pending = Reopening::new(&mut outcome, applied);
        let current = pending.refresh(latest);
        pending.arrived(if current {
            Successor::Up
        } else {
            Successor::Gone
        });
        outcome
    }

    #[test]
    fn a_matching_refresh_replaces_the_explanation_and_the_advice_together() {
        let guided = answer(Recovery::WorkerGuided, "use projects_role");
        let legacy = answer(Recovery::Orchestrator, "vacant");
        let now = report(legacy.clone(), Ok(guided.clone()));
        assert_eq!(now.error, guided.error);
        assert_eq!(now.finish(), Finish::Nothing);
        let now = report(guided.clone(), Ok(legacy.clone()));
        assert_eq!(now.error, legacy.error);
        assert_eq!(now.finish(), Finish::Assign("new"));
        let restored = Restarted {
            role: Holder::New,
            error: None,
            ..guided.clone()
        };
        assert_eq!(report(guided, Ok(restored)).error, None);
    }

    #[test]
    fn an_independent_failure_survives_a_role_refresh() {
        let mut refused = answer(Recovery::WorkerGuided, "apply failed");
        refused.apply_failed = true;
        let guided = answer(Recovery::WorkerGuided, "use projects_role");
        let now = report(refused.clone(), Ok(guided.clone()));
        assert_eq!(
            now.error.as_deref(),
            Some("apply failed. use projects_role")
        );
        assert_eq!(now.finish(), Finish::Nothing);
        let now = report(guided, Err("disconnected".into()));
        assert_eq!(
            now.error.as_deref(),
            Some("disconnected. use projects_role")
        );
        assert_eq!(now.finish(), Finish::Nothing);
        let restored = Restarted {
            role: Holder::New,
            error: None,
            apply_failed: false,
            ..refused.clone()
        };
        assert_eq!(
            report(refused, Ok(restored)).error.as_deref(),
            Some("apply failed")
        );
    }

    #[test]
    fn an_unconfirmed_or_changed_successor_is_never_offered_the_role() {
        let legacy = answer(Recovery::Orchestrator, "vacant");
        for successor in [None, Some("different".into())] {
            let changed = Restarted {
                successor,
                ..legacy.clone()
            };
            let now = report(legacy.clone(), Ok(changed));
            assert_eq!(now.successor, None);
            assert_eq!(now.finish(), Finish::Wake);
        }
        for latest in [
            Ok(answer(Recovery::Unverified, "older")),
            Err("timeout".into()),
        ] {
            let now = report(legacy.clone(), latest);
            assert_eq!(now.finish(), Finish::Nothing);
        }
    }
}
