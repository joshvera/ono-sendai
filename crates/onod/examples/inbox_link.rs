//! specs/handoff-inbox-link.spock. Only the other end of the socket
//! is supplied here. The worker drive exercises that end independently.
use ono_handoff::{
    git::{GitStore, inbox::ref_of},
    inbox::{Entry, Offer, Request, Write},
    names::Role,
};
use ono_harnesses::{handoff::Tool, inbox::*};
use onod::{
    handoff::{
        inbox::{self, Read},
        writer::Writer,
    },
    ipc::Response,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead},
    path::PathBuf,
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Repo(PathBuf);
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check(case: &str) -> Result<&'static str> {
    if case == "HOldWorker" {
        return Ok(if inbox::supports(&["lookups".into()]) {
            "Stored"
        } else {
            "Denied"
        });
    }
    if case == "HOldDaemon" {
        // The pre-inbox IPC shape, missing the additive capability field.
        let reply: Response = serde_json::from_value(json!({"type":"status","status":{
            "version":"0.1.0","pid":7,"rex":"example.sock","rex_error":null,"sessions":1
        }}))?;
        return Ok(if inbox::daemon_supports(&reply) {
            "Stored"
        } else {
            "Denied"
        });
    }
    let path = PathBuf::from("target").join(format!("role-link-{}.git", std::process::id()));
    fs::create_dir(&path)?;
    let repo = Repo(path);
    if !Command::new("git")
        .args(["init", "-q", "--bare"])
        .arg(&repo.0)
        .status()?
        .success()
    {
        return Err("cannot initialize repository".into());
    }
    let store = GitStore::open(&repo.0)?;
    let project = "forecast".try_into()?;
    let entry = Entry::try_from(Request {
        project,
        task: "rain".try_into()?,
        operation: "operation-a".try_into()?,
        text: "Secret draft".into(),
        write: Write::Offer(Offer::New {
            home: "eng".to_owned().try_into()?,
            role: Role::Orchestrator,
        }),
    })?;
    let project = &entry.request().project;
    let digest = entry.digest()?;
    let path = repo.0.join(ref_of(project, &digest));
    let read = Read::Task {
        task: entry.request().task.clone(),
    };
    let writer = || Writer {
        tool: if case == "HWrongTool" {
            Tool::Deliver
        } else {
            Tool::Offer
        },
        session: "tab".into(),
        first: "first".into(),
        conversation: "cloud".into(),
    };
    if case == "HUnavailable" {
        fs::create_dir_all(path.parent().ok_or("missing namespace")?)?;
        fs::write(path.with_extension("lock"), "busy")?;
    }
    let mut stored = None;
    let mut leaked = false;
    let lost = inbox::submit(&store, writer(), &entry, |query| {
        stored = Some(store.entry(project, &digest).is_ok_and(|e| e == entry));
        leaked = serde_json::to_string(&query)
            .map_err(|e| e.to_string())?
            .contains(&entry.request().text);
        Err("reply lost".into())
    });
    match case {
        "HLost" => {
            return Ok(
                if stored == Some(true) && lost.is_err_and(|e| e.contains(inbox::UNCERTAIN)) {
                    "Stored"
                } else {
                    "Missing"
                },
            );
        }
        "HUnavailable" => {
            return Ok(if stored.is_none() && lost.is_err() {
                "NoCommit"
            } else {
                "Stored"
            });
        }
        "HWrongTool" => {
            return Ok(if stored.is_none() && lost.is_err() {
                "Denied"
            } else {
                "Stored"
            });
        }
        "HNoText" => {
            return Ok(if stored.is_some() && !leaked {
                "Metadata"
            } else {
                "Leaked"
            });
        }
        "HDamaged" | "HReplay" => fs::write(&path, "broken\n")?,
        _ => {}
    }
    if case == "HReceipt" {
        let received = inbox::submit(&store, writer(), &entry, |_| {
            Ok(InboxAnswer::Written {
                digest: "b".repeat(64),
                position: 1,
            })
        });
        return Ok(if received.is_err_and(|e| e.contains(inbox::UNCERTAIN)) {
            "Denied"
        } else {
            "Stored"
        });
    }
    if case == "HReplay" {
        let received = inbox::submit(&store, writer(), &entry, |_| {
            Ok(InboxAnswer::Written {
                digest: digest.to_string(),
                position: 1,
            })
        });
        return Ok(
            if received.is_ok_and(|v| v["position"] == 1)
                && store.entry(project, &digest).is_ok_and(|e| e == entry)
            {
                "Repaired"
            } else {
                "DamagedEntry"
            },
        );
    }
    let project = if case == "HWrongProject" {
        &"neighbor".try_into()?
    } else {
        project
    };
    let mut answer = match case {
        "HLocal" | "HWrongProject" => None,
        "HOrphan" => Some(InboxAnswer::Snapshot { tasks: vec![] }),
        "HMoved" => Some(InboxAnswer::Refused {
            reason: "moved".into(),
        }),
        _ => Some(InboxAnswer::Snapshot {
            tasks: vec![InboxTask {
                task: "rain".into(),
                home: "eng".into(),
                offering: "orchestrator".into(),
                status: InboxStatus::Offered,
                waiting_for: Some("eng".into()),
                head: digest.to_string(),
                accepted: None,
                offer: digest.to_string(),
                questions: vec![],
                deliveries: vec![],
                entries: vec![InboxItem {
                    position: 1,
                    operation: "operation-a".into(),
                    digest: digest.to_string(),
                    role: "orchestrator".into(),
                    session: "tab".into(),
                    name: "Oak".into(),
                    resumed_from: None,
                    write: InboxWrite::Offer {
                        r#as: "orchestrator".into(),
                        home: "eng".into(),
                    },
                }],
            }],
        }),
    };
    if let Some(InboxAnswer::Snapshot { tasks }) = &mut answer {
        if case == "HNeighbor" {
            let mut missing = tasks[0].clone();
            missing.task = "cloud".into();
            missing.head = "b".repeat(64);
            missing.offer = missing.head.clone();
            missing.entries[0].digest = missing.head.clone();
            tasks.insert(0, missing);
        }
        // A digest read returns one item and the current state of its task.
        if matches!(case, "HClosed" | "HNewer") {
            let task = &mut tasks[0];
            task.accepted = Some(task.offer.clone());
            task.offer = "b".repeat(64);
            task.head = "c".repeat(64);
            (task.status, task.waiting_for) = if case == "HClosed" {
                (InboxStatus::Closed, None)
            } else {
                (InboxStatus::Returned, Some(task.offering.clone()))
            };
        }
    }
    let read = match case {
        "HNeighbor" => Read::List {
            role: "eng".to_owned().try_into()?,
        },
        "HClosed" | "HNewer" => Read::Entry { digest },
        _ => read,
    };
    let local = if case == "HStore" {
        Err("No store".into())
    } else {
        Ok(&store)
    };
    let Ok(view) = inbox::read(local, project, &read, answer) else {
        return Ok("Denied");
    };
    let task = &view["tasks"][0];
    let item = &task["entries"][0];
    if matches!(case, "HClosed" | "HNewer") {
        return Ok(if task["newer_offer_waiting"] == true {
            "Waiting"
        } else {
            "Quiet"
        });
    }
    if case == "HStore"
        && !(view["verified"] == true && view["warning"].is_string() && task["damaged"] == true)
    {
        return Ok("Denied");
    }
    if case == "HNeighbor" {
        let other = &view["tasks"][1];
        return Ok(
            if task["damaged"] == true
                && item["damaged"] == true
                && other["damaged"] == false
                && other["entries"][0]["text"] == entry.request().text
            {
                "Isolated"
            } else {
                "Missing"
            },
        );
    }
    Ok(
        if view["verified"] == false && view["entries"] == json!([]) {
            "Empty"
        } else if view["verified"] == false
            && view["warning"].is_string()
            && view["entries"][0]["local"]["text"] == entry.request().text
        {
            "Unverified"
        } else if item["damaged"] == true && item["text"].is_null() {
            "DamagedEntry"
        } else if view["tasks"] == json!([]) {
            "Empty"
        } else if item["text"] == entry.request().text && view["verified"] == true {
            "Verified"
        } else {
            "Missing"
        },
    )
}

fn main() -> Result<()> {
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        match input["op"].as_str() {
            Some("quit") => break,
            Some("reset") => println!("{}", json!({"state":{"seen":"Quiet"}})),
            _ => {
                let case = input["args"][0].as_str().ok_or("missing case")?;
                println!(
                    "{}",
                    json!({"outcome":"took", "state":{"seen":check(case)?}})
                );
            }
        }
    }
    Ok(())
}
