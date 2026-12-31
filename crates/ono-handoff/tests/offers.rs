//! For which offer a start was made, by the revision that brought it and by no other one.

use ono_handoff::git::GitStore;
use ono_handoff::names::{Digest, Locator, Timestamp};
use ono_handoff::offer::NoOffer;
use ono_handoff::record::ContentRef;
use ono_handoff::store::{Store, Tip, Trouble, Wake, Whole};

mod common;
use common::{Repository, contents, digest, request, revision, start, task};

fn entry(named: &Digest, sha256: &Digest) -> ContentRef {
    ContentRef {
        locator: Locator::try_from(format!("ono-offer:{named}")).unwrap(),
        sha256: sha256.clone(),
    }
}
fn offer(number: u8) -> ContentRef {
    let digest = digest(&[number]);
    entry(&digest, &digest)
}

/// One revision for each, which brings a start and has these offers in its evidence.
fn published(store: &GitStore, offers: &[Vec<ContentRef>]) -> Vec<Tip> {
    let mut tips: Vec<Tip> = vec![];
    for (number, offers) in (1..).zip(offers) {
        let starts = (1..=number).map(|n| start(&n.to_string(), n)).collect();
        let text = number.to_string();
        let mut next = contents(&text, starts);
        next.evidence.extend(offers.iter().cloned());
        let request = request(&task("p", "t"), &text, tips.last(), next);
        tips.push(store.publish(&request).unwrap().tip);
    }
    tips
}
fn read(store: &GitStore, wakes: &[Wake]) -> Result<Whole, Trouble> {
    store.read_through(&task("p", "t"), wakes, Timestamp(5))
}
fn behind(whole: &Whole) -> Vec<Result<Digest, NoOffer>> {
    let starts = &whole.latest.record.contents().starts;
    starts
        .iter()
        .map(|start| whole.offer_behind(start))
        .collect()
}

#[test]
fn each_start_is_for_the_offer_that_its_own_revision_names() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let odd = entry(&digest(&[1]), &digest(&[2]));
    published(
        &store,
        &[
            vec![offer(1)],
            vec![],
            vec![offer(1), offer(2)],
            vec![odd],
            // The same one twice is two references too.
            vec![offer(3), offer(3)],
            vec![offer(2)],
        ],
    );
    let found = behind(&read(&store, &[]).unwrap());
    let expected = [
        Ok(digest(&[1])),
        Err(NoOffer::None),
        Err(NoOffer::Several),
        Err(NoOffer::Misnamed),
        Err(NoOffer::Several),
        Ok(digest(&[2])),
    ];
    assert_eq!(found, expected);
}

#[test]
fn an_offer_is_evidence_and_neither_a_decision_nor_an_acceptance() {
    for is_decision in [true, false] {
        let repository = Repository::new();
        let store = GitStore::open(&repository.0).unwrap();
        let mut next = contents("1", vec![start("1", 1)]);
        next.evidence.push(offer(1));
        if is_decision {
            next.decision = offer(1);
        } else {
            next.acceptance = offer(1);
        }
        let request = request(&task("p", "t"), "1", None, next);
        store.publish(&request).unwrap();
        let found = behind(&read(&store, &[]).unwrap());
        assert_eq!(found, [Err(NoOffer::Misnamed)]);
    }
}

#[test]
fn the_earlier_revisions_are_of_the_history_that_the_latest_ends() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let tips = published(&store, &[vec![offer(1)], vec![offer(2)], vec![]]);
    let whole = read(&store, &[]).unwrap();
    let latest = store.read(&task("p", "t"), &[], Timestamp(5)).unwrap();
    assert_eq!(whole.latest, latest);
    for (number, tip) in (1..).zip(&tips) {
        let record = whole.at(revision(number)).unwrap();
        assert_eq!(
            (record.revision(), number),
            (tip.revision, tip.revision.get())
        );
        assert_eq!(record.contents().starts.len(), number as usize);
    }
    assert_eq!(whole.at(revision(4)), None);

    // Nothing earlier stands in for a revision that is lost.
    let lost = Wake {
        task: task("p", "t"),
        revision: revision(4),
        record: digest(b"4"),
    };
    assert!(matches!(read(&store, &[lost]), Err(Trouble::Lost { .. })));
}
