//! Interleave actual publishes at the onod/worker RPC boundary. A cut
//! drops the reply, leaving only the Git refs and the account for recovery.
#[path = "../tests/common/adapters.rs"]
mod adapters;
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/records.rs"]
mod fixture;
#[path = "record_protocol/peer.rs"]
mod peer;

use fixture::{Repository, offer, prompt, task, text};
use ono_handoff::{
    git::{GitStore, inbox::request_ref, ref_of},
    names::{Digest, Timestamp},
    record::Contents,
    store::{Store, Trouble},
};
use ono_harnesses::inbox::{InboxAnswer, InboxQuery};
use onod::handoff::{
    Ono, Refused, Untold,
    records::{self, Proposal, Published},
};
use peer::{Peer, Team};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead},
    os::unix::fs::PermissionsExt,
    sync::mpsc,
    thread,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Reply = std::result::Result<InboxAnswer, String>;
type Write = std::result::Result<Published, String>;
type Exchange = (InboxQuery, mpsc::Sender<Reply>);

struct Call {
    thread: thread::JoinHandle<Write>,
    incoming: mpsc::Receiver<Exchange>,
    waiting: Exchange,
    answer: Option<InboxAnswer>,
}

impl Call {
    fn begin(peer: &mut Peer, team: &Team, store: GitStore, request: Proposal) -> Result<Self> {
        let project = team.project.clone();
        let (send, incoming) = mpsc::channel();
        let thread = thread::spawn(move || {
            records::publish(&store, &project, request, |query| {
                let (reply, receive) = mpsc::channel();
                send.send((query, reply)).map_err(|e| e.to_string())?;
                receive.recv().map_err(|e| e.to_string())?
            })
        });
        for (query, reply) in &incoming {
            if matches!(query, InboxQuery::Record { .. }) {
                return Ok(Self {
                    thread,
                    incoming,
                    waiting: (query, reply),
                    answer: None,
                });
            }
            reply.send(peer.records(query))?;
        }
        Err(format!("never sent Record: {:?}", thread.join()).into())
    }
    fn end(self, peer: &mut Peer, cut: bool) -> Result<Write> {
        let answer = if cut {
            Err("connection closed".into())
        } else {
            Ok(self.answer.ok_or("no reply")?)
        };
        self.waiting.1.send(answer)?;
        for (query, reply) in self.incoming {
            reply.send(peer.records(query))?;
        }
        self.thread.join().map_err(|_| "publisher panicked".into())
    }
}

struct Run {
    repo: Repository,
    team: Team,
    first: Proposal,
    staged: Option<String>,
    flight: Option<Call>,
    checked: bool,
    setup: adapters::Setup,
}

fn written(reply: Write, proposal: &Proposal) -> &'static str {
    match reply {
        Ok(done) if done.receipt.task.scope == proposal.task => {
            match (
                proposal.next.decision.locator.as_str(),
                done.receipt.tip.revision.get(),
            ) {
                ("Wet", 1) => "FirstReceipt",
                ("Dry", 1) => "OtherReceipt",
                ("Later", 2) => "NextReceipt",
                _ => "NoReply",
            }
        }
        Err(e) if e.contains("Commit uncertain") => "Uncertain",
        Err(e) if e.contains("not committed") => "HeldBack",
        Err(e) if e.contains("Refused for now") => "Rejected",
        Err(e) if e.contains("tip is revision") || e == "stale" => "Outdated",
        other => {
            eprintln!("unexpected publish: {other:?}");
            "NoReply"
        }
    }
}

fn observed(
    read: std::result::Result<(bool, Option<u32>, Option<String>), Untold>,
) -> &'static str {
    match read {
        Err(Untold::Refused(Refused::Moved)) => "NoAccess",
        Ok((_, _, Some(why))) if why.contains("not committed") => "HeldBack",
        Ok((true, Some(1), None)) => "FoundFirst",
        Ok((true, Some(2), None)) => "FoundNext",
        other => {
            eprintln!("unexpected read: {other:?}");
            "NoReply"
        }
    }
}

