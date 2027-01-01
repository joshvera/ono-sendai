//! specs/handoff-record-link.spock. Real bare Git and onod, including
//! compare, repair and assessment. Supply only the remote end of the socket.
#[path = "../tests/common/records.rs"]
mod fixture;

use fixture::{Repository, offer, prompt, task, text};
use ono_handoff::{
    git::{GitStore, inbox::request_ref, ref_of},
    names::{Digest, ProjectId, Revision, Role, Timestamp},
    record::{Contents, Late},
    store::{Store, Trouble},
};
use ono_harnesses::{Claude, Codex, HarnessAdapter, LaunchRequest, inbox::*};
use onod::handoff::{
    self, ListedState, Ono, Unanswered, Wanted,
    adapter::{Asking, ProjectAdapters, Turns},
    records::{self, Proposal},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct Account {
    heads: Vec<RecordHead>,
    session: String,
    now: u64,
    hide_once: bool,
    offer: Option<String>,
}

impl Ono for Account {
    fn now(&mut self) -> Timestamp {
        self.now += 1;
        Timestamp(self.now)
    }
    fn look_up(&mut self, _: Vec<Wanted>) -> std::result::Result<Vec<Value>, Unanswered> {
        Err(Unanswered::Because("no project".into()))
    }
    fn records(&mut self, query: InboxQuery) -> std::result::Result<InboxAnswer, String> {
        match query {
            InboxQuery::Heads { task } => {
                let hide = std::mem::take(&mut self.hide_once);
                let heads = self
                    .heads
                    .iter()
                    .filter(|h| !hide && task.as_ref().is_none_or(|t| *t == h.task))
                    .cloned()
                    .collect();
                Ok(InboxAnswer::Heads {
                    session: self.session.clone(),
                    heads,
                })
            }
            InboxQuery::Record { head, .. } => {
                self.heads.retain(|old| old.task != head.task);
                self.heads.push(head.clone());
                Ok(InboxAnswer::Recorded {
                    request: head.request,
                })
            }
            InboxQuery::Task { task } => {
                let digest = self.offer.clone().ok_or("no offer")?;
                let entry = InboxItem {
                    position: 1,
                    operation: "offer-001".into(),
                    digest: digest.clone(),
                    session: "blue".into(),
                    name: "Sky".into(),
                    resumed_from: None,
                    role: "eng".into(),
                    write: InboxWrite::Offer {
                        r#as: "eng".into(),
                        home: "orchestrator".into(),
                    },
                };
                Ok(InboxAnswer::Snapshot {
                    tasks: vec![InboxTask {
                        task,
                        home: "orchestrator".into(),
                        offering: "eng".into(),
                        status: InboxStatus::Accepted,
                        waiting_for: Some("orchestrator".into()),
                        head: digest.clone(),
                        offer: digest.clone(),
                        accepted: Some(digest),
                        questions: vec![],
                        deliveries: vec![],
                        entries: vec![entry],
                    }],
                })
            }
            _ => Err("unexpected question".into()),
        }
    }
}

fn launch(claude: bool) -> Result<bool> {
    let request = LaunchRequest {
        cwd: Path::new("/work"),
        config_dir: Path::new("/config"),
        prompt: None,
        conversation_id: None,
        model: None,
        effort: None,
        autocompact_tokens: None,
        reporter: Some("/local/ono"),
    };
    let opened = if claude {
        Claude::default().launch(request)?
    } else {
        Codex::default().launch(request)?
    };
    let args: Vec<_> = opened.args.iter().filter_map(|arg| arg.to_str()).collect();
    if !claude {
        return Ok(args.contains(&"--no-daemon")
            && args.iter().any(|s| {
                s.contains("mcp_servers.ono_handoff")
                    && s.contains("ONO_SOCKET")
                    && s.contains(r#"["mcp","handoff"]"#)
            }));
    }
    let read = |flag| -> Result<Value> {
        let arg = args
            .windows(2)
            .find(|pair| pair[0] == flag)
            .ok_or("missing flag")?;
        Ok(serde_json::from_str(arg[1])?)
    };
    let settings = read("--settings")?;
    let group = &settings["hooks"]["PreToolUse"][1];
    let hook = &group["hooks"][0];
    Ok(
        read("--mcp-config")?["mcpServers"]["ono_handoff"]["args"] == json!(["mcp", "handoff"])
            && group["matcher"]
                .as_str()
                .is_some_and(|s| s.contains("record") && s.contains("deliver"))
            && hook["command"] == "/local/ono"
            && hook["args"] == json!(["hook", "--harness", "claude", "--event", "PreToolUse"]),
    )
}

fn cut(store: &GitStore, project: &ProjectId, proposal: &Proposal, account: &mut Account) -> bool {
    let mut committed = false;
    let result = records::publish(store, project, proposal.clone(), |query| {
        let write = matches!(query, InboxQuery::Record { .. });
        let answer = account.records(query)?;
        if write {
            committed = true;
            return Err("lost acknowledgement".into());
        }
        Ok(answer)
    });
    committed && result.is_err()
}

fn check(case: &str) -> Result<&'static str> {
    if case == "HLegacy" {
        return Ok(if records::supports(&["inbox".into()]) {
            "Advertised"
        } else {
            "Quiet"
        });
    }
    if matches!(case, "HClaude" | "HCodex") {
        return Ok(if launch(case == "HClaude")? {
            "Single"
        } else {
            "Missing"
        });
    }
    let path = std::env::current_dir()?
        .join("target")
        .join(format!("record-link-{}.git", std::process::id()));
    let repo = Repository::new(&path);
    let store = repo.store();
    let project = ProjectId::try_from("forecast")?;
    let key = task(&project);
    let adapters = ProjectAdapters::at(path.join("no-adapters"), 0);
    let turns = Turns::default();
    let adapter = || Asking::new(&adapters, &project, &turns, &|| true);
    let mut account = Account {
        session: "red".into(),
        ..Default::default()
    };
    let mut proposal = Proposal {
        task: key.scope.clone(),
        operation: "operation-1".try_into()?,
        expected: None,
        next: Contents {
            owner: Role::Orchestrator,
            decision: text("decision", offer(1)),
            acceptance: text("acceptance", offer(2)),
            evidence: vec![],
            starts: vec![],
        },
    };
    let ask = |account: &mut Account| {
        records::status(
            &store,
            &project,
            &key.scope,
            vec![],
            account,
            &mut adapter(),
        )
    };
    let write = |account: &mut Account, input| {
        records::publish(&store, &project, input, |query| account.records(query))
    };

    if case == "HWake" {
        let wake = handoff::KnownOf {
            task: key.scope.clone(),
            revision: Revision::FIRST,
            record: offer(42),
        };
        let answer = records::pending(&store, &project, vec![wake], &mut account, &mut adapter())?;
        return Ok(
            if answer
                .tasks
                .first()
                .is_some_and(|t| t.task == key.scope && t.state == ListedState::Held)
            {
                "Lost"
            } else {
                "Missing"
            },
        );
    }
    if matches!(case, "HClaim" | "HLate" | "HOrdinary" | "HCarry") {
        let mut late = prompt(1, 2, "bay:pilot");
        late.late = Some(Late {
            claimed: (case == "HClaim").then_some(Revision::FIRST),
        });
        proposal.next.starts.push(late);
        if case == "HClaim" {
            return Ok(
                if write(&mut account, proposal).is_err() && account.heads.is_empty() {
                    "Denied"
                } else {
                    "Written"
                },
            );
        }
        if matches!(case, "HOrdinary" | "HCarry") {
            proposal.next.starts.push(prompt(1, 1, "bay:pilot"));
            proposal
                .next
                .evidence
                .push(text(&format!("ono-offer:{}", offer(1)), offer(1)));
        }
        if case == "HCarry" {
            let first = write(&mut account, proposal.clone())?;
            proposal.operation = "operation-2".try_into()?;
            proposal.expected = Some(first.receipt.tip);
            proposal.next.evidence.clear();
        }
        let mut checked = false;
        let result = records::publish(&store, &project, proposal, |query| {
            if let InboxQuery::Record {
                ordinary,
                offer: named,
                ..
            } = &query
            {
                checked = if case == "HOrdinary" {
                    *ordinary && *named == Some(offer(1).to_string())
                } else {
                    !ordinary && named.is_none()
                };
            }
            account.records(query)
        });
        return Ok(
            if checked && result.is_ok_and(|done| done.note.contains("Late") == (case != "HCarry"))
            {
                "Single"
            } else {
                "Missing"
            },
        );
    }
    if case == "HMalformed" {
        proposal
            .next
            .evidence
            .push(text(&format!("ono-offer:{}", offer(1)), offer(2)));
        return Ok(
            if write(&mut account, proposal).is_err() && account.heads.is_empty() {
                "Denied"
            } else {
                "Written"
            },
        );
    }
    if matches!(case, "HMixed" | "HOffer") {
        use ono_handoff::inbox::{Entry, Offer, Request, Write};
        let entry = Entry::try_from(Request {
            project: project.clone(),
            task: key.scope.clone(),
            operation: "offer-001".try_into()?,
            text: "Build".into(),
            write: Write::Offer(Offer::New {
                home: Role::Orchestrator,
                role: Role::try_from("eng".to_owned())?,
            }),
        })?;
        let digest = store.store_entry(&entry)?;
        account.offer = Some(digest.to_string());
        proposal
            .next
            .evidence
            .push(text(&format!("ono-offer:{digest}"), digest.clone()));
        let mut late = prompt(1, 2, "bay:pilot");
        late.late = Some(Late { claimed: None });
        proposal.next.starts = vec![prompt(1, 1, "bay:pilot"), late];
        let done = write(&mut account, proposal.clone())?;
        let Ok(repeat) = write(&mut account, proposal) else {
            return Ok("Missing");
        };
        let Some(found) = ask(&mut account)?.record else {
            return Ok("Missing");
        };
        let named = matches!(
            found.starts[0].offer,
            handoff::Offer::Named {
                whole: Some(true),
                ..
            }
        );
        if case == "HMixed" {
            return Ok(
                if named
                    && matches!(found.starts[1].offer, handoff::Offer::Unknown { .. })
                    && done.note.contains("Late")
                    && repeat.note == done.note
                {
                    "Single"
                } else {
                    "Missing"
                },
            );
        }
        repo.git(&[
            "update-ref",
            "-d",
            &ono_handoff::git::inbox::ref_of(&project, &digest),
        ]);
        let Some(now) = ask(&mut account)?.record else {
            return Ok("Missing");
        };
        return Ok(
            if named
                && matches!(
                    now.starts[0].offer,
                    handoff::Offer::Named {
                        whole: Some(false),
                        ..
                    }
                )
                && now.texts[2].state == handoff::TextState::Missing
            {
                "Single"
            } else {
                "Missing"
            },
        );
    }
    if matches!(case, "HStage" | "HConflict") {
        let mut changed = case == "HConflict";
        let mut staged = false;
        let result = records::publish(&store, &project, proposal, |query| {
            if let InboxQuery::Record { head, .. } = &query {
                staged = Digest::try_from(head.request.as_str())
                    .is_ok_and(|id| store.staged(&id).is_ok())
                    && matches!(store.read(&key, &[], Timestamp(1)), Err(Trouble::Nothing));
                if std::mem::take(&mut changed) {
                    return Ok(InboxAnswer::Changed);
                }
            }
            account.records(query)
        });
        return Ok(if staged && result.is_ok() {
            "Written"
        } else {
            "Missing"
        });
    }

    let lock = || -> io::Result<()> {
        let file = path.join(format!("{}.lock", ref_of(&key)));
        fs::create_dir_all(file.parent().ok_or(io::ErrorKind::NotFound)?)?;
        fs::write(file, [])
    };
    if case == "HLock" {
        lock()?;
        return Ok(match write(&mut account, proposal) {
            Err(why) if why.contains("committed") => "Committed",
            _ => "Written",
        });
    }
    if matches!(case, "HCut" | "HLost" | "HBusy" | "HNeighbor") {
        if !cut(&store, &project, &proposal, &mut account) {
            return Ok("Missing");
        }
        account.session = "blue".into();
        if matches!(case, "HLost" | "HNeighbor") {
            let digest = Digest::try_from(account.heads[0].request.as_str())?;
            repo.git(&["update-ref", "-d", &request_ref(&digest)]);
        }
        if case == "HNeighbor" {
            proposal.task = "snow".try_into()?;
            write(&mut account, proposal)?;
            let answer = records::pending(&store, &project, vec![], &mut account, &mut adapter())?;
            return Ok(
                if answer.tasks.len() == 2
                    && answer.tasks[0].state == ListedState::Unknown
                    && answer.tasks[1].state == ListedState::Held
                {
                    "Single"
                } else {
                    "Missing"
                },
            );
        }
        if case == "HBusy" {
            lock()?;
            let answer = records::pending(&store, &project, vec![], &mut account, &mut adapter())?;
            return Ok(
                if !answer.verified
                    && answer.tasks.first().is_some_and(|t| {
                        t.verified == Some(false) && t.state == ListedState::Unknown
                    })
                {
                    "Unverified"
                } else {
                    "Held"
                },
            );
        }
        let answer = ask(&mut account)?;
        return Ok(
            if answer
                .trouble
                .as_ref()
                .is_some_and(|e| e.contains("revision 1 is known, and there is none"))
            {
                "Lost"
            } else if answer.record.is_some() && answer.verified {
                "Repaired"
            } else {
                "Missing"
            },
        );
    }

    let first = write(&mut account, proposal.clone())?;
    match case {
        "HSuccessor" => {
            account.session = "blue".into();
            return Ok(if write(&mut account, proposal).is_err() {
                "Denied"
            } else {
                "Written"
            });
        }
        "HRetry" | "HBehind" => {
            let next = Proposal {
                operation: "operation-2".try_into()?,
                expected: Some(first.receipt.tip.clone()),
                ..proposal.clone()
            };
            write(&mut account, next)?;
            if case == "HRetry" {
                return Ok(
                    if write(&mut account, proposal).is_ok_and(|done| done.receipt == first.receipt)
                        && account.heads[0].revision == 2
                    {
                        "Written"
                    } else {
                        "Missing"
                    },
                );
            }
            repo.git(&["update-ref", "-d", &ref_of(&key)]);
            let answer = ask(&mut account)?;
            return Ok(
                if answer
                    .trouble
                    .is_some_and(|e| e.contains("revision 2 is known, and there is none"))
                {
                    "Lost"
                } else {
                    "Missing"
                },
            );
        }
        "HMismatch" => account.heads[0].operation = offer(42).to_string(),
        "HAhead" => account.heads.clear(),
        "HConcurrent" => account.hide_once = true,
        _ => return Err(case.to_string().into()),
    }
    let answer = ask(&mut account)?;
    Ok(
        if answer
            .trouble
            .is_some_and(|why| case != "HAhead" || why.contains("not committed"))
        {
            "Held"
        } else if answer.verified && answer.record.is_some() {
            "Verified"
        } else {
            "Missing"
        },
    )
}

fn main() -> Result<()> {
    // Cases are independent and deterministic. Git gets a fresh store for
    // each distinct history. Never mutate the checkout to simulate a fault.
    let mut seen = BTreeMap::new();
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        match input["op"].as_str() {
            Some("quit") => break,
            Some("reset") => println!("{}", json!({"state":{"seen":"Quiet"}})),
            _ => {
                let case = input["args"][0].as_str().ok_or("missing case")?;
                if !seen.contains_key(case) {
                    seen.insert(case.to_owned(), check(case)?);
                }
                println!("{}", json!({"outcome":"took", "state":{"seen":seen[case]}}));
            }
        }
    }
    Ok(())
}
