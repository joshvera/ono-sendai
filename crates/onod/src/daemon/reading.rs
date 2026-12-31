//! `status` and `pending` for `ono mcp handoff`. The store and the worker can be slow, so the
//! engine's lock is held only to find out who asks, and to pose a question.
use super::*;
use crate::{
    clock::SystemClock,
    delivery::Clock,
    engine::Reader,
    handoff::{self, Ono, Unanswered, Untold, Wanted},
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
        let told = ask_worker(self.shared, self.stream, question)
            .map_err(|error| Unanswered::Because(error.to_string()))?;
        match told.map_err(Unanswered::Because)? {
            Told::Found(Some(answers)) => Ok(answers),
            Told::Found(None) => Err(Unanswered::Moved),
            Told::Prompts(_) | Told::Settled | Told::Restart(_) => Err(Unanswered::Because(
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
    read: impl FnOnce(&GitStore, &ProjectId, &mut Worker) -> Result<T, Untold>,
) -> io::Result<Result<T, Untold>> {
    wait_for_tab(shared, caller)?;
    wait_for_hello(shared)?;
    let reader = match shared.engine()?.reader(caller) {
        Ok(reader) => reader,
        Err(refused) => return Ok(Err(refused.into())),
    };
    let mut worker = Worker {
        shared,
        stream,
        reader: &reader,
    };
    Ok(handoff::open(&reader.state, &reader.project)
        .and_then(|store| read(&store, &reader.project, &mut worker)))
}
