//! What ono's tools answer, as far as `assess` needs it. Whatever else a reply has is ignored, and one that cannot be understood
//! says nothing.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::facts::{Busy, Holder, PromptFact, Why, WhyNoHolder};
use crate::names::{ProjectId, RequestId, Role, SessionAddress};

#[derive(Deserialize)]
struct Coded {
    code: String,
}

enum Answer<T> {
    Says(T),
    /// The call failed, with this code.
    Fails(String),
    Unreadable,
}

/// `name` is the key under which a tool has its answer.
fn answer<T: DeserializeOwned>(content: &Value, name: &str) -> Answer<T> {
    match (content.get(name), content.get("error")) {
        (Some(value), None) => T::deserialize(value).map_or(Answer::Unreadable, Answer::Says),
        (None, Some(error)) => {
            Coded::deserialize(error).map_or(Answer::Unreadable, |error| Answer::Fails(error.code))
        }
        _ => Answer::Unreadable,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Submission {
    agent_id: String,
    request_id: String,
    delivery: String,
    state: String,
    error: Option<Coded>,
}

/// `agents_submission`.
pub(crate) fn prompt(
    content: &Value,
    session: &SessionAddress,
    request: &RequestId,
    busy: Busy,
) -> PromptFact {
    let said: Submission = match answer(content, "submission") {
        Answer::Says(said) => said,
        Answer::Fails(code) => {
            return PromptFact::Unknown(match code.as_str() {
                "unknownSubmission" | "unknownAgent" => Why::NotFound,
                _ => Why::Unreadable,
            });
        }
        Answer::Unreadable => return PromptFact::Unknown(Why::Unreadable),
    };
    if said.agent_id != session.as_str() || said.request_id != request.as_str() {
        return PromptFact::Unknown(Why::AboutAnother);
    }
    let code = said.error.as_ref().map(|error| error.code.as_str());
    match (said.state.as_str(), code) {
        ("queued", None) => PromptFact::Queued,
        ("running", Some("unconfirmed")) => PromptFact::Unknown(Why::Unconfirmed),
        ("running", Some("not_linked")) => PromptFact::Unknown(Why::NotLinked),
        ("running", None) => PromptFact::Taken { ended: false },
        ("completed", None) | ("failed", Some("errored" | "interrupted")) => {
            PromptFact::Taken { ended: true }
        }
        ("failed", Some("unknown")) => PromptFact::Unknown(Why::EndedUnknown),
        // Any other prompt waits instead.
        ("failed", Some("busy")) if busy == Busy::NeverTyped && said.delivery == "turn" => {
            PromptFact::Refused
        }
        ("failed", Some("busy")) => PromptFact::Unknown(Why::Busy),
        ("cancelled", None) => PromptFact::Unknown(Why::Cancelled),
        _ => PromptFact::Unknown(Why::Unreadable),
    }
}

/// `agents_submission`, asked whether the prompt was for its session alone. Any other can be for whoever has the role when ono delivers
/// it, and the answer does not say so.
pub(crate) fn is_for_its_session_alone(content: &Value) -> bool {
    matches!(answer::<Submission>(content, "submission"), Answer::Says(said) if said.delivery == "turn")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    id: String,
    /// `"vacant"`, or who it is.
    orchestrator: Value,
    role_bindings: BTreeMap<String, Value>,
    worker_roles: BTreeMap<String, Value>,
}

/// A session that is no member of the project any more has no host here.
#[derive(Deserialize)]
struct Seat {
    id: String,
    host: Option<String>,
}

/// Whom the answer about the project names.
pub(crate) enum Named {
    /// This is known by the one answer.
    Known(Holder),
    /// An ono from before RFD 0018 goes on naming it after it has ended, so another answer has to say that it lives.
    IfItLives(SessionAddress),
}

/// `projects_get`, with ono's directory revision if the answer is about this project.
pub(crate) fn holder(content: &Value, project: &ProjectId, role: &Role) -> (Named, Option<u64>) {
    let unknown = |why| Named::Known(Holder::Unknown(why));
    let said: Project = match answer(content, "project") {
        Answer::Says(said) => said,
        Answer::Fails(code) if code == "not_found" => {
            return (unknown(WhyNoHolder::NoSuchProject), None);
        }
        Answer::Fails(_) | Answer::Unreadable => return (unknown(WhyNoHolder::Unreadable), None),
    };
    if said.id != project.as_str() {
        return (unknown(WhyNoHolder::AboutAnother), None);
    }
    let named = match role {
        Role::Orchestrator if said.orchestrator == "vacant" => Named::Known(Holder::Vacant),
        // ono takes the role from an orchestrator that has ended.
        Role::Orchestrator => match seated(&said.orchestrator) {
            Ok(session) => Named::Known(Holder::Session(session)),
            Err(why) => unknown(why),
        },
        Role::Custom(role) => match said.role_bindings.get(role.as_str()) {
            Some(seat) => match seated(seat) {
                Ok(session) => Named::IfItLives(session),
                Err(why) => unknown(why),
            },
            None if said.worker_roles.contains_key(role.as_str()) => Named::Known(Holder::Vacant),
            None => unknown(WhyNoHolder::NoSuchRole),
        },
    };
    (named, content.get("revision").and_then(Value::as_u64))
}

fn seated(seat: &Value) -> Result<SessionAddress, WhyNoHolder> {
    let seat = Seat::deserialize(seat).map_err(|_| WhyNoHolder::Unreadable)?;
    if seat.host.is_none() {
        return Err(WhyNoHolder::Gone);
    }
    SessionAddress::try_from(seat.id).map_err(|_| WhyNoHolder::Unreadable)
}

#[derive(Deserialize)]
struct Agent {
    id: String,
    status: String,
}

/// `agents_get`, asked whether this session is known to have ended. ono says `archived` also of one that it is still to close, and
/// knows nothing of one that was erased.
pub(crate) fn has_ended(content: &Value, session: &SessionAddress) -> bool {
    matches!(answer::<Agent>(content, "agent"), Answer::Says(said) if said.id == session.as_str() && said.status == "unavailable")
}

/// `agents_get`, asked whether this session lives.
pub(crate) fn if_it_lives(content: &Value, session: SessionAddress) -> Holder {
    let said: Agent = match answer(content, "agent") {
        Answer::Says(said) => said,
        Answer::Fails(code) if code == "unknownAgent" => return Holder::Unknown(WhyNoHolder::Gone),
        Answer::Fails(_) | Answer::Unreadable => return Holder::Unknown(WhyNoHolder::Unreadable),
    };
    if said.id != session.as_str() {
        return Holder::Unknown(WhyNoHolder::AboutAnother);
    }
    match said.status.as_str() {
        "starting" | "idle" | "working" | "input_required" => Holder::Session(session),
        "unavailable" | "archived" => Holder::Unknown(WhyNoHolder::Gone),
        _ => Holder::Unknown(WhyNoHolder::Unreadable),
    }
}
