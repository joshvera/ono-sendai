//! What follows from ono's answers and the product's evidence: which facts are known, when they were so, and what holds an item.

use std::collections::BTreeMap;
use std::fs;

use ono_handoff::facts::{
    AboutPrompt, ActionFact, Assessment, Busy, ContentFact, Hold, Holder, MatchInPart, Observed,
    OnoFacts, PromptFact, Reply, Why, WhyNoHolder, assess,
};
use ono_handoff::git::GitStore;
use ono_handoff::names::{FieldName, Revision, Timestamp};
use ono_handoff::record::{ContentRef, Contents, How, Record, Start};
use ono_handoff::store::{Latest, Store, Tip, Wake};
use serde_json::{Value, json};

mod common;
use common::{Product, Repository, contents, digest, fixture, item, path, seen, start};

/// The record is read then, and everything is asked for after that, unless a test says otherwise.
const READ_AT: u64 = 1_000;
const ASKED: u64 = 1_001;
const ANSWERED: u64 = 1_005;

/// The `structuredContent` of a recorded result.
fn recorded(name: &str) -> Value {
    let text = fs::read_to_string(path(&format!("{name}.json"))).unwrap();
    let result: Value = serde_json::from_str(&text).unwrap();
    result["structuredContent"].clone()
}

fn reply(content: Value) -> Reply {
    Reply {
        asked_at: Timestamp(ASKED),
        answered_at: Timestamp(ANSWERED),
        content,
    }
}

/// Whom ono names, and that this session lives. The second is asked for once the first is there.
fn a_known_holder() -> OnoFacts {
    OnoFacts {
        project: Some(reply(recorded("falsifier/replies/project"))),
        holder: Some(Reply {
            asked_at: Timestamp(ANSWERED),
            answered_at: Timestamp(ANSWERED + 1),
            content: recorded("falsifier/replies/holder"),
        }),
        starts: BTreeMap::new(),
    }
}

fn unread<T>(fact: T) -> Observed<T> {
    seen(fact, READ_AT, READ_AT)
}

fn latest_with(contents: Contents) -> Latest {
    let item = item("project-example", "example-item");
    let record = Record::new(item, Revision::FIRST, None, contents).unwrap();
    let tip = Tip {
        revision: Revision::FIRST,
        record: digest(b"of the record"),
        position: "position".try_into().unwrap(),
    };
    Latest {
        record,
        tip,
        read_at: Timestamp(READ_AT),
    }
}

/// A record with this one start, and contents that match, so that only the start can hold the item.
fn about(start: &Start, ono: &OnoFacts, evidence: Vec<Observed<ActionFact>>) -> Assessment {
    let latest = latest_with(contents("acceptance", vec![start.clone()]));
    let mut product = Product::default();
    for name in ["decision", "acceptance"] {
        let matches = seen(ContentFact::Matches, ASKED, ANSWERED);
        product
            .contents
            .insert(format!("contents/{name}.md"), matches);
    }
    product.starts.insert(start.id.to_string(), evidence);
    assess(&latest, ono, &product)
}

fn about_prompt(content: Value, busy: Busy) -> OnoFacts {
    let mut ono = a_known_holder();
    let about = AboutPrompt {
        reply: reply(content),
        busy,
    };
    ono.starts.insert("s".try_into().unwrap(), about);
    ono
}

/// What `agents_submission` says of the start `s`.
fn submission(state: &str, code: Option<&str>) -> Value {
    let mut content = recorded("falsifier/replies/start");
    let submission = content["submission"].as_object_mut().unwrap();
    submission.insert("state".to_owned(), json!(state));
    submission.insert("delivery".to_owned(), json!("turn"));
    match code {
        Some(code) => submission.insert(
            "error".to_owned(),
            json!({ "code": code, "message": "words" }),
        ),
        None => submission.remove("error"),
    };
    content
}

fn in_part(unproved: &str) -> ActionFact {
    let field = |name: &str| vec![FieldName::try_from(name).unwrap()];
    ActionFact::Unknown(Why::MatchedInPart(
        MatchInPart::new(field("key"), field(unproved)).unwrap(),
    ))
}

