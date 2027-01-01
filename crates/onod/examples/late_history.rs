//! Readback in specs/handoff-late-start.spock. The project has a real adapter.
//! It knows work receipts and can change its mind about completion.
#[path = "../tests/common/adapters.rs"]
mod adapters;
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/records.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "record_protocol/peer.rs"]
mod peer;

use fixture::{Repository, offer, task, text};
use ono_handoff::{
    names::{Digest, Position, ProjectId, Revision, Timestamp},
    record::{Contents, How, Late, Start},
    store::Store,
};
use ono_harnesses::inbox::{InboxAnswer, InboxQuery};
use onod::handoff::{
    HeldBy, Offer, Ono, Unanswered, Wanted, WorkState,
    records::{self, Proposal},
};
use peer::{Peer, Team};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Run {
    repo: Repository,
    setup: adapters::Setup,
    team: Team,
    accepted: Digest,
    first: Option<Position>,
    tried: u32,
    turn: Option<bool>,
}

// Try the same project's adapter on the first offer lookup, while the
// original status call is still waiting for the worker.
struct Reading<'a> {
    peer: &'a mut Peer,
    setup: &'a adapters::Setup,
    project: &'a ProjectId,
    turn: &'a mut Option<bool>,
}

impl Ono for Reading<'_> {
    fn now(&mut self) -> Timestamp {
        self.peer.now()
    }
    fn look_up(&mut self, wanted: Vec<Wanted>) -> std::result::Result<Vec<Value>, Unanswered> {
        self.peer.look_up(wanted)
    }
    fn records(&mut self, query: InboxQuery) -> std::result::Result<InboxAnswer, String> {
        if self.turn.is_none() && matches!(query, InboxQuery::Task { .. }) {
            let mut other = self
                .setup
                .asking(self.project)
                .within(Instant::now() + Duration::from_secs(2));
            *self.turn = Some(
                other
                    .ask(&ono_handoff::adapter::OfContent {
                        task: &task(self.project),
                        content: &text("check", offer(2)),
                    })
                    .is_ok(),
            );
        }
        self.peer.records(query)
    }
}

fn attempt(id: u32, against: u32, mark: Option<u32>) -> Result<Start> {
    Ok(Start {
        id: format!("turn-{id}").try_into()?,
        against: Revision::new(against).ok_or("zero revision")?,
        late: mark.map(|n| Late {
            claimed: Revision::new(n),
        }),
        how: How::Product {
            kind: "build".try_into()?,
            receipt: format!("job-{id}").try_into()?,
        },
    })
}

fn refusal(why: &str) -> &'static str {
    for (part, name) in [
        ("is missing", "LostStart"),
        ("was changed", "ChangedStart"),
        ("not in its place", "MovedStart"),
        ("against another revision", "LateStart"),
        ("is there twice", "StartTwice"),
        ("must claim an earlier", "ClaimNotEarlier"),
        ("at most one ono-offer", "TwoOffers"),
        ("Currently accepted offer", "NotOneOffer"),
    ] {
        if why.contains(part) {
            return name;
        }
    }
    eprintln!("unexpected refusal: {why}");
    "Broken"
}

impl Run {
    fn new(dir: &common::Directory, peer: &mut Peer) -> Result<Self> {
        let repo = Repository::new(&dir.0.join("records.git"));
        let (team, accepted) = peer.reset(&repo.store())?;
        let setup = adapters::Setup::new(&dir.0);
        setup.set(
            &team.project,
            &adapters::saying(r#""matches""#, "[]", r#""open""#),
        );
        Ok(Self {
            repo,
            team,
            setup,
            accepted,
            first: None,
            tried: 0,
            turn: None,
        })
    }

    fn propose(&mut self, peer: &mut Peer, edit: &str) -> Result<&'static str> {
        let store = self.repo.store();
        let project = &self.team.project;
        let key = task(project);
        let found = store.read(&key, &[], Timestamp(1));
        let (expected, mut starts) = match found {
            Ok(latest) => (Some(latest.tip), latest.record.contents().starts.clone()),
            Err(ono_handoff::store::Trouble::Nothing) => (None, vec![]),
            Err(e) => return Err(e.into()),
        };
        let named = |digest: &Digest| text(&format!("ono-offer:{digest}"), digest.clone());
        let mut evidence = vec![];
        match edit {
            "MixedPair" | "MissingOffer" => {
                starts.extend([attempt(1, 1, None)?, attempt(2, 1, Some(0))?]);
                if edit == "MixedPair" {
                    evidence.push(named(&self.accepted))
                }
            }
            "ExtraOffer" => {
                starts.push(attempt(2, 1, Some(0))?);
                evidence.extend([named(&self.accepted), named(&offer(22))]);
            }
            "Lost" => {
                starts.pop();
            }
            "RemovedMark" => {
                starts[1].late = None;
                evidence.push(named(&self.accepted));
            }
            "AddedMark" => starts[0].late = Some(Late { claimed: None }),
            "Displaced" => starts.swap(0, 1),
            "OrdinaryBefore" => {
                starts.push(attempt(3, 1, None)?);
                evidence.push(named(&self.accepted));
            }
            "MarkedBefore" => starts.push(attempt(3, 1, Some(0))?),
            "SameAttempt" => {
                let mut duplicate = attempt(3, 2, Some(1))?;
                duplicate.how = starts[1].how.clone();
                starts.push(duplicate);
            }
            "OwnRevision" => starts.push(attempt(3, 2, Some(2))?),
            "ClaimOne" => starts.push(attempt(3, 2, Some(1))?),
            "AnotherClaim" => starts[2].late = Some(Late { claimed: None }),
            "Carried" => evidence.push(named(&self.accepted)),
            "OutOfOrder" => starts.push(attempt(4, 4, Some(1))?),
            _ => return Err(edit.to_string().into()),
        }
        let proposal = Proposal {
            task: key.scope,
            expected,
            operation: format!("write-turn-{}", self.tried).try_into()?,
            next: Contents {
                owner: "eng".to_string().try_into()?,
                decision: text("decision", offer(self.tried)),
                acceptance: text("criteria", offer(77)),
                evidence,
                starts,
            },
        };
        match records::publish(&store, project, proposal, |q| peer.records(q)) {
            Ok(published) => {
                if self.first.is_none() {
                    self.first = Some(published.receipt.tip.position);
                }
                Ok("NoComplaint")
            }
            Err(why) => Ok(refusal(&why)),
        }
    }

