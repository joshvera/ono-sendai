//! Entry identity, isolation and recovery using the same bare store as records.
mod common;

use common::{Repository, contents, digest, request, task};
use ono_handoff::git::{GitStore, inbox::ref_of};
use ono_handoff::inbox::{Answer, Decision, Delivery, Entry, Offer, Request, Verdict, Write};
use ono_handoff::names::{Role, Timestamp};
use ono_handoff::store::{Store, Trouble};
use std::fs;
use std::os::unix::fs::symlink;

fn new_offer() -> Request {
    Request {
        project: "Sample:1".try_into().unwrap(),
        task: "t".try_into().unwrap(),
        operation: "op-00001".try_into().unwrap(),
        text: "the work".into(),
        write: Write::Offer(Offer::New {
            home: "eng".to_owned().try_into().unwrap(),
            role: Role::Orchestrator,
        }),
    }
}

#[test]
fn every_tool_round_trips_and_the_first_offer_has_a_stable_digest() {
    let request = new_offer();
    let head = digest(b"head");
    let previous = digest(b"previous");
    let challenges = vec![digest(b"question")];
    let deliveries = vec![previous.clone()];
    let offer = digest(b"offer");
    let entry = Entry::try_from(request.clone()).unwrap();
    assert_eq!(
        entry.digest().unwrap().as_str(),
        "131b4087a616d118d245f1f5b1b397d5f271756674aa2604e6fcfe5fcc3ce355"
    );
    for write in [
        request.write.clone(),
        Write::Offer(Offer::Amend {
            head: head.clone(),
            challenges: vec![],
        }),
        Write::Accept {
            head: head.clone(),
            challenges: challenges.clone(),
        },
        Write::Decline {
            head: head.clone(),
            challenges: vec![],
        },
        Write::Challenge {
            target: head.clone(),
            role: Role::Orchestrator,
        },
        Write::Answer(Answer::Challenges {
            challenges: challenges.clone(),
        }),
        Write::Deliver(Delivery::First {
            offer: offer.clone(),
        }),
        Write::Deliver(Delivery::Correction {
            offer: offer.clone(),
            previous: previous.clone(),
        }),
        Write::Answer(Answer::Deliveries {
            deliveries: vec![Decision {
                delivery: previous,
                verdict: Verdict::SentBack,
            }],
        }),
        Write::Result {
            head: head.clone(),
            offer,
            challenges: challenges.clone(),
            deliveries: deliveries.clone(),
        },
        Write::Close {
            head,
            challenges,
            deliveries,
        },
    ] {
        let entry = Entry::try_from(Request {
            write,
            ..request.clone()
        })
        .unwrap();
        let bytes = serde_json::to_vec(&entry).unwrap();
        assert_eq!(entry.digest().unwrap(), digest(&bytes));
        assert_eq!(serde_json::from_slice::<Entry>(&bytes).unwrap(), entry);
    }
}

#[test]
fn wrong_shapes_never_make_an_entry() {
    let mut value = serde_json::to_value(new_offer()).unwrap();
    value["write"]["head"] = serde_json::to_value(digest(b"head")).unwrap();
    assert!(serde_json::from_value::<Entry>(value).is_err());
    for name in ["project", "task", "operation", "text", "write"] {
        let mut value = serde_json::to_value(new_offer()).unwrap();
        value.as_object_mut().unwrap().remove(name);
        assert!(
            serde_json::from_value::<Entry>(value).is_err(),
            "missing {name}"
        );
    }
    let mut value = serde_json::to_value(new_offer()).unwrap();
    value["session"] = "some-session".into();
    assert!(serde_json::from_value::<Entry>(value).is_err());
    let mut value = serde_json::to_value(Request {
        write: Write::Deliver(Delivery::First {
            offer: digest(b"offer"),
        }),
        ..new_offer()
    })
    .unwrap();
    value["write"]["previous"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<Entry>(value).is_err());
}

