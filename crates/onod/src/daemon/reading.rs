//! `status` and `pending` for `ono mcp handoff`. The store, the worker and the project's adapter can be slow, so the
//! engine's lock is held only to find out who asks, to pose a question, and to write into the log.
use super::*;
use crate::{
    clock::SystemClock,
    delivery::Clock,
    engine::Reader,
    handoff::{self, Ono, Refused, Unanswered, Untold, Wanted, adapter::Asking},
};
use ono_handoff::{
    git::GitStore,
    names::{ProjectId, Timestamp},
};
use serde_json::Value;

/// The worker, asked for the agent that asks onod.
pub(super) struct Worker<'a> {
    shared: &'a Shared,
    stream: &'a UnixStream,
    reader: &'a Reader,
    /// All of the call has to be over then.
    until: Instant,
    pub(super) verifies: bool,
}

impl Ono for Worker<'_> {
    fn records(
        &mut self,
        query: ono_harnesses::inbox::InboxQuery,
    ) -> Result<ono_harnesses::inbox::InboxAnswer, String> {
        let question = Question::Inbox {
            session: self.reader.session.clone(),
            project: self.reader.project.clone(),
            query: Box::new(query),
        };
        if gone(self.stream) {
            return Err("Nobody waits for the answer".into());
        }
        match ask_worker(self.shared, self.stream, question, Some(self.until), None)
            .map_err(|e| e.to_string())??
        {
            Told::Inbox(answer) => Ok(answer),
            _ => Err("The worker answered another question".into()),
        }
    }

    fn now(&mut self) -> Timestamp {
        Timestamp(SystemClock.unix_ms())
    }

    fn look_up(&mut self, wanted: Vec<Wanted>) -> Result<Vec<Value>, Unanswered> {
        let question = Question::LookUp {
            session: self.reader.session.clone(),
            project: self.reader.project.clone(),
            wanted,
        };
        if gone(self.stream) {
            return Err(Unanswered::Because("nobody waits for the answer".into()));
        }
        let told = ask_worker(self.shared, self.stream, question, Some(self.until), None)
            .map_err(|error| Unanswered::Because(error.to_string()))?;
        match told.map_err(Unanswered::Because)? {
            Told::Found(Some(answers)) => Ok(answers),
            Told::Found(None) => Err(Unanswered::Moved),
            Told::Prompts(_)
            | Told::Settled
            | Told::RoleChanged
            | Told::Restart(_)
            | Told::Inbox(_) => Err(Unanswered::Because(
                "the worker answered another question".into(),
            )),
        }
    }
}

/// `read` is one of the two tools.
pub(super) fn read<T>(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    read: impl FnOnce(&GitStore, &ProjectId, &mut Worker, &mut Asking) -> Result<T, Untold>,
) -> io::Result<Result<T, Untold>> {
    let began = shared.worker_clock.now();
    wait_for_tab(shared, caller)?;
    let limits = shared.engine()?.adapter_limits();
    let until = began + limits.with_ono;
    if !wait_for_hello(shared, || {
        shared.worker_clock.now() < until && !gone(stream)
    })? {
        return Ok(Err(Refused::TooEarly.into()));
    }
    let (reader, verifies) = {
        let mut engine = shared.engine()?;
        match engine.reader(caller) {
            Ok(reader) => (reader, engine.records_available()),
            Err(refused) => return Ok(Err(refused.into())),
        }
    };
    let mut worker = Worker {
        shared,
        stream,
        reader: &reader,
        verifies,
        until,
    };
    let Reader {
        project,
        state,
        adapters,
        ..
    } = &reader;
    let is_waited_for = || !gone(stream);
    let mut adapter = Asking::new(adapters, project, &shared.turns, &is_waited_for).within(until);
    let found = handoff::open(state, project)
        .and_then(|store| read(&store, project, &mut worker, &mut adapter));
    adapter.end();
    let notes = adapter.notes();
    if !notes.is_empty() {
        let mut engine = shared.engine()?;
        for note in notes {
            engine.note(&note);
        }
    }
    Ok(found)
}