    fn observe(&mut self, peer: &mut Peer, answer: &str) -> Result<Value> {
        let project = &self.team.project;
        let store = self.repo.store();
        let key = task(project);
        let status = records::status(
            &store,
            project,
            &key.scope,
            vec![],
            &mut Reading {
                peer,
                setup: &self.setup,
                project,
                turn: &mut self.turn,
            },
            &mut self.setup.asking(project),
        )?;
        let pending = records::pending(
            &store,
            project,
            vec![],
            peer,
            &mut self.setup.asking(project),
        )?;
        let listed = pending.tasks.iter().any(|row| row.task == key.scope);
        let mut ids = vec![];
        let mut against = vec![];
        let mut marks = vec![];
        let mut credited = vec![];
        let mut holds = vec![];
        let mut proved = vec![];
        let mut revision = 0;
        if let Some(record) = status.record {
            revision = record.revision.get();
            for start in record.starts {
                ids.push(
                    start
                        .id
                        .as_str()
                        .trim_start_matches("turn-")
                        .parse::<u32>()?,
                );
                against.push(start.against.get());
                marks.push(match start.late {
                    None => -1,
                    Some(mark) => mark.claimed.map_or(0, |n| i64::from(n.get())),
                });
                credited.push(match start.offer {
                    Offer::Named {
                        digest,
                        whole: Some(true),
                        ..
                    } => digest == self.accepted,
                    _ => false,
                });
                holds.push(record.holds.contains(&HeldBy::Start { id: start.id }));
                proved.push(start.work.state == WorkState::Begun);
            }
        }
        Ok(
            json!({"tried":self.tried,"revision":revision,"answer":answer,"ids":ids,"against":against,
            "marks":marks,"credited":credited,"holds":holds,"proved":proved,"listed":listed,
            "turn":self.turn == Some(true),"damaged":status.trouble.is_some() && pending.tasks.iter().any(|row|row.trouble.is_some())}),
        )
    }

    fn step(&mut self, peer: &mut Peer, action: &str, args: &Value) -> Result<&'static str> {
        self.tried += 1;
        match action {
            "propose" => return self.propose(peer, args[0].as_str().ok_or("edit")?),
            "settle" | "decide" | "reopen" => {
                let work = if action == "decide" {
                    r#""over""#
                } else {
                    r#""open""#
                };
                self.setup.set(
                    &self.team.project,
                    &adapters::saying(r#""matches""#, r#"["started"]"#, work),
                );
            }
            "damage" => self
                .repo
                .hide(self.first.as_ref().ok_or("no first position")?, true)?,
            _ => return Err(action.to_string().into()),
        }
        Ok("NoComplaint")
    }
}

fn main() -> Result<()> {
    let dir = common::Directory::create();
    let mut peer = Peer::start(None)?;
    let mut active = None;
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        match input["op"].as_str() {
            Some("quit") => break,
            Some("reset") => active = Some(Run::new(&dir, &mut peer)?),
            _ => {}
        }
        let run = active.as_mut().ok_or("no reset")?;
        let answer = match input["action"].as_str() {
            Some(name) => run.step(
                &mut peer,
                name.rsplit("::").next().ok_or("action")?,
                &input["args"],
            )?,
            None => "NoComplaint",
        };
        println!(
            "{}",
            json!({"outcome":"took","state":run.observe(&mut peer,answer)?})
        );
    }
    Ok(())
}
