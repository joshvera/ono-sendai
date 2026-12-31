//! The text-free part of RFD 0017 on the host connection. Both ends
//! announce "inbox" before either uses it. Text stays in the Git store.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxQuery {
    // These two also require the separately negotiated records feature.
    Heads {
        task: Option<String>,
    },
    Record {
        session: String,
        head: RecordHead,
        previous: Option<String>,
        ordinary: bool,
        offer: Option<String>,
    },
    List {
        role: String,
    },
    Task {
        task: String,
    },
    Entry {
        digest: String,
    },
    Commit {
        first: String,
        conversation: String,
        task: String,
        operation: String,
        digest: String,
        write: InboxWrite,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxWrite {
    Offer {
        r#as: String,
        home: String,
    },
    Amend {
        head: String,
        challenges: Vec<String>,
    },
    Accept {
        head: String,
        challenges: Vec<String>,
    },
    Decline {
        head: String,
        challenges: Vec<String>,
    },
    Result {
        head: String,
        offer: String,
        challenges: Vec<String>,
        deliveries: Vec<String>,
    },
    Close {
        head: String,
        challenges: Vec<String>,
        deliveries: Vec<String>,
    },
    Challenge {
        r#as: String,
        target: String,
    },
    Answer {
        challenges: Vec<String>,
    },
    Deliver {
        offer: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        previous: Option<String>,
    },
    Decide {
        deliveries: Vec<InboxDecision>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
pub struct InboxDecision {
    pub delivery: String,
    pub verdict: InboxVerdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum InboxVerdict {
    Taken,
    SentBack,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxAnswer {
    Heads {
        session: String,
        heads: Vec<RecordHead>,
    },
    Recorded {
        request: String,
    },
    Changed,
    Refused {
        reason: String,
    },
    Written {
        digest: String,
        position: u32,
    },
    Snapshot {
        tasks: Vec<InboxTask>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum InboxStatus {
    Offered,
    Accepted,
    Declined,
    Returned,
    Closed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
pub struct InboxTask {
    pub task: String,
    pub home: String,
    pub offering: String,
    pub status: InboxStatus,
    pub waiting_for: Option<String>,
    pub head: String,
    pub offer: String,
    pub accepted: Option<String>,
    pub questions: Vec<InboxQuestion>,
    pub deliveries: Vec<String>,
    pub entries: Vec<InboxItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
pub struct InboxQuestion {
    pub digest: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
pub struct InboxItem {
    pub position: u32,
    pub operation: String,
    pub digest: String,
    pub session: String,
    pub name: String,
    pub resumed_from: Option<String>,
    pub role: String,
    pub write: InboxWrite,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
pub struct RecordHead {
    pub task: String,
    pub owner: String,
    pub revision: u32,
    pub record: String,
    pub operation: String,
    pub request: String,
}
