//! The pending view is made anew from the store, the wakes and the product's word, and no task is missing from it.

use std::fs;

use ono_handoff::facts::WorkFact;
use ono_handoff::git::{GitStore, NAMESPACE, ref_of};
use ono_handoff::names::Timestamp;
use ono_handoff::pending::{Pending, PendingTask, State, rebuild, rebuild_of};
use ono_handoff::record::Task;
use ono_handoff::store::{Damage, Receipt, Store, Trouble, Wake};

mod common;
use common::{Product, Repository, contents, request, revision, seen, task};

const NOW: u64 = 1_000;

fn publish(store: &GitStore, task: &Task, n: u32, last: Option<&Receipt>) -> Receipt {
    let text = n.to_string();
    let next = request(
        task,
        &text,
        last.map(|receipt| &receipt.tip),
        contents(&text, vec![]),
    );
    store.publish(&next).unwrap()
}

fn list(store: &GitStore, wakes: &[Wake], product: &Product) -> Result<Pending, Trouble> {
    rebuild(store, wakes, product, Timestamp(NOW))
}

fn pending(task: &Task, state: State) -> PendingTask {
    PendingTask {
        task: task.clone(),
        state,
    }
}

#[test]
fn a_task_leaves_the_list_only_by_a_new_word_that_it_is_over() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let one = task("p", "one");
    let tip = publish(&store, &one, 1, None).tip;
    let (open, unknown) = (State::Open(tip.clone()), State::Unknown(tip));
    let cases = [
        (WorkFact::Open, NOW + 1, NOW + 1, Some(open)),
        (WorkFact::Unknown, NOW + 1, NOW + 1, Some(unknown.clone())),
        (WorkFact::Over, NOW + 1, NOW + 1, None),
        // The product may have opened it again since, or its times are wrong.
        (WorkFact::Over, NOW, NOW + 1, Some(unknown.clone())),
        (WorkFact::Over, NOW - 1, NOW - 1, Some(unknown.clone())),
        (WorkFact::Over, NOW + 2, NOW + 1, Some(unknown.clone())),
        (WorkFact::Open, NOW - 1, NOW - 1, Some(unknown)),
    ];
    for (fact, asked_at, answered_at, expected) in cases {
        let mut product = Product::default();
        let word = seen(fact, asked_at, answered_at);
        product.work.insert("one".to_owned(), word);
        let expected: Vec<_> = expected
            .into_iter()
            .map(|state| pending(&one, state))
            .collect();
        let found = list(&store, &[], &product).unwrap();
        assert_eq!(found.tasks, expected, "{word:?}");
    }
}

/// The product calls all of them over.
#[test]
fn trouble_keeps_a_task_in_the_list_and_no_other_one() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let tasks = ["broken", "lost", "over", "wake-only"].map(|scope| task("p", scope));
    let [broken, lost, over, wake_only] = &tasks;
    let mut product = Product::default();
    for task in &tasks {
        let word = seen(WorkFact::Over, NOW + 1, NOW + 1);
        product.work.insert(task.scope.to_string(), word);
    }
    publish(&store, broken, 1, None);
    publish(&store, over, 1, None);
    let first = publish(&store, lost, 1, None);
    let second = publish(&store, lost, 2, Some(&first));
    let gone = publish(&store, wake_only, 1, None);
    let wakes = [first.wake(), second.wake(), gone.wake()];
    assert_eq!(list(&store, &wakes, &product).unwrap().tasks, []);

    fs::write(repository.0.join(ref_of(broken)), "garbage\n").unwrap();
    let back = first.tip.position.as_str();
    repository.git(&["update-ref", &ref_of(lost), back], b"");
    repository.git(&["update-ref", "-d", &ref_of(wake_only)], b"");
    let unnamed = format!("{NAMESPACE}p/Unnamed");
    repository.git(&["update-ref", &unnamed, back], b"");
    let found = list(&store, &wakes, &product).unwrap();
    assert_eq!(found.unnamed, [unnamed]);
    let [a, b, c] = found.tasks.as_slice() else {
        panic!("{:?}", found.tasks)
    };
    assert_eq!(a.task, *broken);
    assert!(matches!(
        &a.state,
        State::Held(Trouble::Broken {
            at: None,
            why: Damage::Corrupt(_)
        })
    ));
    let lost_at = |known, readable: Option<u32>| {
        State::Held(Trouble::Lost {
            known: revision(known),
            readable: readable.map(revision),
        })
    };
    assert_eq!(*b, pending(lost, lost_at(2, Some(1))));
    assert_eq!(*c, pending(wake_only, lost_at(1, None)));

    // Without the wakes nobody knows of a loss, and the broken one stays.
    let found = list(&store, &[], &product).unwrap();
    assert_eq!(found.tasks.len(), 1);
}

#[test]
fn a_list_that_may_lack_a_task_is_no_list() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let one = task("p", "one");
    publish(&store, &one, 1, None);
    let dir = repository.0.join(NAMESPACE).join("p");
    common::writable(&dir, 0o000);
    let found = list(&store, &[], &Product::default());
    common::writable(&dir, 0o755);
    assert!(matches!(found, Err(Trouble::Unavailable(_))), "{found:?}");
}

#[test]
fn a_list_for_one_project_has_nothing_of_another_but_every_ref_without_a_name() {
    let repository = Repository::new();
    let store = GitStore::open(&repository.0).unwrap();
    let (own, other) = (task("p", "same"), task("q", "same"));
    let tip = publish(&store, &own, 1, None).tip;
    let others = publish(&store, &other, 1, None).tip;
    let strange = format!("{NAMESPACE}strange");
    repository.git(&["update-ref", &strange, others.position.as_str()], b"");
    let gone = |task: Task| Wake {
        task,
        revision: revision(2),
        record: tip.record.clone(),
    };
    let wakes = [gone(task("p", "gone")), gone(task("q", "gone"))];
    let product = Product::default();
    let found = rebuild_of(&own.project, &store, &wakes, &product, Timestamp(NOW)).unwrap();
    let lost = Trouble::Lost {
        known: revision(2),
        readable: None,
    };
    let expected = [
        pending(&task("p", "gone"), State::Held(lost)),
        pending(&own, State::Unknown(tip.clone())),
    ];
    assert_eq!(found.tasks, expected);
    assert_eq!(found.unnamed, [strange]);
    assert_eq!(list(&store, &wakes, &product).unwrap().tasks.len(), 4);
}