fn is_held(assessment: &Assessment) -> bool {
    let start = Hold::Start("s".try_into().unwrap());
    match assessment.holds.as_slice() {
        [] => false,
        [hold] if *hold == start => true,
        holds => panic!("{holds:?}"),
    }
}

// ─── The falsifier ───────────────────────────────────────────────────────────

/// From the store, the wake and the replies alone: see `fixtures/README.md`.
#[test]
fn the_new_holder_learns_what_is_known_and_that_the_prompt_is_not() {
    let repository = Repository::new();
    let stream = fs::read(path("falsifier/store.fast-import")).unwrap();
    repository.git(&["fast-import", "--quiet"], &stream);
    let store = GitStore::open(&repository.0).unwrap();
    let wake: Wake = fixture("falsifier/wake.json");
    let read_at = Timestamp(READ_AT);
    let latest = store
        .read(&wake.item, std::slice::from_ref(&wake), read_at)
        .unwrap();
    let ono = about_prompt(recorded("falsifier/replies/start"), Busy::Unknown);

    let mut product = Product::default();
    let record: Record = fixture("falsifier/records/2.json");
    for ContentRef { locator, sha256 } in
        [&record.contents().acceptance, &record.contents().decision]
            .into_iter()
            .chain(&record.contents().evidence)
    {
        let retained = fs::read(path("falsifier").join(locator.as_str())).unwrap();
        assert_eq!(digest(&retained), *sha256);
        let matches = seen(ContentFact::Matches, ASKED, ANSWERED);
        product.contents.insert(locator.to_string(), matches);
    }

    let found = assess(&latest, &ono, &product);
    assert_eq!(found.record, record);
    assert_eq!(
        found.record.contents().acceptance.locator.as_str(),
        "contents/acceptance-2.md"
    );
    let holder = Holder::Session("h:session-b".try_into().unwrap());
    assert_eq!(found.holder, seen(holder, ASKED, ANSWERED));
    assert_eq!(found.account_revision, Some(6));
    let [state] = found.starts.as_slice() else {
        panic!("one start")
    };
    let prompt = state.prompt.as_ref().unwrap();
    let unconfirmed = PromptFact::Unknown(Why::Unconfirmed);
    assert_eq!(*prompt, seen(unconfirmed, ASKED, ANSWERED));
    assert_eq!(state.action, unread(ActionFact::Unknown(Why::NoEvidence)));
    for moment in [0, READ_AT, ANSWERED, ANSWERED + 1, u64::MAX] {
        assert_eq!(prompt.as_of(Timestamp(moment)), None);
        assert_eq!(state.action.as_of(Timestamp(moment)), None);
    }
    assert!(is_held(&found));
}

// ─── A prompt ────────────────────────────────────────────────────────────────

