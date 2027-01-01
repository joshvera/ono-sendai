//! The fixtures are what the types say, and the types refuse what is no record.

use std::fs;
use std::path::PathBuf;

use ono_handoff::names::{
    ActionKind, Digest, ProjectId, ReceiptId, Revision, Role, RoleName, Scope, SessionAddress,
};
use ono_handoff::record::{How, Invalid, Record};
use ono_handoff::store::Wake;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/falsifier")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn record(name: &str) -> Record {
    serde_json::from_str(&fixture(name)).unwrap()
}

fn digest(text: &str) -> Digest {
    let hex: String = Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Digest::try_from(hex).unwrap()
}

/// Revision 2 of the fixture with one change.
fn changed(change: impl FnOnce(&mut Value)) -> Result<Record, String> {
    let mut value: Value = serde_json::from_str(&fixture("records/2.json")).unwrap();
    change(&mut value);
    serde_json::from_value(value).map_err(|error| error.to_string())
}

#[test]
fn a_record_is_written_as_it_is_in_the_fixtures() {
    for name in ["records/1.json", "records/2.json"] {
        let written = serde_json::to_string_pretty(&record(name)).unwrap();
        assert_eq!(format!("{written}\n"), fixture(name), "{name}");
    }
}

#[test]
fn the_amendment_names_the_revision_before_and_keeps_the_start() {
    let (one, two) = (record("records/1.json"), record("records/2.json"));
    assert_eq!(one.revision(), Revision::FIRST);
    assert_eq!(Some(two.revision()), one.revision().next());
    assert_eq!(two.previous(), Some(&digest(&fixture("records/1.json"))));
    assert_ne!(one.contents().acceptance, two.contents().acceptance);
    assert_eq!(one.contents().starts, two.contents().starts);
    let [start] = two.contents().starts.as_slice() else {
        panic!("one start")
    };
    assert_eq!(start.against, Revision::FIRST);
    assert_eq!(
        two.contents().owner,
        Role::Custom(RoleName::try_from("lead").unwrap())
    );
}

#[test]
fn each_content_has_the_digest_that_the_records_name() {
    for name in ["records/1.json", "records/2.json"] {
        let record = record(name);
        let contents = record.contents();
        for content in [&contents.decision, &contents.acceptance]
            .into_iter()
            .chain(&contents.evidence)
        {
            assert_eq!(
                digest(&fixture(content.locator.as_str())),
                content.sha256,
                "{}",
                content.locator
            );
        }
    }
}

#[test]
fn the_wake_names_the_revision_that_was_superseded() {
    let wake: Wake = serde_json::from_str(&fixture("wake.json")).unwrap();
    assert_eq!(wake.revision, Revision::FIRST);
    assert_eq!(&wake.task, record("records/2.json").task());
}

/// If this fails after the probe was run again, ono answers differently, and the rules have to be looked at.
#[test]
fn the_replies_are_those_of_the_falsifier() {
    let reply = |name: &str| -> Value {
        let result: Value =
            serde_json::from_str(&fixture(&format!("replies/{name}.json"))).unwrap();
        result["structuredContent"].clone()
    };
    let two = record("records/2.json");
    let How::Prompt { session, request } = &two.contents().starts[0].how else {
        panic!("a prompt")
    };
    let submission = &reply("start")["submission"];
    assert_eq!(submission["agentId"], session.as_str());
    assert_eq!(submission["requestId"], request.as_str());
    assert_eq!(
        (&submission["state"], &submission["error"]["code"]),
        (&json!("running"), &json!("unconfirmed"))
    );

    let project = &reply("project")["project"];
    assert_eq!(project["id"], two.task().project.as_str());
    let holder = &project["roleBindings"]["lead"]["id"];
    assert_eq!(holder, "h:session-b");
    assert_ne!(
        holder,
        session.as_str(),
        "the prompt went to the old holder"
    );
    assert_eq!(&reply("holder")["agent"]["id"], holder);
    let requested = &reply("requested_session")["agent"];
    assert_eq!(
        (&requested["id"], &requested["status"]),
        (&json!(session.as_str()), &json!("idle"))
    );
}

/// What ono says of a prompt, without what differs anyway: its ID is random, and it was changed when it was over.
fn submission(name: &str) -> Value {
    let mut reply: Value = serde_json::from_str(&fixture(&format!("../{name}.json"))).unwrap();
    let submission = &mut reply["structuredContent"]["submission"];
    for field in ["id", "createdAt", "updatedAt"] {
        assert!(submission[field].take() != Value::Null, "{field}");
    }
    reply["structuredContent"].clone()
}

/// The first prompt was never typed, and the worker had the second. If this fails after the probe was run again, ono tells them
/// apart by now, and the rule that "cancelled" proves nothing can be looked at again.
#[test]
fn ono_says_the_same_of_a_cancelled_prompt_whether_or_not_it_was_taken() {
    let never_typed = submission("cancelled/never-typed");
    assert_eq!(never_typed["submission"]["state"], "cancelled");
    assert_eq!(never_typed, submission("cancelled/had-been-taken"));
}

