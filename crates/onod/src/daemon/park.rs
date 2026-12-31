//! Carries out `agents_park` (RFD 0014, section 4). What decides is in `engine/parking.rs`.
use crate::{
    daemon::{Shared, change, first_look},
    engine::{HostCommand, Park, ParkStep},
};
use ono_harnesses::event::HostReport;
use std::{io, time::Duration};

/// How long after a look that could not tell comes the next one.
const AGAIN: Duration = Duration::from_millis(500);

/// No restart of the session, until this is dropped.
struct Underway<'a>(&'a Shared, &'a str);
impl<'a> Underway<'a> {
    fn on(shared: &'a Shared, session: &'a str) -> io::Result<Self> {
        shared.engine()?.start_park(session);
        Ok(Self(shared, session))
    }
}
impl Drop for Underway<'_> {
    fn drop(&mut self) {
        // Without the engine onod stops, and then this is over too.
        if let Ok(mut engine) = self.0.engine() {
            engine.end_park(self.1);
        }
    }
}

/// None once the command is not `wanted` any more. The worker repeats it on its next
/// connection, and then it starts over.
pub(super) fn carry_out(
    shared: &Shared,
    command: &HostCommand,
    after: u32,
    wanted: impl Fn() -> bool,
) -> io::Result<Option<HostReport>> {
    let _underway = Underway::on(shared, &command.session)?;
    let mut park = Park::new(after);
    loop {
        let parts = shared.engine()?.parts_of(&command.session);
        park.read_ahead(&parts);
        let step = first_look(
            shared,
            // Reading ahead and every wait can outlast the connection that asked.
            |engine| match wanted() {
                true => engine.park(command, &mut park).map(Some),
                false => Ok(None),
            },
            |step| matches!(step, Some(ParkStep::Second)),
        )?;
        let Some(step) = step else {
            return Ok(None);
        };
        match step {
            ParkStep::Done(report) => return Ok(Some(report)),
            // `first_look` has waited.
            ParkStep::Second => {}
            ParkStep::Later => shared.wait_for_change(AGAIN)?,
            ParkStep::Rex(work) => {
                let finished = work.run();
                let report = change(shared, |engine| engine.complete(finished))?;
                if report.is_some() {
                    return Ok(report);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decision::{Decisions, Restarts},
        delivery::Place,
        engine::{Action, Engine, Settings},
        handoff::adapter::ProjectAdapters,
        log::Log,
        names::Names,
        worker::link::Approvals,
    };
    use ono_harnesses::event::{Harness, HostResult};
    use std::sync::TryLockError;

    /// A session that has ended is the shortest park: its first look has the answer.
    #[test]
    fn a_park_that_is_given_up_before_its_look_does_not_look() {
        let state = std::env::temp_dir().join(format!("onod-given-up-{}", std::process::id()));
        let sessions = state.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let mut log = Log::open(&sessions).unwrap();
        let place = Place {
            tab: "session:s/block:s".into(),
            cwd: state.clone(),
            config_dir: None,
            resumed_from: None,
            by_hand: None,
            effort_only: false,
            report_tool: false,
        };
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)
            .unwrap();
        log.leave("s").unwrap();
        drop(log);
        let engine = Engine::open(Settings {
            state: state.clone(),
            rex: state.join("no-rex.sock"),
            placeholder: vec!["unused".into()],
            reporter: None,
            approvals: Approvals::at(state.join("approval.json"), u32::MAX),
            decisions: Decisions::at(state.join("settle.json"), u32::MAX),
            restarts: Restarts::at(state.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(state.join("etc"), u32::MAX),
        })
        .unwrap();
        let (shared, _woken) = Shared::new(engine, state.join("sock")).unwrap();
        let after = u32::MAX;
        let command = HostCommand {
            request: "p".into(),
            session: "s".into(),
            action: Action::Park { after },
        };
        let done = carry_out(&shared, &command, after, || true).unwrap();
        let Some(HostReport::HostResult { result, .. }) = done else {
            panic!("{done:?}");
        };
        assert_eq!(result, HostResult::Ok);

        // The connection ends while onod reads the transcripts or waits for the engine. Then
        // it is over by the time that the park has the engine, and not before.
        let until_it_has_the_engine =
            || !matches!(shared.engine.try_lock(), Err(TryLockError::WouldBlock));
        let given_up = carry_out(&shared, &command, after, until_it_has_the_engine).unwrap();
        assert!(given_up.is_none(), "{given_up:?}");
        drop(shared);
        std::fs::remove_dir_all(state).unwrap();
    }
}
