//! What a request over the socket waits for, each time that onod looks. For drives, which
//! cannot tell a request that waits from one that has not arrived. It changes no answer.
use crate::{
    daemon::{Daemon, Shared, serve},
    engine::Question,
};
use serde::Serialize;
use std::{
    io,
    os::unix::net::UnixStream,
    sync::{Arc, mpsc::Sender},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    Prompts,
    Decide,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Awaits {
    /// The worker has said nothing on this connection for so long, and still may.
    Hello { silent_ms: u64 },
    /// What the worker says to this question.
    Answer { request: String, is_connected: bool },
}

/// One look, which found that the request has to wait. Said with the engine's lock held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    pub asked: Asked,
    pub session: String,
    pub awaits: Awaits,
}

/// Who hears of the looks for one request.
pub(super) struct Watcher<'a> {
    looks: &'a Sender<Look>,
    asked: Asked,
    session: String,
}

impl<'a> Watcher<'a> {
    /// None for a question that `ono settle` and its like do not ask.
    pub(super) fn of(question: &Question, looks: &'a Sender<Look>) -> Option<Self> {
        let (asked, session) = match question {
            Question::Prompts { session } => (Asked::Prompts, session),
            Question::Decide(decision) => (Asked::Decide, &decision.session),
            Question::Restart { .. } | Question::Inbox { .. } | Question::LookUp { .. } => {
                return None;
            }
        };
        Some(Self {
            looks,
            asked,
            session: session.clone(),
        })
    }

    /// Never waits, since the engine's lock is held.
    pub(super) fn saw(&self, awaits: Awaits) {
        // Nobody may listen any more.
        let _ = self.looks.send(Look {
            asked: self.asked,
            session: self.session.clone(),
            awaits,
        });
    }
}

/// Serves connections as the socket does, for as long as the daemon runs.
#[derive(Clone)]
pub struct Desk(Arc<Shared>);

impl Desk {
    /// Returns once the request on this connection is over.
    pub fn serve(&self, stream: &UnixStream, looks: &Sender<Look>) -> io::Result<()> {
        serve(&self.0, stream, Some(looks))
    }
}

impl Daemon {
    /// For drives, which have sockets of their own.
    pub fn desk(&self) -> Desk {
        Desk(Arc::clone(&self.shared))
    }

    /// Whether onod has heard the worker's hello on this connection.
    pub fn is_greeted(&self) -> io::Result<bool> {
        Ok(self.shared.engine()?.is_greeted())
    }
}
