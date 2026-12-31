//! The last `Stop` that left nothing behind (RFD 0014, section 4). Only a `Stop` says that
//! no wakeup and no cron is set, and it says so of the moment at which its hook runs.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanStop {
    /// The turn that was open then. The end of any other erases this.
    pub turn: String,
    /// The one that the hook named. A person can have switched the tab to another since.
    pub conversation: String,
    /// Which of the session's parts the agent wrote in, and how long that file was.
    pub part: usize,
    pub place: u64,
}

impl Session {
    pub fn clean_stop(&self) -> Option<&CleanStop> {
        self.clean_stop.as_ref()
    }
    /// In the order in which the tab wrote them.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
    /// The last event's number.
    pub fn sequence(&self) -> u32 {
        self.sequence
    }
    /// Whether `ono restart` is at this session.
    pub fn is_held_for_restart(&self) -> bool {
        self.held_for_restart
    }
    /// A turn of which nothing was heard can have set a wakeup.
    pub(super) fn forget_stop_of_another(&mut self, turn: &str) {
        self.clean_stop = self.clean_stop.take().filter(|stop| stop.turn == turn);
    }
}

impl Log {
    /// A `Stop` of the session's agent, heard in time. Call after `see`. Every one erases
    /// what the one before it said. `left_nothing` is whether it said so of the tab's own
    /// process, and then it counts for the turn that is open and in sight.
    pub fn note_stop(&mut self, id: &str, left_nothing: bool) -> io::Result<()> {
        let session = self.session(id)?;
        let stop = (left_nothing && !session.closing)
            .then(|| session.stop_now())
            .flatten();
        if session.clean_stop == stop {
            return Ok(());
        }
        self.update(id, |s| {
            s.clean_stop = stop;
            Ok(())
        })
    }
}
