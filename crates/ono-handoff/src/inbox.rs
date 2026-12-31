//! RFD 0017, sections 2 and 9. Only the caller's fields belong to an entry.
//! Its digest says nothing about whether the project has committed it.
use crate::names::{Digest, OperationId, ProjectId, Role, Scope};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub project: ProjectId,
    pub task: Scope,
    pub operation: OperationId,
    pub text: String,
    pub write: Write,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum Write {
    Offer(Offer),
    Accept {
        head: Digest,
        challenges: Vec<Digest>,
    },
    Decline {
        head: Digest,
        challenges: Vec<Digest>,
    },
    Result {
        head: Digest,
        offer: Digest,
        challenges: Vec<Digest>,
        deliveries: Vec<Digest>,
    },
    Close {
        head: Digest,
        challenges: Vec<Digest>,
        deliveries: Vec<Digest>,
    },
    Challenge {
        target: Digest,
        #[serde(rename = "as")]
        role: Role,
    },
    Answer(Answer),
    Deliver(Delivery),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Offer {
    New {
        home: Role,
        #[serde(rename = "as")]
        role: Role,
    },
    Amend {
        head: Digest,
        challenges: Vec<Digest>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Delivery {
    First { offer: Digest },
    Correction { offer: Digest, previous: Digest },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Answer {
    Challenges { challenges: Vec<Digest> },
    Deliveries { deliveries: Vec<Decision> },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub delivery: Digest,
    pub verdict: Verdict,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Taken,
    SentBack,
}

/// Only a checked request can reach the store. The order of each set is fixed
/// here, including the verdict that goes with each delivery.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Request")]
pub struct Entry(Request);

impl Entry {
    pub fn request(&self) -> &Request {
        &self.0
    }

    /// SHA-256 of compact UTF-8 JSON in declaration order. These field names,
    /// their order, and the ordering of the lists are part of the v1 format.
    pub fn digest(&self) -> Result<Digest, serde_json::Error> {
        Ok(Digest::of(&serde_json::to_vec(self)?))
    }
}

impl TryFrom<Request> for Entry {
    type Error = &'static str;

    fn try_from(mut request: Request) -> Result<Self, Self::Error> {
        match &mut request.write {
            Write::Offer(Offer::New { .. }) | Write::Challenge { .. } | Write::Deliver(_) => {}
            Write::Offer(Offer::Amend { challenges, .. })
            | Write::Accept { challenges, .. }
            | Write::Decline { challenges, .. } => sort_challenges(challenges)?,
            Write::Result {
                challenges,
                deliveries,
                ..
            }
            | Write::Close {
                challenges,
                deliveries,
                ..
            } => {
                sort_challenges(challenges)?;
                deliveries.sort_unstable();
                check_deliveries(deliveries.iter())?;
            }
            Write::Answer(Answer::Challenges { challenges }) => {
                if challenges.is_empty() {
                    return Err("an answer must name a challenge");
                }
                sort_challenges(challenges)?;
            }
            Write::Answer(Answer::Deliveries { deliveries }) => {
                if deliveries.is_empty() {
                    return Err("an answer must give a verdict");
                }
                deliveries.sort_unstable_by(|a, b| a.delivery.cmp(&b.delivery));
                check_deliveries(deliveries.iter().map(|d| &d.delivery))?;
            }
        }
        Ok(Self(request))
    }
}

fn sort_challenges(challenges: &mut [Digest]) -> Result<(), &'static str> {
    challenges.sort_unstable();
    if challenges.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("a challenge was named twice");
    }
    Ok(())
}

fn check_deliveries<'a>(deliveries: impl Iterator<Item = &'a Digest>) -> Result<(), &'static str> {
    let mut previous = None;
    for delivery in deliveries {
        if previous == Some(delivery) {
            return Err("a delivery was named twice");
        }
        previous = Some(delivery);
    }
    Ok(())
}
