//! `report_status`: what an agent says of its own turn (RFD 0013).
use super::*;
use crate::{
    delivery::Unread,
    report::{self, Mark, Refused, Summary},
};

impl Engine {
    /// Whether the worker of this connection has said that it knows of reports.
    pub(crate) fn worker_takes_reports(&mut self, does: bool) {
        self.questions.takes_reports = does;
    }

    /// Takes a report into the log of the caller's session. `waits` tells whether the caller
    /// still does, and is asked last.
    pub(crate) fn report_status(
        &mut self,
        caller: &Caller,
        marks: &[Mark],
        state: ReportState,
        summary: &Summary,
        waits: impl FnOnce() -> bool,
    ) -> io::Result<Result<(), Refused>> {
        let taken = match self.reporting(caller, marks) {
            Ok(id) => self.take_report(&id, state, summary, waits)?,
            Err(why) => Err(why),
        };
        if let Err(why) = &taken {
            let pid = caller.pid().unwrap_or_default();
            self.note(&format!("refused a report: {why} (pid {pid})"));
        }
        Ok(taken)
    }

    /// The session that it is for.
    fn reporting(&self, caller: &Caller, marks: &[Mark]) -> Result<String, Refused> {
        let id = match report::whose(&self.log, &self.roots, caller, marks) {
            Err(Refused::Caller(Refusal::NoTab)) if self.is_early(Refusal::NoTab) => {
                return Err(Refused::TooEarly);
            }
            found => found?,
        };
        // If there is none, nobody can tell. An older one hears of an event without meaning.
        if self.has_connection() && !self.questions.takes_reports {
            return Err(Refused::OldWorker);
        }
        Ok(id.to_owned())
    }

    fn take_report(
        &mut self,
        id: &str,
        state: ReportState,
        summary: &Summary,
        waits: impl FnOnce() -> bool,
    ) -> io::Result<Result<(), Refused>> {
        // What the last read after a gap included has to be handled before the next read.
        if !self.catch_up(id, CATCH_UP_MS)? {
            return Ok(Err(Refused::Unread(Unread::Behind)));
        }
        self.with_tab(id, Purpose::Look, |log, tab, clock| {
            log.report(id, state, summary, tab, clock, waits)
        })
    }
}
