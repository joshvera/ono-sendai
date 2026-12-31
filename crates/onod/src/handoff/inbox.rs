//! RFD 0017. The worker owns membership and commit order. Git owns the
//! bytes. A local ref alone can never establish a fact about the inbox.
use crate::{handoff::writer::Writer, ipc::Response};
use ono_handoff::{
    git::GitStore,
    inbox::{Answer, Delivery, Entry, Offer, Verdict, Write},
    names::{Digest, ProjectId, Role, Scope},
};
use ono_harnesses::{
    handoff::Tool,
    inbox::{
        InboxAnswer, InboxDecision, InboxItem, InboxQuery, InboxStatus, InboxTask, InboxVerdict,
        InboxWrite,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn supports(features: &[String]) -> bool {
    features.iter().any(|name| name == "inbox")
}

pub fn daemon_supports(answer: &Response) -> bool {
    matches!(answer, Response::Status { status } if status.inbox)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Read {
    List { role: Role },
    Task { task: Scope },
    Entry { digest: Digest },
}

impl Read {
    pub fn query(&self) -> InboxQuery {
        match self {
            Self::List { role } => InboxQuery::List {
                role: role.clone().into(),
            },
            Self::Task { task } => InboxQuery::Task {
                task: task.to_string(),
            },
            Self::Entry { digest } => InboxQuery::Entry {
                digest: digest.to_string(),
            },
        }
    }
}

fn ids(values: &[Digest]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

// A closed projection. Neither the entry's text nor arbitrary extension
// fields can be put on the connection.
fn metadata(write: &Write) -> (Tool, InboxWrite) {
    use InboxWrite as W;
    match write {
        Write::Offer(Offer::New { home, role }) => (
            Tool::Offer,
            W::Offer {
                home: home.clone().into(),
                r#as: role.clone().into(),
            },
        ),
        Write::Offer(Offer::Amend { head, challenges }) => (
            Tool::Offer,
            W::Amend {
                head: head.to_string(),
                challenges: ids(challenges),
            },
        ),
        Write::Accept { head, challenges } => (
            Tool::Accept,
            W::Accept {
                head: head.to_string(),
                challenges: ids(challenges),
            },
        ),
        Write::Decline { head, challenges } => (
            Tool::Decline,
            W::Decline {
                head: head.to_string(),
                challenges: ids(challenges),
            },
        ),
        Write::Result {
            head,
            offer,
            challenges,
            deliveries,
        } => (
            Tool::Result,
            W::Result {
                head: head.to_string(),
                offer: offer.to_string(),
                challenges: ids(challenges),
                deliveries: ids(deliveries),
            },
        ),
        Write::Close {
            head,
            challenges,
            deliveries,
        } => (
            Tool::Close,
            W::Close {
                head: head.to_string(),
                challenges: ids(challenges),
                deliveries: ids(deliveries),
            },
        ),
        Write::Challenge { target, role } => (
            Tool::Challenge,
            W::Challenge {
                target: target.to_string(),
                r#as: role.clone().into(),
            },
        ),
        Write::Answer(Answer::Challenges { challenges }) => (
            Tool::Answer,
            W::Answer {
                challenges: ids(challenges),
            },
        ),
        Write::Answer(Answer::Deliveries { deliveries }) => (
            Tool::Answer,
            W::Decide {
                deliveries: deliveries
                    .iter()
                    .map(|d| InboxDecision {
                        delivery: d.delivery.to_string(),
                        verdict: match d.verdict {
                            Verdict::Taken => InboxVerdict::Taken,
                            Verdict::SentBack => InboxVerdict::SentBack,
                        },
                    })
                    .collect(),
            },
        ),
        Write::Deliver(Delivery::First { offer }) => (
            Tool::Deliver,
            W::Deliver {
                offer: offer.to_string(),
                previous: None,
            },
        ),
        Write::Deliver(Delivery::Correction { offer, previous }) => (
            Tool::Deliver,
            W::Deliver {
                offer: offer.to_string(),
                previous: Some(previous.to_string()),
            },
        ),
    }
}

pub const UNCERTAIN: &str = "The operation may have counted. Repeat exactly the same request with the same operation ID to find out.";

/// Even a retry stores and verifies the entry before asking. Never infer
/// success from the Git ref or retry a question on a different connection.
pub fn submit(
    store: &GitStore,
    writer: Writer,
    entry: &Entry,
    ask: impl FnOnce(InboxQuery) -> Result<InboxAnswer, String>,
) -> Result<Value, String> {
    let request = entry.request();
    let (tool, write) = metadata(&request.write);
    if tool != writer.tool {
        return Err("The caller's sign names a different tool".into());
    }
    let digest = store.store_entry(entry).map_err(|why| why.to_string())?;
    let query = InboxQuery::Commit {
        first: writer.first,
        conversation: writer.conversation,
        task: request.task.to_string(),
        operation: request.operation.to_string(),
        digest: digest.to_string(),
        write,
    };
    match ask(query).map_err(|why| format!("{why}. {UNCERTAIN}"))? {
        InboxAnswer::Written {
            digest: found,
            position,
        } if found == digest.as_str() && position > 0 => Ok(json!({
            "project": request.project, "task": request.task, "operation": request.operation,
            "digest": digest, "position": position,
        })),
        InboxAnswer::Refused { reason } => Err(reason),
        _ => Err(UNCERTAIN.into()),
    }
}

fn item(store: Option<&GitStore>, project: &ProjectId, name: &str, item: InboxItem) -> Value {
    let entry = Digest::try_from(item.digest.as_str())
        .ok()
        .and_then(|digest| store?.entry(project, &digest).ok())
        .filter(|e| {
            e.request().task.as_str() == name
                && e.request().operation.as_str() == item.operation
                && metadata(&e.request().write).1 == item.write
        });
    let mut value = json!(item);
    if let Some(entry) = entry {
        value["text"] = json!(entry.request().text);
    } else {
        value["damaged"] = json!(true);
    }
    value
}

fn task(store: Option<&GitStore>, project: &ProjectId, mut task: InboxTask) -> Value {
    let entries = std::mem::take(&mut task.entries);
    let entries: Vec<_> = entries
        .into_iter()
        .map(|e| item(store, project, &task.task, e))
        .collect();
    let mut value = json!(task);
    value["damaged"] = json!(entries.iter().any(|e| e["damaged"] == true));
    value["entries"] = Value::Array(entries);
    let active = matches!(task.status, InboxStatus::Accepted | InboxStatus::Returned);
    value["newer_offer_waiting"] =
        json!(active && task.accepted.as_ref().is_some_and(|old| old != &task.offer));
    value
}

/// None means no compatible connection. An explicit refusal is never a
/// reason to fall back to possibly stale local project membership.
/// With a snapshot the order is known even when the store cannot be
/// opened. Mark those entries damaged and say why their text is absent.
pub fn read(
    store: Result<&GitStore, String>,
    project: &ProjectId,
    read: &Read,
    answer: Option<InboxAnswer>,
) -> Result<Value, String> {
    match answer {
        Some(InboxAnswer::Refused { reason }) => Err(reason),
        Some(InboxAnswer::Written { .. }) => Err("Unexpected write receipt on a read".into()),
        Some(InboxAnswer::Snapshot { tasks }) => {
            let available = store.as_ref().ok().copied();
            let tasks: Vec<_> = tasks
                .into_iter()
                .map(|t| task(available, project, t))
                .collect();
            let mut view = json!({ "verified": true, "project": project, "tasks": tasks });
            if let Err(why) = store {
                view["warning"] = Value::String(why);
            }
            Ok(view)
        }
        None => local(store?, project, read),
    }
}

fn local(store: &GitStore, project: &ProjectId, read: &Read) -> Result<Value, String> {
    let digests = match read {
        Read::Entry { digest } => vec![digest.clone()],
        _ => store
            .entry_digests(project)
            .map_err(|why| why.to_string())?,
    };
    let mut entries = Vec::new();
    for digest in digests {
        match store.entry(project, &digest) {
            Ok(entry) => {
                if matches!(read, Read::Task { task } if task != &entry.request().task) {
                    continue;
                }
                entries.push(json!({ "digest": digest, "local": entry }));
            }
            Err(ono_handoff::store::Trouble::Nothing) => {}
            Err(_) => entries.push(json!({ "digest": digest, "damaged": true })),
        }
    }
    Ok(json!({
        "verified": false, "project": project,
        "warning": "Not verified, may be incomplete. Local entries may never have counted. No role, state or order is known.",
        "entries": entries,
    }))
}