/// For each answer: what it proves, and whether the start holds the item with no evidence, with a proof that it was started, with
/// one that it never can be, and with a receipt that matches in part.
#[test]
fn a_prompt_holds_its_item_until_it_is_settled_and_cannot_come_again() {
    use Busy::{NeverTyped, Unknown as Unvouched};
    let unknown = PromptFact::Unknown;
    let always = [true; 4];
    let never = [false; 4];
    let unless_proved = [true, false, false, true];
    let cases = [
        ("queued", None, Unvouched, PromptFact::Queued, always),
        (
            "running",
            Some("unconfirmed"),
            Unvouched,
            unknown(Why::Unconfirmed),
            always,
        ),
        (
            "running",
            Some("not_linked"),
            Unvouched,
            unknown(Why::NotLinked),
            always,
        ),
        (
            "running",
            None,
            Unvouched,
            PromptFact::Taken { ended: false },
            never,
        ),
        (
            "completed",
            None,
            Unvouched,
            PromptFact::Taken { ended: true },
            never,
        ),
        (
            "failed",
            Some("errored"),
            Unvouched,
            PromptFact::Taken { ended: true },
            never,
        ),
        (
            "failed",
            Some("interrupted"),
            Unvouched,
            PromptFact::Taken { ended: true },
            never,
        ),
        (
            "failed",
            Some("unknown"),
            Unvouched,
            unknown(Why::EndedUnknown),
            unless_proved,
        ),
        (
            "failed",
            Some("busy"),
            Unvouched,
            unknown(Why::Busy),
            always,
        ),
        // With a proof that it was started, one of the two is wrong.
        (
            "failed",
            Some("busy"),
            NeverTyped,
            PromptFact::Refused,
            [false, true, false, true],
        ),
        (
            "cancelled",
            None,
            NeverTyped,
            unknown(Why::Cancelled),
            unless_proved,
        ),
        // Of a later ono, or of none.
        ("failed", None, NeverTyped, unknown(Why::Unreadable), always),
        (
            "failed",
            Some("other"),
            NeverTyped,
            unknown(Why::Unreadable),
            always,
        ),
        (
            "running",
            Some("other"),
            NeverTyped,
            unknown(Why::Unreadable),
            always,
        ),
        (
            "completed",
            Some("busy"),
            NeverTyped,
            unknown(Why::Unreadable),
            always,
        ),
        (
            "cancelled",
            Some("busy"),
            NeverTyped,
            unknown(Why::Unreadable),
            always,
        ),
        (
            "queued",
            Some("busy"),
            NeverTyped,
            unknown(Why::Unreadable),
            always,
        ),
        ("done", None, NeverTyped, unknown(Why::Unreadable), always),
    ];
    let evidence = [
        vec![],
        vec![seen(ActionFact::Started, ASKED, ANSWERED)],
        vec![seen(ActionFact::NotStarted, ASKED, ANSWERED)],
        vec![seen(in_part("number"), ASKED, ANSWERED)],
    ];
    let start = start("s", 1);
    for (state, code, busy, fact, held) in cases {
        let ono = about_prompt(submission(state, code), busy);
        for (evidence, held) in evidence.iter().zip(held) {
            let found = about(&start, &ono, evidence.clone());
            let what = format!("{state}, {code:?}, {busy:?}, {evidence:?}");
            let prompt = seen(fact.clone(), ASKED, ANSWERED);
            assert_eq!(found.starts[0].prompt, Some(prompt), "{what}");
            assert_eq!(is_held(&found), held, "{what}");
        }
    }
}

/// Only such a prompt is ever refused. What waits is not.
#[test]
fn a_refusal_of_a_prompt_that_waits_is_none() {
    let mut content = submission("failed", Some("busy"));
    content["submission"]["delivery"] = json!("followUp");
    let ono = about_prompt(content, Busy::NeverTyped);
    let found = about(&start("s", 1), &ono, vec![]);
    let prompt = found.starts[0].prompt.as_ref().unwrap();
    assert_eq!(prompt.fact, PromptFact::Unknown(Why::Busy));
    assert!(is_held(&found));
}

/// The first prompt was never typed, and the worker had the second.
#[test]
fn both_histories_of_a_cancelled_prompt_are_unknown_and_so_are_both_unknown_ends() {
    let pairs = [
        (
            Why::Cancelled,
            ["cancelled/never-typed", "cancelled/had-been-taken"],
        ),
        (
            Why::EndedUnknown,
            ["ended-unknown/never-taken", "ended-unknown/had-been-taken"],
        ),
    ];
    for (why, names) in pairs {
        let [one, other] = names.map(|name| {
            let content = recorded(name);
            let submission = &content["submission"];
            let text = |field: &str| submission[field].as_str().unwrap().try_into().unwrap();
            let mut start = start("s", 1);
            start.how = How::Prompt {
                session: submission["agentId"].as_str().unwrap().try_into().unwrap(),
                request: text("requestId"),
            };
            let ono = about_prompt(content, Busy::NeverTyped);
            let proof = |fact| vec![seen(fact, ASKED, ANSWERED)];
            [
                about(&start, &ono, vec![]),
                about(&start, &ono, proof(ActionFact::Started)),
                about(&start, &ono, proof(ActionFact::NotStarted)),
            ]
        });
        assert_eq!(one, other);
        assert_eq!(one.each_ref().map(is_held), [true, false, false]);
        for found in one {
            let prompt = found.starts[0].prompt.as_ref().unwrap();
            assert_eq!(prompt.fact, PromptFact::Unknown(why.clone()));
        }
    }
}

