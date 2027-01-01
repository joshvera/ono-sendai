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
use std::{io, os::unix::net::UnixStream, time::Instant};

// Include discovering the tab and negotiating the worker's features in the
// same budget as every subsequent RPC. Check even if hello already arrived.
fn ready(shared: &Shared, stream: &UnixStream, caller: &Caller) -> io::Result<Option<Instant>> {
    let until = shared.worker_clock.now() + shared.engine()?.adapter_limits().with_ono;
    wait_for_tab(shared, caller)?;
    let waiting = || shared.worker_clock.now() < until && !gone(stream);
    Ok((wait_for_hello(shared, waiting)? && waiting()).then_some(until))
}

fn ask(
    shared: &Shared,
    stream: &UnixStream,
    session: String,
    project: ProjectId,
    query: InboxQuery,
    until: Instant,
) -> Result<InboxAnswer, String> {
    if gone(stream) {
        return Err("Nobody waits for the answer".into());
    }
    let question = Question::Inbox {
        session,
        project,
        query: Box::new(query),
    };
    match ask_worker(shared, stream, question, Some(until), None).map_err(|e| e.to_string())?? {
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
    let Some(until) = ready(shared, stream, caller)? else {
        return reply(stream, Err("The worker has not finished connecting".into()));
    };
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
                    until,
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
    let Some(until) = ready(shared, stream, caller)? else {
        return reply(stream, Err("The worker has not finished connecting".into()));
    };
    // writer takes a one-shot grant. Check everything we can without it
    // first, under the same lock. Release the lock before replying.
    let authorized = {
        let mut engine = shared.engine()?;
        match engine.reader(caller) {
            Err(why) => Err(why.to_string()),
            Ok(_) if !engine.records_available() => {
                Err("Writing requires a connection to a worker with record support".into())
            }
            Ok(_) if sign.tool != ono_harnesses::handoff::Tool::Record => {
                Err("The caller's sign does not match the record call".into())
            }
            Ok(reader) => match engine.writer(caller, sign)? {
                Err(_) => Err("The harness did not vouch for a main-agent record call".into()),
                Ok(writer) if writer.session != reader.session => {
                    Err("The caller's sign does not match the record call".into())
                }
                Ok(_) => Ok(reader),
            },
        }
    };
    let result = authorized.and_then(|reader| {
        let store = handoff::open(&reader.state, &reader.project).map_err(|e| e.to_string())?;
        let done = handoff::records::publish(&store, &reader.project, proposal, |query| {
            ask(
                shared,
                stream,
                reader.session.clone(),
                reader.project.clone(),
                query,
                until,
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
    let Some(until) = ready(shared, stream, caller)? else {
        return reply(stream, Err("The worker has not finished connecting".into()));
    };
    let ready_writer = {
        let mut engine = shared.engine()?;
        if engine.inbox_available() {
            Some((engine.writer(caller, sign)?, engine.inbox_state()))
        } else {
            None
        }
    };
    let Some((writer, state)) = ready_writer else {
        return reply(
            stream,
            Err("Writing requires a connection to a worker with inbox support".into()),
        );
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
    // A moved session can still recover its first receipt. The worker
    // checks the operation before it checks present membership.
    let project = entry.request().project.clone();
    let session = writer.session.clone();
    let result = handoff::open(&state, &project)
        .map_err(|e| e.to_string())
        .and_then(|store| {
            inbox::submit(&store, writer, &entry, |query| {
                ask(shared, stream, session, project, query, until)
            })
        });
    reply(stream, result)
}
