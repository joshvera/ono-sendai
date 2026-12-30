//! Of which turn a report is (RFD 0013, section 2). The worker hears of turns later and by
//! another way, so only onod can tell, at the moment when it takes the report.
use crate::{
    delivery::{input::READ_MS, *},
    report::{MOST, Refused, Summary},
};

impl Log {
    /// Adds what the agent of this session says of its turn, or nothing if anything about
    /// that turn is in doubt. `waits` tells whether the caller still does.
    pub fn report(
        &mut self,
        id: &str,
        state: ReportState,
        summary: &Summary,
        tab: &mut impl Tab,
        clock: &impl Clock,
        waits: impl FnOnce() -> bool,
    ) -> io::Result<Result<(), Refused>> {
        let deadline = clock.awake_ms().saturating_add(READ_MS);
        let status = match self.checked_read(id, tab, clock, deadline)? {
            Ok(report) => report.status,
            Err(why) => return Ok(Err(Refused::Unread(why))),
        };
        // Its subagents cannot report, so `agy` itself works, whatever became of its hook. In
        // Claude Code it can be a subagent beside which the agent rests.
        if self.session(id)?.harness == Harness::Agy {
            self.remember(id, |s| {
                if let Some(turn) = &mut s.turn {
                    turn.rest_due = None;
                }
            })?;
        }
        let s = self.session(id)?;
        // Another call of the same turn can wait for an approval.
        let is_at_work = matches!(status, Status::Working | Status::Blocked { .. });
        let open = s.turn.as_ref().filter(|t| t.published && is_at_work);
        let Some(open) = open else {
            return Ok(Err(Refused::NoTurn));
        };
        // Not any doubt: one stays after each prompt's hook in Claude Code.
        if s.may_work_for_another() {
            return Ok(Err(Refused::Unclear));
        }
        if open.reports >= MOST {
            return Ok(Err(Refused::TooMany));
        }
        let turn = open.id.clone();
        // A harness hangs up if somebody stops the turn, and another one can have begun since.
        // So this comes after the read, which is what takes long.
        if !waits() {
            return Ok(Err(Refused::HungUp));
        }
        self.update(id, |s| {
            if let Some(open) = &mut s.turn {
                open.reports += 1;
                open.owes_rest = state != ReportState::Done;
            }
            let summary = summary.as_str().to_owned();
            s.emit(Lifecycle::Reported {
                turn,
                state,
                summary,
            })
        })?;
        Ok(Ok(()))
    }
}