#[test]
fn a_reply_that_says_nothing_of_this_prompt_holds_the_item_whatever_is_proved() {
    let of = |field: &str| {
        let mut content = submission("completed", None);
        content["submission"][field] = json!("h:another");
        content
    };
    let mut both = submission("completed", None);
    both["error"] = json!({ "code": "unknownAgent" });
    let cases = [
        (of("agentId"), Why::AboutAnother),
        (of("requestId"), Why::AboutAnother),
        (
            json!({ "error": { "code": "unknownSubmission" } }),
            Why::NotFound,
        ),
        (
            json!({ "error": { "code": "unknownAgent" } }),
            Why::NotFound,
        ),
        (
            json!({ "error": { "code": "unavailable" } }),
            Why::Unreadable,
        ),
        (json!({ "submission": {} }), Why::Unreadable),
        (both, Why::Unreadable),
        (json!({}), Why::Unreadable),
        (Value::Null, Why::Unreadable),
    ];
    for (content, why) in cases {
        let ono = about_prompt(content, Busy::NeverTyped);
        for fact in [ActionFact::Started, ActionFact::NotStarted] {
            let found = about(&start("s", 1), &ono, vec![seen(fact, ASKED, ANSWERED)]);
            let prompt = found.starts[0].prompt.as_ref().unwrap();
            assert_eq!(prompt.fact, PromptFact::Unknown(why.clone()));
            assert!(is_held(&found), "{why:?}");
        }
    }
}

// ─── Other starts ────────────────────────────────────────────────────────────

#[test]
fn a_start_that_was_no_prompt_is_settled_by_the_product_alone() {
    let create = How::Create {
        key: "a-create-key".try_into().unwrap(),
    };
    let product = How::Product {
        kind: "job".try_into().unwrap(),
        receipt: "receipts/1".try_into().unwrap(),
    };
    // Started, never can be, in part, nothing.
    let cases = [
        (create, [false, true, true, true]),
        (product, [false, false, true, true]),
    ];
    let evidence = [
        vec![seen(ActionFact::Started, ASKED, ANSWERED)],
        vec![seen(ActionFact::NotStarted, ASKED, ANSWERED)],
        vec![seen(in_part("number"), ASKED, ANSWERED)],
        vec![],
    ];
    for (how, held) in cases {
        let start = Start {
            how,
            ..start("s", 1)
        };
        for (evidence, held) in evidence.iter().zip(held) {
            // Somebody asked ono about a prompt under this ID all the same.
            for content in [submission("completed", None), submission("queued", None)] {
                let ono = about_prompt(content, Busy::NeverTyped);
                let found = about(&start, &ono, evidence.clone());
                assert_eq!(found.starts[0].prompt, None);
                assert_eq!(is_held(&found), held, "{:?}, {evidence:?}", start.how);
            }
        }
    }
}

// ─── Several looks at one action ─────────────────────────────────────────────