/// The worker never took the first prompt, and a person was wrong to say so. It was at work on the second. The same goes for this
/// rule: "failed" with "unknown" proves nothing.
#[test]
fn ono_says_the_same_of_an_unknown_end_whether_or_not_the_prompt_was_taken() {
    let never_taken = submission("ended-unknown/never-taken");
    let said = &never_taken["submission"];
    assert_eq!(
        (&said["state"], &said["error"]["code"]),
        (&json!("failed"), &json!("unknown"))
    );
    assert_eq!(never_taken, submission("ended-unknown/had-been-taken"));
}

#[test]
fn a_text_that_says_less_or_more_is_no_record() {
    assert!(changed(|_| ()).is_ok());
    for field in [
        "version",
        "project",
        "scope",
        "revision",
        "previous",
        "owner",
        "decision",
        "acceptance",
        "evidence",
        "starts",
    ] {
        let error = changed(|record| {
            record.as_object_mut().unwrap().remove(field);
        });
        assert!(error.is_err(), "without {field}");
    }
    assert!(
        changed(|record| record["accepted"] = json!(true)).is_err(),
        "a decision has no place here"
    );
    assert!(changed(|record| record["starts"][0]["against"] = json!(0)).is_err());
    assert!(
        changed(|record| record["starts"][0]["how"]["prompt"]["holder"] = json!("h:session-b"))
            .is_err()
    );
}

#[test]
fn a_record_that_contradicts_itself_is_refused() {
    let refused = |invalid: Invalid, change: fn(&mut Value)| {
        assert_eq!(changed(change).unwrap_err(), invalid.to_string());
    };
    let s = || record("records/2.json").contents().starts[0].id.clone();
    let revision = |n| Revision::new(n).unwrap();
    refused(Invalid::Version(2), |record| record["version"] = json!(2));
    refused(Invalid::Previous(revision(2)), |record| {
        record["previous"] = Value::Null
    });
    refused(Invalid::Previous(revision(1)), |record| {
        record["revision"] = json!(1)
    });
    refused(Invalid::StartFromLater(s()), |record| {
        record["starts"][0]["against"] = json!(3)
    });
    refused(Invalid::StartTwice(s()), |record| {
        let mut again = record["starts"][0].clone();
        again["how"] = json!({ "create": { "key": "another-attempt" } });
        record["starts"].as_array_mut().unwrap().push(again);
    });
    refused(Invalid::StartTwice("t".try_into().unwrap()), |record| {
        let mut again = record["starts"][0].clone();
        again["id"] = json!("t");
        record["starts"].as_array_mut().unwrap().push(again);
    });
}

#[test]
fn parsing_a_scope_preserves_the_name_or_reports_the_malformed_input() {
    let scope = "task-2".parse::<Scope>().unwrap();
    assert_eq!(scope.as_str(), "task-2");
    let malformed = "../task".parse::<Scope>().unwrap_err();
    assert_eq!(malformed.what, "a scope");
    assert_eq!(malformed.text, "../task");
}

#[test]
fn a_name_that_leads_elsewhere_is_refused() {
    for text in ["", "../x", "a/b", "a b", "a\0"] {
        assert!(ProjectId::try_from(text).is_err(), "{text:?}");
        assert!(Scope::try_from(text).is_err(), "{text:?}");
    }
    // ono takes these, and the name of a ref has no dot of them.
    for text in [".", "..", ".hidden", "44fd-0.project.0"] {
        assert!(ProjectId::try_from(text).is_ok(), "{text:?}");
        assert!(Scope::try_from(text).is_err(), "{text:?}");
    }
    assert!(
        Scope::try_from("Task").is_err(),
        "a disk may not tell it from another"
    );
    for text in ["session", ":session", "host:"] {
        assert!(SessionAddress::try_from(text).is_err(), "{text:?}");
    }
    assert!(
        Role::try_from("worker".to_owned()).is_err(),
        "many have it at once"
    );
    assert_eq!(
        Role::try_from("orchestrator".to_owned()),
        Ok(Role::Orchestrator)
    );
}

#[test]
fn a_start_by_the_product_names_its_kind_and_its_receipt() {
    let start = |kind: &str, receipt: &str| {
        changed(|record| {
            record["starts"][0]["how"] = json!({ "product": { "kind": kind, "receipt": receipt } });
        })
    };
    let record = start("job", "receipts/1").unwrap();
    assert_eq!(
        record.contents().starts[0].how,
        How::Product {
            kind: ActionKind::try_from("job").unwrap(),
            receipt: ReceiptId::try_from("receipts/1").unwrap(),
        }
    );
    for (kind, receipt) in [("", "r"), ("a job", "r"), ("job", ""), ("job", "a\nb")] {
        assert!(start(kind, receipt).is_err(), "{kind:?}, {receipt:?}");
    }
}
