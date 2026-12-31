//! The onod peer of specs/receipt-replay.spock. The worker sends its own
//! deliveries and receipts. Only the session name differs in the test tab.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Host;
use ono_harnesses::event::{Delivery, DeliveryResult, Event, Harness, Unresolved};
use ono_rex::Status;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Request {
    Reset,
    Turn,
    Free,
    News,
    Deliver(Delivery),
    Ack(Unresolved),
    Take,
}

#[derive(Serialize)]
struct Reply {
    gate: bool,
    pastes: usize,
    events: Vec<Event>,
    unresolved: Option<Unresolved>,
    result: Option<DeliveryResult>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut h = Host::new(Harness::Claude);
    for line in io::stdin().lock().lines() {
        let mut events = Vec::new();
        let mut result = None;
        match serde_json::from_str(&line?)? {
            Request::Reset => {
                h = Host::new(Harness::Claude);
                h.report(Status::Idle);
            }
            Request::Turn => {
                h.report(Status::Working);
                h.report(Status::Done);
                h.seconds(10);
            }
            Request::Free => h.seconds(2),
            Request::News => {
                while let Some(event) = h.s().events().front().cloned() {
                    assert!(h.log.acknowledge("s", &event.id)?);
                    events.push(event);
                }
            }
            Request::Deliver(mut mail) => {
                mail.session = "s".into();
                result = Some(h.deliver(&mail));
            }
            Request::Ack(mut key) => {
                key.session = "s".into();
                assert!(h.log.acknowledge_unresolved(&key)?);
            }
            Request::Take => assert!(h.take()),
        }
        let reply = Reply {
            gate: h.s().gate_open(),
            pastes: h.tab.pastes.len(),
            events,
            unresolved: h.log.unresolved().next().cloned(),
            result,
        };
        println!("{}", serde_json::to_string(&reply)?);
    }
    Ok(())
}