#[test]
fn all_evidence_is_weighed_together() {
    use ActionFact::{NotStarted, Started};
    let new = |fact| seen(fact, ASKED, ANSWERED);
    let old = |fact| seen(fact, READ_AT - 5, ANSWERED);
    let contradictory = unread(ActionFact::Unknown(Why::Contradictory));
    let unread_one = unread(ActionFact::Unknown(Why::Unread));
    let cases = [
        // Of several that say the same, the one that was answered first.
        (
            vec![
                seen(in_part("number"), 1_001, 1_001),
                seen(Started, 1_003, 1_009),
                seen(Started, 1_001, 1_004),
                seen(Started, 1_002, 1_004),
            ],
            seen(Started, 1_002, 1_004),
        ),
        (vec![new(NotStarted), new(Started)], contradictory.clone()),
        (
            vec![new(in_part("number")), new(NotStarted)],
            contradictory.clone(),
        ),
        (
            vec![new(ActionFact::Unknown(Why::Contradictory))],
            contradictory.clone(),
        ),
        // One that is too old proves nothing, and still speaks against the other.
        (vec![old(Started)], unread_one.clone()),
        (vec![old(NotStarted)], unread_one.clone()),
        (vec![old(in_part("number"))], unread_one),
        (vec![old(Started), new(NotStarted)], contradictory.clone()),
        (vec![new(Started), old(NotStarted)], contradictory.clone()),
        (vec![old(in_part("number")), new(NotStarted)], contradictory),
        (vec![old(Started), new(Started)], new(Started)),
        (vec![old(NotStarted), new(NotStarted)], new(NotStarted)),
        // The first match in part, whatever comes before and after it.
        (
            vec![
                new(ActionFact::Unknown(Why::NoEvidence)),
                old(in_part("size")),
                seen(in_part("number"), 1_002, 1_008),
                new(in_part("time")),
            ],
            seen(in_part("number"), 1_002, 1_008),
        ),
        (
            vec![new(ActionFact::Unknown(Why::NoEvidence))],
            new(ActionFact::Unknown(Why::NoEvidence)),
        ),
        (vec![], unread(ActionFact::Unknown(Why::NoEvidence))),
    ];
    let ono = about_prompt(submission("cancelled", None), Busy::Unknown);
    for (evidence, expected) in cases {
        let mut turned = evidence.clone();
        turned.reverse();
        let found = about(&start("s", 1), &ono, evidence);
        let is_proved = !matches!(expected.fact, ActionFact::Unknown(_));
        assert_eq!(found.starts[0].action, expected);
        assert_eq!(is_held(&found), !is_proved, "{expected:?}");
        if is_proved {
            let found = about(&start("s", 1), &ono, turned);
            assert_eq!(found.starts[0].action, expected, "in any order");
        }
    }
}

/// ono says that the agent has the prompt, or that nobody ever had it.
#[test]
fn what_speaks_against_a_known_prompt_holds_the_item() {
    let old = |fact| seen(fact, READ_AT, ANSWERED);
    let new = |fact| seen(fact, ASKED, ANSWERED);
    let taken = about_prompt(submission("completed", None), Busy::Unknown);
    let both = vec![new(ActionFact::Started), new(ActionFact::NotStarted)];
    assert!(is_held(&about(&start("s", 1), &taken, both)));

    let refused = about_prompt(submission("failed", Some("busy")), Busy::NeverTyped);
    for evidence in [ActionFact::Started, in_part("number")] {
        for evidence in [old(evidence.clone()), new(evidence)] {
            assert!(is_held(&about(&start("s", 1), &refused, vec![evidence])));
        }
    }
    let never = vec![old(ActionFact::NotStarted)];
    assert!(!is_held(&about(&start("s", 1), &refused, never)));
}

// ─── Which answers count ─────────────────────────────────────────────────────

/// Asked before the record was read, or in the same millisecond, or answered before it was asked.
const TOO_EARLY: [(u64, u64); 4] = [
    (READ_AT - 1, ANSWERED),
    (READ_AT, ANSWERED),
    (READ_AT - 5, READ_AT - 1),
    (ANSWERED, ASKED),
];

