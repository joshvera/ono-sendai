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
}

impl Ono for Worker<'_> {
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
        let told = ask_worker(self.shared, self.stream, question, Some(self.until))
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
    let began = Instant::now();
    wait_for_tab(shared, caller)?;
    let limits = shared.engine()?.adapter_limits();
    let until = began + limits.with_ono;
    if !wait_for_hello(shared, || Instant::now() < until && !gone(stream))? {
        return Ok(Err(Refused::TooEarly.into()));
    }
    let reader = match shared.engine()?.reader(caller) {
        Ok(reader) => reader,
        Err(refused) => return Ok(Err(refused.into())),
    };
    let mut worker = Worker {
        shared,
        stream,
        reader: &reader,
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
