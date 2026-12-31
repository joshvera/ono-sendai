//! Caller checks and the socket rendezvous for the role inbox.
use crate::{
    caller::Caller,
    daemon::{Shared, ask_worker, gone, wait_for_hello, wait_for_tab},
    engine::{Question, Told},
    handoff::{self, inbox, writer::Refused},
    ipc::{self, Response},
};
use ono_handoff::{inbox::Entry, names::ProjectId};
use ono_harnesses::{
    handoff::Write,
    inbox::{InboxAnswer, InboxQuery},
};
use serde_json::Value;
use std::{
    io,
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

fn ask(
    shared: &Shared,
    stream: &UnixStream,
    session: String,
    project: ProjectId,
    query: InboxQuery,
) -> Result<InboxAnswer, String> {
    if gone(stream) {
        return Err("Nobody waits for the answer".into());
    }
    let question = Question::Inbox {
        session,
        project,
        query: Box::new(query),
    };
    let until = Instant::now() + Duration::from_secs(10);
    match ask_worker(shared, stream, question, Some(until)).map_err(|e| e.to_string())?? {
        Told::Inbox(answer) => Ok(answer),
        _ => Err("The worker answered another question".into()),
    }
}

fn reply(stream: &UnixStream, result: Result<Value, String>) -> io::Result<()> {
    let response = match result {
        Ok(answer) => Response::Inbox { answer },
        Err(message) => Response::Error { message },
    };
    ipc::send(stream, &response)
}

pub(crate) fn read(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    read: inbox::Read,
) -> io::Result<()> {
    wait_for_tab(shared, caller)?;
    let until = Instant::now() + Duration::from_secs(10);
    if !wait_for_hello(shared, || !gone(stream) && Instant::now() < until)? {
        return reply(stream, Err("The worker has not finished connecting".into()));
    }
    let (reader, online) = {
        let mut engine = shared.engine()?;
        (engine.reader(caller), engine.inbox_available())
    };
    let result = reader.map_err(|e| e.to_string()).and_then(|reader| {
        let project = reader.project;
        let answer = online
            .then(|| {
                ask(
                    shared,
                    stream,
                    reader.session,
                    project.clone(),
                    read.query(),
                )
            })
            .transpose()?;
        if let Some(InboxAnswer::Refused { reason }) = answer {
            return Err(reason);
        }
        let store = handoff::open(&reader.state, &project);
        inbox::read(
            store.as_ref().map_err(ToString::to_string),
            &project,
            &read,
            answer,
        )
    });
    reply(stream, result)
}

pub(crate) fn record(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    sign: Write,
    proposal: handoff::records::Proposal,
) -> io::Result<()> {
    wait_for_tab(shared, caller)?;
    let (reader, writer, online) = {
        let mut engine = shared.engine()?;
        (
            engine.reader(caller),
            engine.writer(caller, sign)?,
            engine.records_available(),
        )
    };
    let result = reader.map_err(|why| why.to_string()).and_then(|reader| {
        let writer =
            writer.map_err(|_| "The harness did not vouch for a main-agent record call")?;
        if writer.tool != ono_harnesses::handoff::Tool::Record || writer.session != reader.session {
            return Err("The caller's sign does not match the record call".into());
        }
        if !online {
            return Err("Writing requires a connection to a worker with record support".into());
        }
        let store = handoff::open(&reader.state, &reader.project).map_err(|e| e.to_string())?;
        let done = handoff::records::publish(&store, &reader.project, proposal, |query| {
            ask(
                shared,
                stream,
                reader.session.clone(),
                reader.project.clone(),
                query,
            )
        })?;
        serde_json::to_value(done).map_err(|why| why.to_string())
    });
    reply(stream, result)
}

pub(crate) fn write(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    sign: Write,
    entry: Entry,
) -> io::Result<()> {
    wait_for_tab(shared, caller)?;
    let (writer, state, online) = {
        let mut engine = shared.engine()?;
        (
            engine.writer(caller, sign)?,
            engine.inbox_state(),
            engine.inbox_available(),
        )
    };
    let writer = match writer {
        Ok(writer) => writer,
        Err(why) => {
            return reply(
                stream,
                Err(match why {
                    Refused::UnknownFirst => {
                        "The session line is incomplete. A new session must hold the role."
                    }
                    Refused::NoSign => "The harness did not vouch for this call by the main agent.",
                    Refused::Ineligible | Refused::NoTab => "This caller cannot write a handoff.",
                }
                .into()),
            );
        }
    };
    if !online {
        return reply(
            stream,
            Err("Writing requires a connection to a worker with inbox support".into()),
        );
    }
    // A moved session can still recover its first receipt. The worker
    // checks the operation before it checks present membership.
    let project = entry.request().project.clone();
    let session = writer.session.clone();
    let result = handoff::open(&state, &project)
        .map_err(|e| e.to_string())
        .and_then(|store| {
            inbox::submit(&store, writer, &entry, |query| {
                ask(shared, stream, session, project, query)
            })
        });
    reply(stream, result)
}
