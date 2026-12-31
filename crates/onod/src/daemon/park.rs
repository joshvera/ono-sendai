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
    while wanted() {
        let parts = shared.engine()?.parts_of(&command.session);
        park.read_ahead(&parts);
        let step = first_look(
            shared,
            |engine| engine.park(command, &mut park),
            |step| matches!(step, ParkStep::Second),
        )?;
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
    Ok(None)
}