impl Run {
    fn new(dir: &common::Directory, peer: &mut Peer) -> Result<Self> {
        let repo = Repository::new(&dir.0.join("records.git"));
        let (team, accepted) = peer.reset(&repo.store())?;
        let first = Proposal {
            task: task(&team.project).scope,
            operation: "record-first".try_into()?,
            expected: None,
            next: Contents {
                owner: "eng".to_string().try_into()?,
                decision: text("Wet", offer(1)),
                acceptance: text("criteria", offer(2)),
                evidence: vec![text(&format!("ono-offer:{accepted}"), accepted)],
                starts: vec![prompt(1, 1, "bay:pilot")],
            },
        };
        Ok(Self {
            repo,
            team,
            first,
            staged: None,
            flight: None,
            checked: false,
            setup: adapters::Setup::new(&dir.0),
        })
    }
    fn state(&self, peer: &mut Peer, result: &str) -> Result<Value> {
        let store = self.repo.store();
        let snapshot = peer.snapshot()?;
        let task = task(&self.team.project);
        let tip = match store.read(&task, &[], Timestamp(1)) {
            Ok(found) => found.record.contents().decision.locator.to_string(),
            Err(Trouble::Nothing) => "EmptyLine".into(),
            Err(e) => return Err(e.into()),
        };
        let head = match snapshot.heads.as_slice() {
            [] => "EmptyLine".into(),
            [one] => store
                .staged(&Digest::try_from(one.request.as_str())?)?
                .next
                .decision
                .locator
                .to_string(),
            _ => return Err("multiple heads".into()),
        };
        let stored = self.staged.as_deref().is_some_and(|digest| {
            Digest::try_from(digest).is_ok_and(|key| {
                store.staged(&key).is_ok_and(|r| {
                    r.task == task && r.next == self.first.next && r.expected.is_none()
                })
            })
        });
        let call = match &self.flight {
            Some(c) if c.answer.is_some() => "Answered",
            Some(_) => "Sent",
            None if self.staged.is_some() => "EndedCall",
            None => "IdleCall",
        };
        Ok(
            json!({"head":head,"tip":tip,"stored":stored,"owns":snapshot.owns,"book":snapshot.book,
            "call":call,"result":result,"checked":self.checked}),
        )
    }
    fn step(&mut self, peer: &mut Peer, action: &str, args: &Value) -> Result<&'static str> {
        let store = self.repo.store();
        let project = &self.team.project;
        let key = task(project);
        let result = match action {
            "stage_first" => {
                let call = Call::begin(peer, &self.team, store, self.first.clone())?;
                let InboxQuery::Record { head, .. } = &call.waiting.0 else {
                    return Err("missing head".into());
                };
                self.staged = Some(head.request.clone());
                self.flight = Some(call);
                "NoReply"
            }
            "retry_locked" | "retry_damaged" => {
                let digest = Digest::try_from(self.staged.as_deref().ok_or("missing request")?)?;
                let request = store.staged(&digest)?;
                let name = self.repo.path().join(request_ref(&digest));
                let locked = action == "retry_locked";
                if locked {
                    fs::write(name.with_extension("lock"), b"held")?;
                } else {
                    let id = fs::read_to_string(&name)?;
                    let (directory, file) =
                        id.trim_end().split_at_checked(2).ok_or("missing id")?;
                    let object = self.repo.path().join("objects").join(directory).join(file);
                    fs::set_permissions(&object, fs::Permissions::from_mode(0o600))?;
                    fs::write(object, b"broken")?;
                    if !matches!(store.staged(&digest), Err(Trouble::Broken { .. })) {
                        return Err("corruption did not damage the staged request".into());
                    }
                }
                let staged = store.stage(&request);
                if locked {
                    fs::remove_file(name.with_extension("lock"))?;
                }
                match staged {
                    Ok(found) if found == digest && locked => "Intact",
                    Ok(found) if found == digest => "Restored",
                    _ => "Rejected",
                }
            }
            "deliver_first" => {
                let call = self.flight.as_mut().ok_or("no writer")?;
                let answer = peer.records(call.waiting.0.clone())?;
                let seen = match &answer {
                    InboxAnswer::Recorded { request } if Some(request) == self.staged.as_ref() => {
                        "Saved"
                    }
                    InboxAnswer::Refused { .. } => "Rejected",
                    InboxAnswer::Changed => "Outdated",
                    _ => "NoReply",
                };
                call.answer = Some(answer);
                seen
            }
            "hand_over" => {
                peer.command("pass_role")?;
                peer.session.clone_from(&self.team.worker);
                "NoReply"
            }
            "same_operation" => {
                let reply =
                    records::publish(&store, project, self.first.clone(), |q| peer.records(q));
                written(reply, &self.first)
            }
            "lose_receipt" => {
                // The host received the worker's answer and finished. Drop
                // its reply to the tab. The snapshot reads the resulting refs.
                let call = self.flight.take().ok_or("no writer")?;
                if let Err(error) = call.end(peer, false)? {
                    return Ok(written(Err(error), &self.first));
                }
                "NoReply"
            }
            "cut" | "acknowledge" => {
                let call = self.flight.take().ok_or("no writer")?;
                written(call.end(peer, action == "cut")?, &self.first)
            }
            "repeat_first" | "retrieve_receipt" | "compete" | "continue_task" => {
                let mut proposal = self.first.clone();
                if action == "compete" {
                    proposal.operation = "record-other".try_into()?;
                    proposal.next.starts.clear();
                    proposal.next.evidence.clear();
                    proposal.next.decision = text("Dry", offer(3));
                    if !peer.snapshot()?.owns {
                        peer.session.clone_from(&self.team.worker);
                    }
                } else if action == "continue_task" {
                    proposal.expected = Some(store.read(&key, &[], Timestamp(1))?.tip);
                    proposal.operation = "record-next".try_into()?;
                    proposal.next.decision = text("Later", offer(4));
                }
                let reply =
                    records::publish(&store, project, proposal.clone(), |q| peer.records(q));
                peer.session.clone_from(&self.team.eng);
                if matches!(action, "repeat_first" | "retrieve_receipt") {
                    self.checked = reply.is_ok()
                }
                written(reply, &proposal)
            }
            "recover_first" | "rebuild" | "read_after_loss" => {
                if args[0] == true {
                    peer.move_after_snapshot = Some(1)
                }
                let mut asking = self.setup.asking(project);
                let read = if args[1] == true || action == "rebuild" {
                    records::pending(&store, project, vec![], peer, &mut asking).map(|p| {
                        let mut rows = p.tasks.into_iter();
                        match (rows.next(), rows.next()) {
                            (Some(row), None) if row.task == key.scope => {
                                (p.verified, row.revision.map(|r| r.get()), row.trouble)
                            }
                            _ => (false, None, None),
                        }
                    })
                } else {
                    records::status(&store, project, &key.scope, vec![], peer, &mut asking)
                        .map(|s| (s.verified, s.record.map(|r| r.revision.get()), s.trouble))
                };
                peer.move_after_snapshot = None;
                observed(read)
            }
            "lose_tip" => {
                let name = ref_of(&key);
                self.repo.git(&["update-ref", &name, &format!("{name}^")]);
                "NoReply"
            }
            "amend" | "close_book" | "pass_role" | "forget_head" => {
                peer.command(action)?;
                "NoReply"
            }
            _ => return Err(action.to_string().into()),
        };
        Ok(result)
    }
}

fn main() -> Result<()> {
    let dir = common::Directory::create();
    let mut peer = Peer::start(std::env::args().nth(1).filter(|s| s != "record_protocol"))?;
    let mut active: Option<Run> = None;
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        if input["op"] != "step" {
            if let Some(call) = active.as_mut().and_then(|r| r.flight.take()) {
                let _ = call.end(&mut peer, true)?;
            }
            if input["op"] == "quit" {
                break;
            }
            active = Some(Run::new(&dir, &mut peer)?);
        }
        let run = active.as_mut().ok_or("no reset")?;
        let result = match input["action"].as_str() {
            Some(name) => run.step(
                &mut peer,
                name.rsplit("::").next().ok_or("action")?,
                &input["args"],
            )?,
            None => "NoReply",
        };
        println!(
            "{}",
            json!({"outcome":"took","state":run.state(&mut peer,result)?})
        );
    }
    Ok(())
}
