//! The park of a finished worker's tab (RFD 0014, section 4): two looks, a second apart, and
//! the close right behind the second. The waiting is in `daemon/park.rs`. onod says no event
//! of its own about it and holds nothing back.
use super::*;
use crate::{
    delivery::Unrest,
    park::Reading,
    restarted::{Closing, close_at_rest},
};

/// A park that is being carried out. Whoever does so has it, and a command that comes again
/// starts over.
#[derive(Debug)]
pub struct Park {
    after: u32,
    stage: Stage,
    reading: Reading,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Fresh,
    /// The first look found nothing.
    Looked,
    /// Rex was told to close the tab, and nobody knows whether it has.
    Sent,
}

/// What to do next.
pub enum ParkStep {
    Done(HostReport),
    /// onod cannot tell how the tab is. Look again later, and say nothing until then.
    Later,
    /// Look for the second time, in a second.
    Second,
    /// As `Next::Rex`. If `Engine::complete` cannot tell either, look again.
    Rex(Box<Work>),
}

impl Park {
    /// `after` is the last event that the worker had heard.
    pub fn new(after: u32) -> Self {
        Self {
            after,
            stage: Stage::Fresh,
            reading: Reading::default(),
        }
    }
    /// Reads the transcripts, which can be long, without the engine's lock. A look reads on
    /// from there, so what goes wrong here goes wrong again in it.
    pub fn read_ahead(&mut self, parts: &[Part]) {
        let _ = self.reading.read_on(parts);
    }

    /// After a look that could not tell, two more are needed.
    fn later(&mut self) -> ParkStep {
        if self.stage == Stage::Looked {
            self.stage = Stage::Fresh;
        }
        ParkStep::Later
    }
}

impl Engine {
    /// The transcripts of a session's tab.
    pub fn parts_of(&self, id: &str) -> Vec<Part> {
        let session = self.log.session(id);
        session.map_or_else(|_| vec![], |session| session.parts().to_vec())
    }

    /// Until `end_park` no `ono restart` closes the session.
    pub fn start_park(&mut self, id: &str) {
        self.parking.push(id.to_owned());
    }
    pub fn end_park(&mut self, id: &str) {
        if let Some(at) = self.parking.iter().position(|parked| parked == id) {
            self.parking.swap_remove(at);
        }
    }
    pub(super) fn is_being_parked(&self, id: &str) -> bool {
        self.parking.iter().any(|parked| parked == id)
    }

    /// Looks at the tab, and has it closed if this is the second look that finds nothing.
    pub fn park(&mut self, command: &HostCommand, park: &mut Park) -> io::Result<ParkStep> {
        let HostCommand {
            request, session, ..
        } = command;
        self.pump()?;
        let is_opening = self.opens.opening().any(|(_, opening)| opening == session);
        if is_opening || self.is_being_closed(session) {
            return Ok(park.later());
        }
        let steps = &mut Look {
            engine: self,
            command,
            park,
        };
        let found = match close_at_rest(steps)? {
            Ok(step) => return Ok(step),
            Err(found) => found,
        };
        let result = match found {
            Unrest::Ended => HostResult::Ok,
            // Only a look that finds the tab can refuse.
            Unrest::Unread | Unrest::Busy(BusyState::Closing | BusyState::RexUnavailable) => {
                return Ok(park.later());
            }
            _ if park.stage == Stage::Sent => not_closed(),
            why => HostResult::Failed {
                reason: why.to_string(),
            },
        };
        Ok(ParkStep::Done(report(request, session, result)))
    }

    /// What speaks against closing a tab that is at rest.
    fn park_refusal(&self, id: &str, park: &mut Park) -> io::Result<Option<String>> {
        let session = self.log.session(id)?;
        if session.sequence() > park.after {
            return Ok(Some("something has happened in the tab since".into()));
        }
        if session.is_held_for_restart() {
            return Ok(Some("`ono restart` is at it".into()));
        }
        if let Some(why) = self.lasting_refusal(session) {
            return Ok(Some(why));
        }
        let read = park.reading.read_on(session.parts());
        Ok(read.err().or_else(|| park.reading.speaks_against(session)))
    }
}

/// A close is never repeated: what Rex did with the first is not known, and a person can
/// have the tab in front of them again.
fn not_closed() -> HostResult {
    HostResult::Failed {
        reason: "Rex did not close the tab".into(),
    }
}

/// One look, and what follows from one that finds the agent at rest.
struct Look<'a> {
    engine: &'a mut Engine,
    command: &'a HostCommand,
    park: &'a mut Park,
}

impl Closing for Look<'_> {
    type Done = ParkStep;

    fn look(&mut self) -> io::Result<Option<Unrest>> {
        self.engine.unrest(&self.command.session)
    }

    fn hear(&mut self) -> io::Result<()> {
        self.engine.pump()
    }

    fn known(&mut self) -> io::Result<Option<Unrest>> {
        let (log, clock) = (&self.engine.log, &self.engine.clock);
        log.unrest_known(&self.command.session, clock)
    }

    fn close(&mut self) -> io::Result<ParkStep> {
        let Self {
            engine,
            command,
            park,
        } = self;
        let id = &command.session;
        let done = |result| Ok(ParkStep::Done(report(&command.request, id, result)));
        if park.stage == Stage::Sent {
            return done(not_closed());
        }
        if let Some(reason) = engine.park_refusal(id, park)? {
            return done(HostResult::Failed { reason });
        }
        if park.stage == Stage::Fresh {
            park.stage = Stage::Looked;
            return Ok(ParkStep::Second);
        }
        let tab = engine.tab(id)?.ok_or(io::ErrorKind::NotFound)?;
        let Some(link) = &engine.link else {
            return Ok(park.later());
        };
        let call = Call::Close {
            closer: link.closer(),
            tab,
            goal: Goal::Park,
        };
        let driver = Arc::clone(link.driver());
        park.stage = Stage::Sent;
        Ok(ParkStep::Rex(engine.send_off(command, driver, call, false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::settings;

    #[test]
    fn a_park_and_a_restart_of_one_session_refuse_each_other() {
        let state = std::env::temp_dir().join(format!("onod-parking-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        let place = Place {
            tab: "session:s/block:s".into(),
            cwd: state.clone(),
            config_dir: Some(state.clone()),
            resumed_from: None,
            by_hand: None,
            effort_only: false,
            report_tool: false,
        };
        let names = Names::default();
        engine
            .log
            .place("s", Harness::Claude, "boot", place, names, None)
            .unwrap();
        let is_parked = |engine: &Engine| {
            let why = engine.restart_refusal("s", &Caller::default()).unwrap();
            why == "the worker is closing it, since its agent is finished"
        };
        assert!(!is_parked(&engine));
        // The worker can ask again on a new connection before the first one has ended.
        engine.start_park("s");
        engine.start_park("s");
        engine.end_park("s");
        assert!(is_parked(&engine));
        engine.end_park("s");
        assert!(!is_parked(&engine));

        let is_restarted = |engine: &Engine| {
            let why = engine.park_refusal("s", &mut Park::new(u32::MAX)).unwrap();
            why.unwrap() == "`ono restart` is at it"
        };
        assert!(!is_restarted(&engine));
        engine.hold_for_restart("s", true).unwrap();
        assert!(is_restarted(&engine));
        engine.hold_for_restart("s", false).unwrap();
        assert!(!is_restarted(&engine));
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }
}