#[test]
fn records_and_entries_share_a_store_without_seeing_each_other_even_packed() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let repo = Repository::with(&["--bare", format]);
        let store = GitStore::open(&repo.0).unwrap();
        let task = task("Sample:1", "t");
        let record = store
            .publish(&request(&task, "first", None, contents("done", vec![])))
            .unwrap();
        let listed = store.tasks().unwrap();
        let entry = Entry::try_from(new_offer()).unwrap();
        let other = Entry::try_from(Request {
            project: "sample:1".try_into().unwrap(),
            ..new_offer()
        })
        .unwrap();
        let id = store.store_entry(&entry).unwrap();
        let second = store.store_entry(&other).unwrap();
        let project = &entry.request().project;
        let name = ref_of(project, &id);
        assert_eq!(name, format!("refs/ono-inbox/v1/%53ample%3a1/{id}"));
        repo.line(&["pack-refs", "--all"]);
        repo.line(&["repack", "-ad"]);
        let store = GitStore::open(&repo.0).unwrap();
        assert_eq!(store.entry_digests(project).unwrap(), vec![id.clone()]);
        assert_eq!(store.entry(project, &id).unwrap(), entry);
        assert_eq!(store.entry(project, &second), Err(Trouble::Nothing));
        assert_eq!(store.tasks().unwrap(), listed);
        assert_eq!(
            store.read(&task, &[], Timestamp(0)).unwrap().tip,
            record.tip
        );
        assert_eq!(store.store_entry(&entry).unwrap(), id);
        assert!(!repo.0.join(name).exists(), "a packed entry was rewritten");
    }
}

#[test]
fn repairing_a_ref_cannot_write_through_a_link_or_steal_a_lock() {
    let repo = Repository::new();
    let store = GitStore::open(&repo.0).unwrap();
    let entry = Entry::try_from(new_offer()).unwrap();
    let id = store.store_entry(&entry).unwrap();
    let project = &entry.request().project;
    let path = repo.0.join(ref_of(project, &id));
    let lock = path.with_extension("lock");
    fs::write(&path, b"broken").unwrap();
    fs::write(&lock, b"another writer").unwrap();
    assert!(store.store_entry(&entry).is_err());
    assert_eq!(fs::read(&lock).unwrap(), b"another writer");
    fs::remove_file(lock).unwrap();
    assert_eq!(store.store_entry(&entry).unwrap(), id);
    assert_eq!(store.entry(project, &id).unwrap(), entry);
    fs::remove_file(&path).unwrap();
    let elsewhere = repo.0.join("elsewhere");
    fs::write(&elsewhere, b"unchanged").unwrap();
    symlink(&elsewhere, &path).unwrap();
    assert!(store.store_entry(&entry).is_err());
    assert_eq!(fs::read(elsewhere).unwrap(), b"unchanged");
}

#[test]
fn staging_an_intact_request_never_contends_with_a_writer() {
    let repo = Repository::new();
    let store = GitStore::open(&repo.0).unwrap();
    let req = request(
        &task("forecast", "rain"),
        "rain",
        None,
        contents("ready", vec![]),
    );
    let id = store.stage(&req).unwrap();
    let name = ono_handoff::git::inbox::request_ref(&id);
    let old = repo.line(&["rev-parse", &name]);
    let lock = repo.0.join(&name).with_extension("lock");
    fs::write(&lock, b"in progress").unwrap();
    assert_eq!(store.stage(&req), Ok(id));
    assert_eq!(fs::read(lock).unwrap(), b"in progress");
    assert_eq!(repo.line(&["rev-parse", &name]), old);
}

#[test]
fn staging_repairs_a_corrupt_loose_object_without_changing_the_request_digest() {
    let repo = Repository::new();
    let store = GitStore::open(&repo.0).unwrap();
    let req = request(
        &task("forecast", "rain"),
        "rain",
        None,
        contents("ready", vec![]),
    );
    let id = store.stage(&req).unwrap();
    let name = ono_handoff::git::inbox::request_ref(&id);
    let object = repo.line(&["rev-parse", &name]);
    fs::write(repo.object(&object), b"broken").unwrap();
    assert!(matches!(store.staged(&id), Err(Trouble::Broken { .. })));
    assert_eq!(store.stage(&req), Ok(id.clone()));
    assert_ne!(repo.line(&["rev-parse", &name]), object);
    assert_eq!(store.staged(&id).unwrap(), req);
    assert!(store.tasks().unwrap().is_empty());
}

#[test]
fn old_staged_requests_remain_readable_and_cannot_be_relabelled() {
    let repo = Repository::new();
    let store = GitStore::open(&repo.0).unwrap();
    let req = request(
        &task("forecast", "rain"),
        "rain",
        None,
        contents("ready", vec![]),
    );
    let mut old = serde_json::to_vec_pretty(&req).unwrap();
    old.push(b'\n');
    let id = digest(&old);
    let object = repo.write("blob", &old);
    let link = |key| {
        repo.line(&[
            "update-ref",
            &ono_handoff::git::inbox::request_ref(key),
            &object,
        ])
    };
    link(&id);
    assert_eq!(store.staged(&id).unwrap(), req);
    let other = digest(b"another request");
    link(&other);
    assert!(matches!(store.staged(&other), Err(Trouble::Broken { .. })));
}