#[test]
fn an_answer_that_may_be_older_than_the_record_proves_nothing() {
    let start = start("s", 1);
    for (asked_at, answered_at) in TOO_EARLY {
        let early = |content| Reply {
            asked_at: Timestamp(asked_at),
            answered_at: Timestamp(answered_at),
            content,
        };
        let mut ono = a_known_holder();
        ono.project = Some(early(recorded("falsifier/replies/project")));
        let about = AboutPrompt {
            reply: early(submission("completed", None)),
            busy: Busy::Unknown,
        };
        ono.starts.insert(start.id.clone(), about);
        let latest = latest_with(contents("acceptance", vec![start.clone()]));
        let mut product = Product::default();
        for name in ["decision", "acceptance"] {
            let matches = seen(ContentFact::Matches, asked_at, answered_at);
            product
                .contents
                .insert(format!("contents/{name}.md"), matches);
        }
        let started = seen(ActionFact::Started, asked_at, answered_at);
        product.starts.insert(start.id.to_string(), vec![started]);

        let found = assess(&latest, &ono, &product);
        assert_eq!(
            found.holder,
            unread(Holder::Unknown(WhyNoHolder::Unread)),
            "{asked_at}, {answered_at}"
        );
        assert_eq!(found.account_revision, None);
        assert_eq!(found.contents, [unread(ContentFact::Unknown); 2]);
        let state = &found.starts[0];
        assert_eq!(state.prompt, Some(unread(PromptFact::Unknown(Why::Unread))));
        assert_eq!(state.action, unread(ActionFact::Unknown(Why::Unread)));
        let contents = latest.record.contents();
        let expected = [
            Hold::Content(contents.decision.clone(), ContentFact::Unknown),
            Hold::Content(contents.acceptance.clone(), ContentFact::Unknown),
            Hold::Start(start.id.clone()),
            Hold::Holder,
        ];
        assert_eq!(found.holds, expected);
    }
    // Nobody asked anything.
    let latest = latest_with(contents("acceptance", vec![start]));
    let found = assess(&latest, &OnoFacts::default(), &Product::default());
    assert_eq!(found.holds.len(), 4);
}

#[test]
fn a_span_the_wrong_way_round_says_nothing_of_any_moment() {
    let turned = seen(ActionFact::Started, ANSWERED, ASKED);
    assert_eq!(turned.as_of(Timestamp(ANSWERED + 1)), None);
}

#[test]
fn a_content_holds_the_item_unless_it_is_known_to_match() {
    let latest = latest_with(contents("acceptance", vec![]));
    let acceptance = &latest.record.contents().acceptance;
    for fact in [
        ContentFact::Matches,
        ContentFact::Differs,
        ContentFact::Missing,
        ContentFact::Unknown,
    ] {
        let mut product = Product::default();
        let matches = seen(ContentFact::Matches, ASKED, ANSWERED);
        product
            .contents
            .insert("contents/decision.md".to_owned(), matches);
        let there = seen(fact, ASKED, ANSWERED);
        product
            .contents
            .insert("contents/acceptance.md".to_owned(), there);
        let found = assess(&latest, &a_known_holder(), &product);
        assert_eq!(found.contents, [matches, there], "in their order");
        let expected = match fact {
            ContentFact::Matches => vec![],
            _ => vec![Hold::Content(acceptance.clone(), fact)],
        };
        assert_eq!(found.holds, expected);
    }
}

// ─── The holder ──────────────────────────────────────────────────────────────

/// One change to the recorded answer about the project.
fn holder_of(owner: &str, ono: &OnoFacts) -> Observed<Holder> {
    let mut contents = contents("acceptance", vec![]);
    contents.owner = owner.to_owned().try_into().unwrap();
    let found = assess(&latest_with(contents), ono, &Product::default());
    let is_known = matches!(found.holder.fact, Holder::Session(_));
    assert_eq!(!found.holds.contains(&Hold::Holder), is_known);
    found.holder
}

fn named(change: impl FnOnce(&mut Value)) -> OnoFacts {
    let mut ono = a_known_holder();
    change(&mut ono.project.as_mut().unwrap().content);
    ono
}

fn session_b() -> Holder {
    Holder::Session("h:session-b".try_into().unwrap())
}

