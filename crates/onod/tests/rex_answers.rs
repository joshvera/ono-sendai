mod common;
#[path = "common/rex_peer.rs"]
mod peer;

use ono_harnesses::event::{HostReport, HostResult};
use peer::Peer;
use std::time::{Duration, Instant};

#[test]
fn rex_answers_an_unanswered_close_leaves_the_link_up_and_the_delete_pending() {
    let mut peer = Peer::new();
    let start = Instant::now();
    let (_silence, work) = peer.start();
    let answer = peer.engine.complete(work.join().unwrap()).unwrap();
    assert_eq!(
        answer, None,
        "a timeout cannot establish that the close failed"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(
        peer.log().contains("block.close: timed out after 5s"),
        "{}",
        peer.log()
    );
    assert!(!peer.engine.log().session("a").unwrap().ended());
    assert_eq!(peer.counts(), (1, 1));
    peer.other_tab();
    assert!(matches!(
        peer.again("delete"),
        Some(HostReport::HostResult {
            result: HostResult::Ok,
            ..
        })
    ));
    assert_eq!(peer.counts(), (2, 2));
    assert!(!peer.log().contains("lost Rex"), "{}", peer.log());
}

#[test]
fn rex_answers_a_delete_already_queued_uses_the_replacement_connection() {
    use onod::engine::{Action, HostCommand, Next};
    let mut peer = Peer::new();
    let (held, first) = peer.start();
    let second = HostCommand {
        request: "second".into(),
        session: "b".into(),
        action: Action::Delete { erase: false },
    };
    let Next::Rex(second) = peer.engine.begin(&second).unwrap() else {
        panic!("the first delete blocked the second")
    };
    held.answer(peer::Answer::Eof);
    assert_eq!(peer.engine.complete(first.join().unwrap()).unwrap(), None);
    let report = peer.engine.complete(second.run()).unwrap();
    assert!(matches!(
        report,
        Some(HostReport::HostResult {
            result: HostResult::Ok,
            ..
        })
    ));
    assert_eq!(peer.counts(), (2, 2));
    assert!(!peer.engine.log().session("a").unwrap().ended());
    assert!(peer.engine.status().rex_error.is_none());
}
