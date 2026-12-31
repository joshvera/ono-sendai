//! Who may read the records of handoffs (RFD 0017, section 3), and where these are.
use super::*;
use crate::handoff::{self, Refused, adapter::Limits};
use ono_handoff::names::ProjectId;

/// The agent that asks.
pub(crate) struct Reader {
    pub session: String,
    /// The one that it is in, as far as onod was told.
    pub project: ProjectId,
    /// onod's directory, with the configuration in it.
    pub state: PathBuf,
    pub adapters: ProjectAdapters,
}

impl Engine {
    /// Whether the worker of this connection has said that it knows `look_up`.
    pub(crate) fn worker_takes_lookups(&mut self, does: bool) {
        self.questions.takes_lookups = does;
    }

    /// How long a call may take.
    pub(crate) fn adapter_limits(&self) -> Limits {
        self.settings.project_adapters.limits()
    }

    /// Nothing is read under the engine's lock but this.
    pub(crate) fn reader(&mut self, caller: &Caller) -> Result<Reader, Refused> {
        let found = match handoff::whose(&self.log, &self.roots, caller) {
            Err(Refused::Caller(Refusal::NoTab)) if self.is_early(Refusal::NoTab) => {
                Err(Refused::TooEarly)
            }
            found => found.map(|(session, project)| (session.to_owned(), project)),
        };
        if let Err(why) = &found {
            let pid = caller.pid().unwrap_or_default();
            self.note(&format!("refused to read a handoff: {why} (pid {pid})"));
        }
        let (session, project) = found?;
        Ok(Reader {
            session,
            project,
            state: self.settings.state.clone(),
            adapters: self.settings.project_adapters.clone(),
        })
    }
}
