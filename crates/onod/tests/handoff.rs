//! `status` and `pending`, as onod answers them: who may read, and what it asks a worker that a
//! test plays. `examples/handoff_reads.rs` replays the rules, and `crates/ono/tests/cloud.rs`
//! has the real worker.
#[path = "common/adapters.rs"]
mod adapters;
mod common;
#[path = "common/machine.rs"]
mod machine;
#[path = "common/records.rs"]
mod records;
#[path = "common/rex_server.rs"]
mod rex_server;
use adapters::{APPROVED_AT, Setup, answering, saying};
use common::*;
use machine::*;
use ono_handoff::{
    names::{ProjectId, Scope, Timestamp},
    store::Store,
};
use ono_harnesses::event::{Assignment, Harness, Role};
use onod::{
    caller::{Caller, Refusal, Roots},
    config::{self, Config},
    daemon::WorkerClock,
    handoff::{
        self, HeldBy, ListedState, Offer, Ono, Pending, PromptState, Refused, Standing, Status,
        TextState, Unanswered, Untold, Wanted, WorkState, adapter::Limits,
    },
    ipc::{self, Receiver, Request, Response},
    names::Names,
    process::ProcessIdentity,
    worker::read_message,
};
use records::{OTHER, PROJECT, Repository, SCOPE, offer, prompt, text};
#[path = "common/served.rs"]
mod served;
use serde::Deserialize;
use serde_json::{Value, json};
use served::Served;
use std::{
    collections::VecDeque,
    fs,
    io::ErrorKind,
    os::unix::net::UnixStream,
    path::PathBuf,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::Message;

fn id(project: &str) -> ProjectId {
    ProjectId::try_from(project).unwrap()
}
fn scope() -> Scope {
    Scope::try_from(SCOPE).unwrap()
}
fn assigned(project: Option<&str>) -> Assignment {
    Assignment {
        role: Role::Worker,
        project_id: project.map(str::to_owned),
        project_name: None,
        instructions: String::new(),
        revision: 1,
    }
}
/// The process that has started this test, as the agent of a tab has started `ono mcp`.
fn parent() -> ProcessIdentity {
    ProcessIdentity::of(std::os::unix::process::parent_id()).unwrap()
}
fn me() -> Caller {
    Caller::of(ProcessIdentity::of(std::process::id()).unwrap())
}

// ─── Who may read ────────────────────────────────────────────────────────────

#[test]
fn any_agent_of_a_project_may_read_and_its_assignment_says_which_project() {
    for harness in [Harness::Claude, Harness::Codex, Harness::Agy, Harness::Pi] {
        let mut host = Host::new(harness);
        let roots = Roots::from([("s".into(), parent())]);
        let whose = |host: &Host| {
            handoff::whose(&host.log, &roots, &me()).map(|(session, project)| {
                assert_eq!(session, "s");
                project
            })
        };
        assert_eq!(whose(&host), Err(Refused::NoProject), "no assignment");
        host.log.assign("s", assigned(None)).unwrap();
        assert_eq!(whose(&host), Err(Refused::NoProject));
        host.log.assign("s", assigned(Some(PROJECT))).unwrap();
        assert_eq!(whose(&host), Ok(id(PROJECT)));
        host.log.assign("s", assigned(Some(OTHER))).unwrap();
        assert_eq!(whose(&host), Ok(id(OTHER)));

        let no_roots = Roots::new();
        let nobody = handoff::whose(&host.log, &no_roots, &me());
        assert_eq!(nobody, Err(Refused::Caller(Refusal::NoTab)));
        let gone = handoff::whose(&host.log, &roots, &Caller::default());
        assert_eq!(gone, Err(Refused::Caller(Refusal::Unidentified)));
    }
}

#[test]
fn an_agent_that_nobody_adopted_is_in_no_project() {
    let mut host = Host::with_agent(Harness::Claude, Some(parent()));
    host.log.assign("s", assigned(Some(PROJECT))).unwrap();
    let roots = Roots::from([("s".into(), parent())]);
    let whose = |host: &Host| handoff::whose(&host.log, &roots, &me()).map(|(_, project)| project);
    assert_eq!(whose(&host), Err(Refused::NotAdopted));
    host.log.adopt("s", Names::adopted(None, None)).unwrap();
    // Only the worker says where it is from now on.
    assert_eq!(whose(&host), Err(Refused::NoProject));
    host.log.assign("s", assigned(Some(PROJECT))).unwrap();
    assert_eq!(whose(&host), Ok(id(PROJECT)));
}

// ─── Where the records are ───────────────────────────────────────────────────

#[test]
fn a_project_without_a_store_of_its_own_gets_no_other_and_none_is_made() {
    let dir = Directory::create();
    let repository = Repository::new(&dir.0.join("records.git"));
    let name_store = |path: &std::path::Path| {
        let (mut config, revision) = Config::edit(&dir.0).unwrap();
        config.handoffs.insert(id(PROJECT), path.to_owned());
        revision.save(&config).unwrap();
    };
    name_store(repository.path());
    assert!(handoff::open(&dir.0, &id(PROJECT)).is_ok());
    let without = handoff::open(&dir.0, &id(OTHER)).unwrap_err();
    assert_eq!(without, Untold::NoStore(id(OTHER)));
    assert!(without.to_string().contains("config.json"), "{without}");

    let missing = dir.0.join("missing.git");
    // It leads to the store from here, and onod can run anywhere.
    let here = std::env::current_dir().unwrap();
    let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
    let whole = repository.path().canonicalize().unwrap();
    let relative = up.join(whole.strip_prefix("/").unwrap());
    assert!(relative.is_dir());
    for path in [&missing, &relative] {
        name_store(path);
        let refused = handoff::open(&dir.0, &id(PROJECT)).unwrap_err();
        assert!(matches!(refused, Untold::Store(_)), "{refused:?}");
    }
    assert!(!missing.exists());
    for broken in ["{", r#"{"handoffs":{"":"/x"}}"#, r#"{"handoffs":null}"#] {
        fs::write(config::file(&dir.0), broken).unwrap();
        let refused = handoff::open(&dir.0, &id(PROJECT)).unwrap_err();
        assert!(
            matches!(refused, Untold::Config(_)),
            "{broken}: {refused:?}"
        );
    }
}

/// An onod from before the key refuses a file with it.
#[test]
fn a_config_has_the_key_only_if_a_person_wrote_it() {
    let text = serde_json::to_string(&Config::default()).unwrap();
    assert!(!text.contains("handoffs"), "{text}");
}

// ─── What ono is asked ───────────────────────────────────────────────────────

/// Gives these answers in turn, and then no more.
struct Script {
    clock: u64,
    asked: Vec<Vec<Wanted>>,
    answers: VecDeque<Result<Vec<Value>, Unanswered>>,
}
impl Script {
    fn new(answers: Vec<Result<Vec<Value>, Unanswered>>) -> Self {
        Self {
            clock: 0,
            asked: vec![],
            answers: answers.into(),
        }
    }
}
impl Ono for Script {
    fn now(&mut self) -> Timestamp {
        self.clock += 1;
        Timestamp(self.clock)
    }
    fn look_up(&mut self, wanted: Vec<Wanted>) -> Result<Vec<Value>, Unanswered> {
        self.asked.push(wanted);
        let none = || Err(Unanswered::Because("nobody is there".into()));
        self.answers.pop_front().unwrap_or_else(none)
    }
}
fn project() -> Value {
    json!({"revision": 1, "project": {
        "id": PROJECT, "orchestrator": {"id": "mac:boss", "host": "mac"},
        "roleBindings": {}, "workerRoles": {},
    }})
}
fn submission(state: &str) -> Value {
    json!({"submission": {
        "agentId": "mac:s", "requestId": "prompt-1", "delivery": "queue", "state": state,
    }})
}
fn stored() -> (Directory, Repository) {
    let dir = Directory::create();
    let repository = Repository::new(&dir.0.join("records.git"));
    let named = text(&format!("ono-offer:{}", offer(1)), offer(1));
    repository
        .publish(&id(PROJECT), 1, vec![named], Some("mac:s"))
        .unwrap();
    (dir, repository)
}
/// Without an adapter.
fn status(repository: &Repository, ono: &mut Script) -> Result<Status, Untold> {
    let dir = Directory::create();
    status_with(&Setup::new(&dir.0), repository, ono)
}
fn status_with(setup: &Setup, repository: &Repository, ono: &mut Script) -> Result<Status, Untold> {
    let project = id(PROJECT);
    let mut adapter = setup.asking(&project);
    let store = repository.store();
    handoff::status(&store, &project, &scope(), vec![], ono, &mut adapter)
}
fn pending_with(setup: &Setup, repository: &Repository) -> Pending {
    let project = id(PROJECT);
    let mut adapter = setup.asking(&project);
    let mut ono = Script::new(vec![]);
    let pending = handoff::pending(
        &repository.store(),
        &project,
        vec![],
        &mut ono,
        &mut adapter,
    );
    assert!(ono.asked.is_empty(), "a list needs nothing of ono");
    pending.unwrap()
}

#[test]
fn what_only_the_project_knows_is_unknown_and_holds_the_task() {
    let (_dir, repository) = stored();
    let mut ono = Script::new(vec![Ok(vec![project()]), Ok(vec![submission("completed")])]);
    let status = status(&repository, &mut ono).unwrap();
    assert_eq!((status.state, status.verified), (Standing::Held, false));
    let record = status.record.unwrap();
    assert_eq!(record.holder.session.unwrap().as_str(), "mac:boss");
    assert!(
        record
            .texts
            .iter()
            .all(|text| text.state == TextState::Unknown)
    );
    let [start] = &record.starts[..] else {
        panic!("{:?}", record.starts);
    };
    // The end of a turn is not the end of the work, and says nothing of a beginning either.
    let prompt = start.prompt.as_ref().unwrap();
    assert_eq!(prompt.state, PromptState::TurnEnded);
    assert_eq!(start.work.state, WorkState::Unknown);
    let id = start.id.clone();
    assert!(
        record.holds.contains(&HeldBy::Start { id }),
        "{:?}",
        record.holds
    );
    assert!(matches!(&start.offer, Offer::Named { digest, .. } if *digest == offer(1)));
    let texts = record
        .holds
        .iter()
        .filter(|hold| matches!(hold, HeldBy::Text { .. }));
    assert_eq!(texts.count(), 4, "{:?}", record.holds);
    assert!(
        status
            .notes
            .iter()
            .any(|note| note.starts_with("Not verified"))
    );
    assert!(
        status
            .notes
            .iter()
            .any(|note| note.contains("no person has set an adapter"))
    );
    assert_eq!(status.adapter, None);
    let why = start.work.why.as_deref().unwrap();
    assert!(why.contains("ono handoff adapter set"), "{why}");
}

// ─── What the project says ───────────────────────────────────────────────────

/// A task that no offer holds, and whose one start is a prompt that an agent took.
fn taken() -> (Directory, Repository, Setup) {
    let dir = Directory::create();
    let repository = Repository::new(&dir.0.join("records.git"));
    repository
        .publish(&id(PROJECT), 1, vec![], Some("mac:s"))
        .unwrap();
    let setup = Setup::new(&dir.0);
    (dir, repository, setup)
}
fn completed() -> Script {
    Script::new(vec![Ok(vec![project()]), Ok(vec![submission("completed")])])
}

/// RFD 0016, section 10. The one start is cleared by an answer about it, and by nothing else.
#[test]
fn a_task_is_held_until_the_project_has_answered_about_every_text_and_start() {
    let (_dir, repository, setup) = taken();
    let in_part = r#"[{"matched_in_part":{"by":["key"],"unproved":["number"]}}]"#;
    let clear = [
        (r#"["started"]"#, WorkState::Begun, None),
        (r#"["not_started"]"#, WorkState::NeverBegun, None),
        ("[]", WorkState::Unknown, Some("has no evidence")),
        (
            in_part,
            WorkState::Unknown,
            Some("agrees in key. Not proved: number"),
        ),
    ];
    let held = [
        (r#""unknown""#, Some("cannot tell")),
        (r#"["started","not_started"]"#, Some("evidence for both")),
        (r#"["no_evidence"]"#, Some("does not know")),
    ];
    let clear = clear.map(|(said, state, why)| (said, state, why, true));
    let held = held.map(|(said, why)| (said, WorkState::Unknown, why, false));
    for (said, state, why, is_clear) in clear.into_iter().chain(held) {
        let sha256 = setup.set(&id(PROJECT), &saying(r#""matches""#, said, r#""open""#));
        let found = status_with(&setup, &repository, &mut completed()).unwrap();
        let record = found.record.unwrap();
        let start = &record.starts[0];
        assert_eq!(start.work.state, state, "{said}");
        match (why, &start.work.why) {
            (None, None) => {}
            (Some(part), Some(why)) => assert!(why.contains(part), "{said}: {why}"),
            other => panic!("{said}: {other:?}"),
        }
        let id = start.id.clone();
        let (standing, holds) = match is_clear {
            true => (Standing::NothingHolds, vec![]),
            false => (Standing::Held, vec![HeldBy::Start { id }]),
        };
        assert_eq!((found.state, record.holds), (standing, holds), "{said}");
        let adapter = found.adapter.unwrap();
        assert_eq!((adapter.sha256, adapter.approved_at), (sha256, APPROVED_AT));
        for text in &record.texts {
            assert_eq!(text.state, TextState::Matches);
            assert!(
                text.seen
                    .is_some_and(|seen| seen.asked_at <= seen.answered_at)
            );
        }
    }
    for (said, state, why) in [
        ("differs", TextState::Differs, None),
        ("missing", TextState::Missing, None),
        ("unknown", TextState::Unknown, Some("cannot tell")),
    ] {
        setup.set(
            &id(PROJECT),
            &saying(&format!("\"{said}\""), "[]", r#""open""#),
        );
        let found = status_with(&setup, &repository, &mut completed()).unwrap();
        let record = found.record.unwrap();
        assert_eq!(found.state, Standing::Held);
        assert_eq!(record.holds.len(), 3, "{:?}", record.holds);
        for text in record.texts {
            assert_eq!(text.state, state);
            let is_told = text
                .why
                .is_some_and(|told| told.contains(why.unwrap_or("?")));
            assert_eq!(is_told, why.is_some(), "{said}");
        }
    }
}

/// The adapter fails at the question about the start, or at the one before it.
#[test]
fn a_run_that_breaks_off_holds_what_it_did_not_answer_and_says_why() {
    let (_dir, repository, setup) = taken();
    for (body, are_known, reason) in [
        (
            "case $ask in content) say '\"matches\"';; *) exit;; esac",
            true,
            "ended without an answer",
        ),
        ("exit", false, "ended without an answer"),
        (
            "case $ask in content) say '\"matches\"';; *) id=old; say '[]';; esac",
            true,
            "no answer to this question",
        ),
    ] {
        setup.set(&id(PROJECT), &answering(body));
        let mut ono = completed();
        let found = status_with(&setup, &repository, &mut ono).unwrap();
        let record = found.record.unwrap();
        let known = record
            .texts
            .iter()
            .filter(|text| text.state == TextState::Matches);
        assert_eq!(known.count(), if are_known { 3 } else { 0 });
        let start = &record.starts[0];
        assert_eq!(
            (start.work.state, start.work.seen),
            (WorkState::Unknown, None)
        );
        let id = start.id.clone();
        assert!(record.holds.contains(&HeldBy::Start { id }));
        assert!(start.work.why.as_ref().unwrap().contains(reason));
        let note = found.notes.iter().find(|note| note.contains(reason));
        assert!(!note.unwrap().contains("asked any more"), "{note:?}");
        // What ono knows is told all the same.
        assert_eq!(ono.asked.len(), 2);
        assert!(record.holder.session.is_some() && found.adapter.is_some());
    }
}

/// The project knows nothing of the inbox, and is asked about no text twice.
#[test]
fn the_project_is_asked_once_for_each_text_and_never_for_an_offer() {
    let (dir, repository) = stored();
    let setup = Setup::new(&dir.0);
    let log = dir.0.join("asked");
    let twice = text("notes/evidence.md", offer(9));
    repository
        .publish(&id(PROJECT), 2, vec![twice], None)
        .unwrap();
    let body = format!(
        "echo \"$line\" >> '{}'; case $ask in content) say '\"matches\"';; *) say '[]';; esac",
        log.display()
    );
    setup.set(&id(PROJECT), &answering(&body));
    let found = status_with(&setup, &repository, &mut completed()).unwrap();
    let asked = fs::read_to_string(log).unwrap();
    let asked: Vec<Value> = asked
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let locators: Vec<_> = asked
        .iter()
        .filter_map(|question| question["content"]["locator"].as_str())
        .collect();
    assert_eq!(
        locators,
        [
            "notes/decision.md",
            "notes/acceptance.md",
            "notes/evidence.md"
        ]
    );
    assert_eq!(asked.len(), 4);
    let mut ids: Vec<_> = asked.iter().map(|asked| asked["id"].to_string()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4, "each has its own");
    // The adapter learns nothing of whoever calls.
    let keys = |question: &Value| -> Vec<String> {
        let mut keys: Vec<_> = question.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&asked[0]), ["ask", "content", "id", "task"]);
    assert_eq!(keys(&asked[3]), ["ask", "id", "start", "task"]);
    let texts = found.record.unwrap().texts;
    let twice = texts
        .iter()
        .filter(|text| text.locator.as_str() == "notes/evidence.md");
    assert!(twice.clone().count() == 2 && twice.into_iter().all(|t| t.state == TextState::Matches));
}

fn turn(state: &str, delivery: &str) -> Value {
    json!({"submission": {
        "agentId": "mac:s", "requestId": "prompt-1", "delivery": delivery, "state": state,
        "error": {"code": "unconfirmed", "message": "words"},
    }})
}

/// ono is asked whether a session has ended only if that can clear something.
#[test]
fn a_proved_turn_that_nobody_confirmed_is_cleared_by_the_end_of_its_session() {
    let (_dir, repository, setup) = taken();
    let agent = |status: &str| json!({"agent": {"id": "mac:s", "status": status}});
    let of_s = [Wanted::AgentsGet {
        agent_id: "mac:s".try_into().unwrap(),
    }];
    for (said, delivery, status, is_asked, is_clear) in [
        (r#"["started"]"#, "turn", "unavailable", true, true),
        (r#"["started"]"#, "turn", "idle", true, false),
        (r#"["started"]"#, "turn", "archived", true, false),
        (r#"["started"]"#, "queue", "unavailable", false, false),
        ("[]", "turn", "unavailable", false, false),
        (r#""unknown""#, "turn", "unavailable", false, false),
    ] {
        let what = format!("{said} {delivery} {status}");
        setup.set(&id(PROJECT), &saying(r#""matches""#, said, r#""open""#));
        let mut ono = Script::new(vec![
            Ok(vec![project()]),
            Ok(vec![turn("running", delivery)]),
            Ok(vec![agent(status)]),
        ]);
        let found = status_with(&setup, &repository, &mut ono).unwrap();
        assert_eq!(ono.asked.len(), if is_asked { 3 } else { 2 }, "{what}");
        assert!(!is_asked || ono.asked[2] == of_s, "{what}");
        let expected = if is_clear {
            Standing::NothingHolds
        } else {
            Standing::Held
        };
        assert_eq!(found.state, expected, "{what}");
        // What became of the prompt stays unknown.
        let start = found.record.unwrap().starts.remove(0);
        assert_eq!(start.prompt.unwrap().state, PromptState::Unknown);
    }
    // No answer is no end.
    setup.set(
        &id(PROJECT),
        &saying(r#""matches""#, r#"["started"]"#, r#""open""#),
    );
    let answers = vec![Ok(vec![project()]), Ok(vec![turn("running", "turn")])];
    let found = status_with(&setup, &repository, &mut Script::new(answers)).unwrap();
    assert_eq!(found.state, Standing::Held);
    assert!(
        found
            .notes
            .iter()
            .any(|note| note.contains("nobody is there"))
    );
}

#[test]
fn a_task_leaves_the_list_only_once_the_project_says_that_it_is_over() {
    let (_dir, repository, setup) = taken();
    let without = pending_with(&setup, &repository);
    assert_eq!(without.tasks[0].state, ListedState::Unknown);
    assert_eq!(without.adapter, None);
    for (body, state, why) in [
        ("say '\"over\"'", None, None),
        ("say '\"open\"'", Some(ListedState::Open), None),
        (
            "say '\"unknown\"'",
            Some(ListedState::Unknown),
            Some("cannot tell"),
        ),
        (
            "say '\"finished\"'",
            Some(ListedState::Unknown),
            Some("a form that ono does not know"),
        ),
        (
            "id=0; say '\"over\"'",
            Some(ListedState::Unknown),
            Some("no answer to this question"),
        ),
        (
            "exit",
            Some(ListedState::Unknown),
            Some("ended without an answer"),
        ),
    ] {
        let sha256 = setup.set(&id(PROJECT), &answering(body));
        let found = pending_with(&setup, &repository);
        assert_eq!(found.adapter.unwrap().sha256, sha256, "{body}");
        let tasks = found.tasks;
        assert_eq!(tasks.first().map(|task| task.state), state, "{body}");
        let told = tasks.first().and_then(|task| task.why.as_deref());
        match (why, told) {
            (None, None) => {}
            (Some(part), Some(told)) => assert!(told.contains(part), "{body}: {told}"),
            other => panic!("{body}: {other:?}"),
        }
    }
    // Its history is not sound, and the project's word does not mend that.
    setup.set(&id(PROJECT), &answering("say '\"over\"'"));
    let tip = repository
        .store()
        .read(&records::task(&id(PROJECT)), &[], Timestamp(1))
        .unwrap()
        .tip;
    repository.hide(&tip.position, true).unwrap();
    let found = pending_with(&setup, &repository);
    assert_eq!(found.tasks[0].state, ListedState::Held);
    assert_eq!(found.adapter, None, "nobody was asked");
}

#[test]
fn an_answer_that_breaks_off_leaves_the_rest_unknown_and_says_why() {
    let (_dir, repository) = stored();
    let away = || Err(Unanswered::Because("the connection broke".into()));
    for (answers, knows_the_holder) in [
        (vec![Ok(vec![project()]), away()], true),
        (vec![away()], false),
    ] {
        let status = status(&repository, &mut Script::new(answers)).unwrap();
        let record = status.record.unwrap();
        assert_eq!(record.holder.session.is_some(), knows_the_holder);
        let prompt = record.starts[0].prompt.as_ref().unwrap();
        assert_eq!((prompt.state, prompt.seen), (PromptState::Unknown, None));
        assert!(
            status
                .notes
                .iter()
                .any(|note| note.contains("the connection broke"))
        );
    }
    // Too few answers could be about anything.
    let mut short = Script::new(vec![Ok(vec![project()]), Ok(vec![])]);
    let status = status(&repository, &mut short).unwrap();
    let prompt = status.record.unwrap().starts.remove(0).prompt.unwrap();
    assert_eq!(prompt.state, PromptState::Unknown);
}

/// The worker takes a hundred at once, and hangs up on the whole host if there are more.
#[test]
fn a_record_with_many_starts_is_asked_about_in_parts() {
    let dir = Directory::create();
    let repository = Repository::new(&dir.0.join("records.git"));
    let starts = (1..=250).map(|number| prompt(1, number, "mac:s")).collect();
    repository
        .publish_with(&id(PROJECT), 1, vec![], starts)
        .unwrap();
    let answers = |numbers: std::ops::RangeInclusive<u32>| -> Vec<Value> {
        let answer = |number| {
            let mut answer = submission("completed");
            answer["submission"]["requestId"] = json!(format!("prompt-{number}"));
            answer
        };
        numbers.map(answer).collect()
    };
    let states = |status: Status| -> Vec<PromptState> {
        let starts = status.record.unwrap().starts.into_iter();
        starts.map(|start| start.prompt.unwrap().state).collect()
    };

    let (first, second, third) = (answers(1..=100), answers(101..=200), answers(201..=250));
    let mut ono = Script::new(vec![
        Ok(vec![project()]),
        Ok(first.clone()),
        Ok(second),
        Ok(third),
    ]);
    let all = states(status(&repository, &mut ono).unwrap());
    let sizes: Vec<_> = ono.asked.iter().map(Vec::len).collect();
    assert_eq!(sizes, [1, 100, 100, 50]);
    assert_eq!(all, [PromptState::TurnEnded; 250]);

    // What was answered before the connection broke stays known, and no more is asked.
    let broke = Err(Unanswered::Because("the connection broke".into()));
    let mut ono = Script::new(vec![Ok(vec![project()]), Ok(first.clone()), broke]);
    let part = status(&repository, &mut ono).unwrap();
    assert!(part.notes.iter().any(|note| note.contains("broke")));
    let part = states(part);
    assert_eq!(part[..100], [PromptState::TurnEnded; 100]);
    assert_eq!(part[100..], [PromptState::Unknown; 150]);
    assert_eq!(ono.asked.len(), 3);

    let mut ono = Script::new(vec![Ok(vec![project()]), Ok(first), Err(Unanswered::Moved)]);
    let moved = status(&repository, &mut ono).unwrap_err();
    assert_eq!(moved, Untold::Refused(Refused::Moved));
}

/// ono goes on naming a session that has ended.
#[test]
fn the_holder_of_a_role_of_the_projects_own_is_asked_about_too() {
    let (_dir, repository) = stored();
    let mut answers = project();
    answers["project"]["orchestrator"] = json!("vacant");
    let mut ono = Script::new(vec![Ok(vec![answers]), Ok(vec![submission("queued")])]);
    let vacant = status(&repository, &mut ono).unwrap().record.unwrap();
    assert_eq!(vacant.holder.session, None);
    assert_eq!(vacant.holder.why.as_deref(), Some("nobody has the role"));
    assert!(vacant.holds.contains(&HeldBy::Holder));
    assert_eq!(ono.asked[0], [Wanted::ProjectsGet]);
    assert!(matches!(
        &ono.asked[1][..],
        [Wanted::AgentsSubmission { .. }]
    ));
}

// ─── onod itself ─────────────────────────────────────────────────────────────

/// What it asks the worker, as it stands on the wire.
#[derive(Debug, Deserialize)]
struct LookUp {
    request: String,
    session: String,
    project: String,
    wanted: Value,
}

impl Served {
    fn status(&self) -> JoinHandle<Response> {
        self.ask(Request::HandoffStatus {
            task: scope(),
            wakes: vec![],
        })
    }
    fn hears(&mut self) -> LookUp {
        Self::next_lookup(|| self.socket.read())
    }
    fn next_lookup(mut read: impl FnMut() -> tungstenite::Result<Message>) -> LookUp {
        loop {
            let message = read_message(&mut read).unwrap();
            let said: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            if said["type"] == "look_up" {
                return serde_json::from_value(said).unwrap();
            }
        }
    }
    fn answers(&mut self, request: &str, answers: &Value) {
        let answer = json!({"type": "look_up_result", "request": request, "answers": answers});
        self.socket.send(Message::text(answer.to_string())).unwrap();
    }
}
fn found(asked: JoinHandle<Response>) -> Status {
    match asked.join().unwrap() {
        Response::HandoffStatus { status } => *status,
        other => panic!("{other:?}"),
    }
}

#[test]
fn onod_asks_the_worker_for_the_agent_that_asks_and_for_no_more_than_the_record_names() {
    let mut served = Served::new(&["lookups"]);
    let asked = served.status();
    // Interrupt the worker's first read while the real lookup is on its way.
    let mut interrupt = true;
    let first = Served::next_lookup(|| {
        if std::mem::take(&mut interrupt) {
            return Err(tungstenite::Error::Io(ErrorKind::Interrupted.into()));
        }
        served.socket.read()
    });
    assert_eq!((&*first.session, &*first.project), ("s", PROJECT));
    assert_eq!(first.wanted, json!([{"tool": "projects_get"}]));
    // An answer to somebody else is not taken for this one.
    served.answers("other", &json!([]));
    served.answers(&first.request, &json!([project()]));
    let second = served.hears();
    let wanted =
        json!([{"tool": "agents_submission", "agentId": "mac:s", "submissionId": "prompt-1"}]);
    assert_eq!(second.wanted, wanted);
    served.answers(&second.request, &json!([submission("running")]));
    let record = found(asked).record.unwrap();
    let prompt = record.starts[0].prompt.as_ref().unwrap();
    assert_eq!(prompt.state, PromptState::Taken);
    assert!(prompt.seen.is_some());

    let wakes = vec![];
    match served
        .ask(Request::HandoffPending { wakes })
        .join()
        .unwrap()
    {
        Response::HandoffPending { pending } => {
            assert_eq!(pending.tasks.len(), 1);
            assert_eq!(pending.tasks[0].state, ListedState::Unknown);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_session_that_the_worker_has_elsewhere_is_told_nothing() {
    let mut served = Served::new(&["lookups"]);
    let asked = served.status();
    let question = served.hears();
    served.answers(&question.request, &Value::Null);
    match asked.join().unwrap() {
        Response::Error { message } => assert_eq!(message, Refused::Moved.to_string()),
        other => panic!("{other:?}"),
    }
}

/// It would close the connection of the whole host over a message that it does not know.
#[test]
fn an_older_worker_is_asked_nothing_and_a_lost_one_leaves_its_part_unknown() {
    let served = Served::new(&["names", "reports", "settle", "restart"]);
    let status = found(served.status());
    let notes = status.notes.join(" ");
    assert!(notes.contains("too old"), "{notes}");
    assert_eq!(status.record.unwrap().holder.session, None);

    let mut served = Served::new(&["lookups"]);
    let asked = served.status();
    served.hears();
    served
        .socket
        .get_ref()
        .shutdown(std::net::Shutdown::Both)
        .unwrap();
    let status = found(asked);
    let notes = status.notes.join(" ");
    assert!(notes.contains("connection to the worker broke"), "{notes}");
    assert_eq!(status.state, Standing::Held);
}

/// The answer has to be there before a harness gives up, and to say what is missing.
#[test]
fn a_worker_that_does_not_answer_keeps_a_call_no_longer_than_its_limit() {
    let limits = Limits {
        with_ono: Duration::from_millis(1_500),
        ..Limits::USUAL
    };
    let clock = WorkerClock::paused();
    let mut served = Served::timed(&["lookups"], limits, clock.clone());
    let asked = served.status();
    let first = served.hears();
    clock.advance_ms(1_499);
    served.answers(&first.request, &json!([project()]));
    let second = served.hears();
    assert_ne!(first.request, second.request);
    assert_eq!(second.wanted[0]["tool"], "agents_submission");
    // The second question gets only the remainder, not another 1.5 or 10 seconds.
    assert!(!asked.is_finished());
    clock.advance_ms(1);
    let (send, receive) = std::sync::mpsc::channel();
    thread::spawn(move || send.send(found(asked)).unwrap());
    let status = receive
        .recv_timeout(LIMIT)
        .expect("still waiting after the call deadline");
    let notes = status.notes.join(" ");
    assert!(notes.contains("in time"), "{notes}");
    let prompt = status.record.unwrap().starts[0].prompt.clone().unwrap();
    assert_eq!((prompt.state, prompt.seen), (PromptState::Unknown, None));
    assert_eq!(status.state, Standing::Held);
}

#[test]
fn an_inbox_call_gets_its_budget_even_after_the_worker_clock_advances() {
    let clock = WorkerClock::paused();
    // Advance before connecting so the worker still has its full greeting window.
    clock.advance_ms(120_000);
    let limits = Limits {
        with_ono: Duration::from_millis(1_500),
        ..Limits::USUAL
    };
    let mut served = Served::timed(&["inbox"], limits, clock.clone());
    let asked = served.ask(Request::Inbox {
        read: handoff::inbox::Read::Task { task: scope() },
    });
    // A deadline taken from the system clock would already be in the past.
    let deadline = Instant::now() + LIMIT;
    while !asked.is_finished() && Instant::now() < deadline {
        let message = match read_message(|| served.socket.read()) {
            Ok(message) => message,
            Err(_) if asked.is_finished() => break,
            Err(error) => panic!("{error}"),
        };
        let wire: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        if wire["type"] == "inbox" {
            clock.advance_ms(1_500);
            break;
        }
    }
    let (send, receive) = std::sync::mpsc::channel();
    thread::spawn(move || send.send(asked.join().unwrap()).unwrap());
    let result = receive.recv_timeout(LIMIT).unwrap();
    assert!(
        matches!(&result, Response::Error { message } if message.contains("did not answer in time")),
        "{result:?}"
    );
}

/// The project has less time if the call began long before it is asked.
#[test]
fn an_adapter_that_does_not_answer_keeps_a_call_no_longer_than_its_limit() {
    let long = Duration::from_secs(60);
    let limits = Limits {
        question: long,
        call: long,
        with_ono: Duration::from_millis(1_500),
    };
    let served = Served::with(&["lookups"], limits);
    Setup::new(&served.machine.dir.0).set(&id(PROJECT), "sleep 30");
    let began = Instant::now();
    let status = found(served.status());
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(1_400), "{took:?}");
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert_eq!(status.state, Standing::Held);
}

/// Codex gives up a call after 60 seconds, and any harness can cancel one. The next call must not wait for what nobody will read.
#[test]
fn a_caller_that_hangs_up_leaves_the_adapter_to_the_next_one() {
    let long = Duration::from_secs(60);
    let limits = Limits {
        question: long,
        call: long,
        with_ono: long,
    };
    let mut served = Served::with(&["lookups"], limits);
    let root = served.machine.dir.0.clone();
    let (runs, goes_on) = (root.join("runs"), root.join("goes-on"));
    let answers = saying(r#""matches""#, "[]", r#""over""#);
    let script = format!(
        "echo $$ >> '{}'\nwhile [ ! -e '{}' ]; do sleep 0.02; done\n{answers}",
        runs.display(),
        goes_on.display()
    );
    Setup::new(&root).set(&id(PROJECT), &script);
    let list = |served: &Served| {
        let onod = UnixStream::connect(ipc::socket(&served.machine.state())).unwrap();
        ipc::send(&onod, &Request::HandoffPending { wakes: vec![] }).unwrap();
        onod
    };
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + LIMIT;
        while !is_so() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    let pids = || fs::read_to_string(&runs).unwrap_or_default();
    let is_alive = |pid: &str| {
        let pid: libc::pid_t = pid.parse().unwrap();
        // SAFETY: signal 0 only asks.
        unsafe { libc::kill(pid, 0) == 0 }
    };
    let first = list(&served);
    until("the first one does not run", &|| pids().ends_with('\n'));
    let program = pids().trim().to_owned();
    let second = list(&served);
    thread::sleep(Duration::from_millis(300));
    assert!(is_alive(&program), "nobody has hung up yet");

    // As `ono mcp` does it for a call that is cancelled. The one in the line never has a turn.
    for hangs_up in [second, first] {
        hangs_up.shutdown(std::net::Shutdown::Both).unwrap();
        thread::sleep(Duration::from_millis(300));
    }
    until("its program goes on", &|| !is_alive(&program));
    fs::write(&goes_on, "").unwrap();
    let third = list(&served);
    match Receiver::new(&third).receive().unwrap().unwrap() {
        Response::HandoffPending { pending } => assert_eq!(pending.tasks, []),
        other => panic!("{other:?}"),
    }
    assert_eq!(pids().lines().count(), 2, "one ran for nobody");
    // Nobody asked the worker for them either.
    let asked = served.status();
    let question = served.hears();
    assert_eq!(question.wanted, json!([{"tool": "projects_get"}]));
    served.answers(&question.request, &Value::Null);
    asked.join().unwrap();
}

/// The engine's lock is not held while an adapter runs, and what it says reaches the caller and onod's log.
#[test]
fn hooks_and_others_are_answered_while_an_adapter_hangs() {
    let mut served = Served::new(&["lookups"]);
    let root = &served.machine.dir.0;
    let (began, goes_on) = (root.join("began"), root.join("goes-on"));
    let answers = saying(r#""matches""#, r#"["started"]"#, r#""over""#);
    let script = format!(
        "echo 'it hangs' >&2; echo > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.02; done\n{answers}",
        began.display(),
        goes_on.display()
    );
    let sha256 = Setup::new(root).set(&id(PROJECT), &script);
    let asked = served.status();
    let deadline = Instant::now() + LIMIT;
    while !began.exists() {
        assert!(Instant::now() < deadline, "{}", served.machine.journal());
        thread::sleep(Duration::from_millis(2));
    }
    let hook = served.ask(Request::Hook {
        harness: Harness::Claude,
        event: "Stop".into(),
        payload: "{}".into(),
    });
    let sessions = served.ask(Request::List);
    // Whoever is not answered now never is, since the adapter waits for this test.
    while !(hook.is_finished() && sessions.is_finished()) {
        if Instant::now() >= deadline {
            fs::write(&goes_on, "").unwrap();
            panic!("somebody waits for the adapter");
        }
        thread::sleep(Duration::from_millis(2));
    }
    let (hook, sessions) = (hook.join().unwrap(), sessions.join().unwrap());
    assert!(matches!(
        hook,
        Response::Hook { .. } | Response::Error { .. }
    ));
    assert!(matches!(sessions, Response::Sessions { .. }));
    assert!(!asked.is_finished());

    fs::write(&goes_on, "").unwrap();
    // Only now is the worker asked: the project has answered, and its program has ended.
    let first = served.hears();
    served.answers(&first.request, &json!([project()]));
    let second = served.hears();
    served.answers(&second.request, &json!([submission("completed")]));
    let status = found(asked);
    assert_eq!(status.adapter.unwrap().sha256, sha256);
    assert_eq!(
        status.record.unwrap().starts[0].work.state,
        WorkState::Begun
    );
    let journal = served.machine.journal();
    assert!(journal.contains("it hangs"), "{journal}");

    match served
        .ask(Request::HandoffPending { wakes: vec![] })
        .join()
        .unwrap()
    {
        Response::HandoffPending { pending } => assert_eq!(pending.tasks, []),
        other => panic!("{other:?}"),
    }
}

mod record_checks {
    use super::*;
    use ono_harnesses::{
        handoff::{Sign, Tool, Write},
        inbox::{InboxAnswer, InboxQuery, RecordHead},
    };
    use onod::handoff::records::{Proposal, pending, status};

    struct Replies<'a> {
        answers: VecDeque<InboxAnswer>,
        setup: &'a Setup,
        other_turn: bool,
    }

    impl Ono for Replies<'_> {
        fn now(&mut self) -> Timestamp {
            Timestamp(2)
        }
        fn look_up(&mut self, _: Vec<Wanted>) -> Result<Vec<Value>, Unanswered> {
            Err(Unanswered::Because("offline".into()))
        }
        fn records(&mut self, query: InboxQuery) -> Result<InboxAnswer, String> {
            if let InboxQuery::Task { .. } = query {
                let project = id(PROJECT);
                let mut other = self
                    .setup
                    .asking(&project)
                    .within(Instant::now() + Duration::from_secs(1));
                self.other_turn = other
                    .ask(&ono_handoff::adapter::OfContent {
                        task: &records::task(&project),
                        content: &text("check", offer(2)),
                    })
                    .is_ok();
            }
            Ok(self.answers.pop_front().unwrap())
        }
    }

    fn heads(session: &str, heads: Vec<RecordHead>) -> InboxAnswer {
        InboxAnswer::Heads {
            session: session.into(),
            heads,
        }
    }

    #[test]
    fn losing_membership_or_changing_sessions_on_a_second_look_aborts_the_whole_read() {
        let (dir, repo) = stored();
        let setup = Setup::new(&dir.0);
        let project = id(PROJECT);
        let store = repo.store();
        let moved = Untold::Refused(Refused::Moved);
        for second in [
            InboxAnswer::Refused {
                reason: "moved".into(),
            },
            heads("other", vec![]),
        ] {
            let replies = || Replies {
                answers: [heads("blue", vec![]), second.clone()].into(),
                setup: &setup,
                other_turn: false,
            };
            let mut asking = setup.asking(&project);
            assert_eq!(
                pending(&store, &project, vec![], &mut replies(), &mut asking),
                Err(Untold::Refused(Refused::Moved))
            );
            assert_eq!(
                status(
                    &store,
                    &project,
                    &scope(),
                    vec![],
                    &mut replies(),
                    &mut asking
                )
                .unwrap_err(),
                moved
            );
        }
    }

    #[test]
    fn another_call_can_use_the_adapter_while_status_checks_the_offer() {
        let (dir, repo) = stored();
        let setup = Setup::new(&dir.0);
        let project = id(PROJECT);
        setup.set(&project, &saying(r#""matches""#, "[]", r#""open""#));
        let store = repo.store();
        let history = store.history(&records::task(&project)).unwrap();
        let (tip, op) = history.tip().unwrap();
        let head = RecordHead {
            task: SCOPE.into(),
            owner: "orchestrator".into(),
            revision: 1,
            operation: op.to_string(),
            request: offer(9).to_string(),
            record: tip.record.to_string(),
        };
        let mut replies = Replies {
            answers: [
                heads("blue", vec![head]),
                InboxAnswer::Snapshot { tasks: vec![] },
            ]
            .into(),
            setup: &setup,
            other_turn: false,
        };
        let found = status(
            &store,
            &project,
            &scope(),
            vec![],
            &mut replies,
            &mut setup.asking(&project),
        )
        .unwrap();
        assert!(found.adapter.is_some());
        assert!(replies.other_turn, "offer lookup held the project turn");
    }

    fn record_sign() -> Write {
        Write {
            tool: Tool::Record,
            sign: Sign::Claude {
                tool_use_id: "hand-off".into(),
            },
        }
    }

    fn vouched(served: &Served) -> Request {
        let hook = served
            .ask(Request::Hook {
                harness: Harness::Claude,
                event: "PreToolUse".into(),
                payload:
                    json!({"hook_event_name":"PreToolUse", "tool_name":"mcp__ono_handoff__record",
                "tool_use_id":"hand-off", "session_id":"blue"})
                    .to_string(),
            })
            .join()
            .unwrap();
        assert!(matches!(hook, Response::Hook { .. }), "{hook:?}");
        let next = served
            ._repository
            .store()
            .read(&records::task(&id(PROJECT)), &[], Timestamp(1))
            .unwrap();
        Request::Record {
            sign: record_sign(),
            proposal: Box::new(Proposal {
                task: scope(),
                operation: "record-rain".try_into().unwrap(),
                next: next.record.contents().clone(),
                expected: Some(next.tip),
            }),
        }
    }

    #[test]
    fn unsupported_worker_does_not_spend_the_claude_word() {
        let served = Served::new(&["adopt", "inbox"]);
        let result = served.ask(vouched(&served)).join().unwrap();
        assert!(
            matches!(&result, Response::Error { message } if message.contains("record support")),
            "{result:?}"
        );
        let writer = served
            .machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| e.writer(&me(), record_sign()))
            .unwrap();
        assert!(
            writer.is_ok(),
            "unsupported worker consumed the word: {writer:?}"
        );
    }

    #[test]
    fn both_writes_wait_for_hello_only_until_the_call_deadline_and_keep_the_sign() {
        use ono_handoff::inbox::{Entry, Request as EntryRequest, Write as Action};
        let served = Served::connect(
            None,
            Limits {
                with_ono: Duration::ZERO,
                ..Limits::USUAL
            },
        );
        let record = vouched(&served);
        let entry = Entry::try_from(EntryRequest {
            project: id(PROJECT),
            task: scope(),
            operation: "deliver-rain".try_into().unwrap(),
            text: "done".into(),
            write: Action::Decline {
                head: offer(1),
                challenges: vec![],
            },
        })
        .unwrap();
        let decline = Write {
            tool: Tool::Decline,
            sign: Sign::Claude {
                tool_use_id: "decline".into(),
            },
        };
        let hook = served
            .ask(Request::Hook {
                harness: Harness::Claude,
                event: "PreToolUse".into(),
                payload:
                    json!({"hook_event_name":"PreToolUse", "tool_name":"mcp__ono_handoff__decline",
                "tool_use_id":"decline", "session_id":"blue"})
                    .to_string(),
            })
            .join()
            .unwrap();
        assert!(matches!(hook, Response::Hook { .. }));
        let write = Request::InboxWrite {
            sign: decline.clone(),
            entry: Box::new(entry),
        };
        for (request, sign) in [(record, record_sign()), (write, decline)] {
            let result = served.ask(request).join().unwrap();
            assert!(
                matches!(&result, Response::Error { message } if message.contains("finished connecting")),
                "{result:?}"
            );
            assert!(
                served
                    .machine
                    .daemon
                    .as_ref()
                    .unwrap()
                    .with(|e| e.writer(&me(), sign))
                    .unwrap()
                    .is_ok()
            );
        }
    }

    #[test]
    fn no_project_does_not_spend_the_claude_word() {
        let served = Served::new(&["adopt", "inbox", "records"]);
        let daemon = served.machine.daemon.as_ref().unwrap();
        let request = vouched(&served);
        daemon
            .with(|e| {
                e.assign(
                    "s",
                    Assignment {
                        revision: 2,
                        ..assigned(None)
                    },
                )
            })
            .unwrap();
        let result = served.ask(request).join().unwrap();
        assert!(
            matches!(&result, Response::Error { message } if message.contains("no project")),
            "{result:?}"
        );
        let writer = daemon.with(|e| e.writer(&me(), record_sign())).unwrap();
        assert!(
            writer.is_ok(),
            "reader refusal consumed the word: {writer:?}"
        );
    }
}