#[test]
fn whoever_the_project_names_is_the_holder_if_it_lives() {
    let gone = Holder::Unknown(WhyNoHolder::Gone);
    let unreadable = Holder::Unknown(WhyNoHolder::Unreadable);
    let another = Holder::Unknown(WhyNoHolder::AboutAnother);
    let about = |change: fn(&mut Value)| {
        let mut ono = a_known_holder();
        change(&mut ono.holder.as_mut().unwrap().content);
        ono
    };
    let cases = [
        (a_known_holder(), session_b()),
        (
            about(|c| c["agent"]["status"] = json!("starting")),
            session_b(),
        ),
        (
            about(|c| c["agent"]["status"] = json!("working")),
            session_b(),
        ),
        (
            about(|c| c["agent"]["status"] = json!("input_required")),
            session_b(),
        ),
        (
            about(|c| c["agent"]["status"] = json!("unavailable")),
            gone.clone(),
        ),
        (
            about(|c| c["agent"]["status"] = json!("archived")),
            gone.clone(),
        ),
        (
            about(|c| c["agent"]["status"] = json!("other")),
            unreadable.clone(),
        ),
        (
            about(|c| c["agent"]["id"] = json!("h:session-a")),
            another.clone(),
        ),
        (
            about(|c| *c = json!({ "error": { "code": "unknownAgent" } })),
            gone.clone(),
        ),
        (
            about(|c| *c = json!({ "error": { "code": "other" } })),
            unreadable.clone(),
        ),
        (
            named(|c| {
                c["project"]["roleBindings"]["lead"] =
                    json!({ "id": "session-b", "sessionId": "session-b" })
            }),
            gone,
        ),
        (
            named(|c| c["project"]["roleBindings"] = json!({})),
            Holder::Vacant,
        ),
        (
            named(|c| {
                c["project"]["roleBindings"] = json!({});
                c["project"]["workerRoles"] = json!({});
            }),
            Holder::Unknown(WhyNoHolder::NoSuchRole),
        ),
        (
            named(|c| c["project"]["id"] = json!("project-other")),
            another,
        ),
        (
            named(|c| *c = json!({ "error": { "code": "not_found" } })),
            Holder::Unknown(WhyNoHolder::NoSuchProject),
        ),
        (
            named(|c| *c = json!({ "error": { "code": "other" } })),
            unreadable.clone(),
        ),
        (
            named(|c| *c = json!({ "project": { "id": "project-example" } })),
            unreadable,
        ),
    ];
    for (ono, expected) in cases {
        let found = holder_of("lead", &ono);
        assert_eq!(
            found,
            seen(expected, ASKED, ANSWERED),
            "the span is of the first"
        );
    }
}

/// ono takes the role from one that has ended, so one answer is enough.
#[test]
fn the_orchestrator_is_known_by_the_answer_about_the_project() {
    let mut ono = named(|c| {
        c["project"]["orchestrator"] = c["project"]["roleBindings"]["lead"].clone();
    });
    ono.holder = None;
    let holder = holder_of("orchestrator", &ono);
    assert_eq!(holder, seen(session_b(), ASKED, ANSWERED));
    let holder = holder_of("orchestrator", &a_known_holder());
    assert_eq!(holder, seen(Holder::Vacant, ASKED, ANSWERED));
}

/// The session can have ended between the two.
#[test]
fn that_the_holder_lives_is_asked_for_when_its_name_is_there() {
    let mut ono = a_known_holder();
    let unknown = seen(Holder::Unknown(WhyNoHolder::Unread), ASKED, ANSWERED);
    for (asked_at, answered_at, is_known) in [
        (ANSWERED - 1, ANSWERED + 1, false),
        (ANSWERED, ANSWERED, true),
        (ANSWERED + 2, ANSWERED + 1, false),
    ] {
        let reply = ono.holder.as_mut().unwrap();
        reply.asked_at = Timestamp(asked_at);
        reply.answered_at = Timestamp(answered_at);
        let found = holder_of("lead", &ono);
        let known = seen(session_b(), ASKED, ANSWERED);
        assert_eq!(found, if is_known { known } else { unknown.clone() });
    }
    ono.holder = None;
    assert_eq!(holder_of("lead", &ono), unknown);
}
