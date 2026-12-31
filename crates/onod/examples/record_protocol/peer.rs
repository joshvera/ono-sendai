//! A persistent connection to the worker parser and the account transition.
use crate::{Result, fixture};
use ono_handoff::{
    git::GitStore,
    inbox::{Entry, Offer, Request, Write},
    names::{Digest, ProjectId, Timestamp},
};
use ono_harnesses::{
    handoff::Tool,
    inbox::{InboxAnswer, InboxQuery, RecordHead},
};
use onod::handoff::{Ono, Unanswered, Wanted, inbox, writer::Writer};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write as _},
    process::{Child, ChildStdout, Command, Stdio},
};

#[derive(Deserialize)]
pub struct Team {
    pub project: ProjectId,
    pub eng: String,
    pub lead: String,
    pub worker: String,
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub heads: Vec<RecordHead>,
    pub owns: bool,
    pub book: String,
}

pub struct Peer {
    process: Child,
    replies: BufReader<ChildStdout>,
    pub session: String,
    clock: u64,
    pub move_after_snapshot: Option<usize>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = self.process.wait();
    }
}

impl Peer {
    pub fn start(fault: Option<String>) -> Result<Self> {
        let mut process = Command::new("node")
            .arg("packages/ono-worker/drive/record-peer.mjs")
            .args(fault)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let replies = BufReader::new(process.stdout.take().ok_or("missing peer output")?);
        Ok(Self {
            process,
            replies,
            session: String::new(),
            clock: 0,
            move_after_snapshot: None,
        })
    }

    fn exchange<T: DeserializeOwned>(&mut self, input: Value) -> Result<T> {
        writeln!(self.process.stdin.as_mut().ok_or("peer closed")?, "{input}")?;
        let mut line = String::new();
        self.replies.read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }

    pub fn command(&mut self, op: &str) -> Result<()> {
        self.exchange(json!({ "op": op }))
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        self.exchange(json!({ "op": "snapshot" }))
    }

    pub fn reset(&mut self, store: &GitStore) -> Result<(Team, Digest)> {
        let team: Team = self.exchange(json!({ "op": "reset" }))?;
        let task = fixture::task(&team.project);
        let mut write = |session: &str, tool, operation: &str, write| -> Result<Digest> {
            self.session = session.into();
            let writer = Writer {
                session: session.into(),
                first: session.into(),
                conversation: format!("talk-{session}"),
                tool,
            };
            let entry = Entry::try_from(Request {
                project: team.project.clone(),
                task: task.scope.clone(),
                operation: operation.try_into()?,
                text: "rain".into(),
                write,
            })?;
            inbox::submit(store, writer, &entry, |q| self.records(q))?;
            Ok(entry.digest()?)
        };
        let offer = write(
            &team.lead,
            Tool::Offer,
            "send-rain",
            Write::Offer(Offer::New {
                role: "research".to_owned().try_into()?,
                home: "eng".to_owned().try_into()?,
            }),
        )?;
        write(
            &team.eng,
            Tool::Accept,
            "take-rain",
            Write::Accept {
                head: offer.clone(),
                challenges: vec![],
            },
        )?;
        self.command("save")?;
        Ok((team, offer))
    }
}

impl Ono for Peer {
    fn now(&mut self) -> Timestamp {
        self.clock += 1;
        Timestamp(self.clock)
    }
    fn look_up(&mut self, _: Vec<Wanted>) -> std::result::Result<Vec<Value>, Unanswered> {
        Err(Unanswered::Because("no lookup service".into()))
    }
    fn records(&mut self, query: InboxQuery) -> std::result::Result<InboxAnswer, String> {
        let moved = self.move_after_snapshot == Some(0);
        self.move_after_snapshot = self.move_after_snapshot.and_then(|n| n.checked_sub(1));
        self.exchange(json!({"op":"query", "session":self.session, "query":query, "moved":moved}))
            .map_err(|e| e.to_string())
    }
}
