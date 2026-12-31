//! What `status` says once a project has answered. Nobody can ask one yet, so no caller gets that far, and only the texts keep such a
//! task held.
use super::*;

#[path = "../../tests/common/records.rs"]
mod records;
use records::{PROJECT, Repository, offer, prompt, task};

/// When the record is read. ono is asked at 20, and the project at 30 unless it says something else.
const READ_AT: Timestamp = Timestamp(10);

fn at<T>(asked_at: u64, fact: T) -> Observed<T> {
    Observed {
        fact,
        asked_at: Timestamp(asked_at),
        answered_at: Timestamp(asked_at),
    }
}

/// Every text is what it was, and this is its evidence on each start.
struct Asked(Vec<Observed<ActionFact>>);
impl ProductFacts for Asked {
    fn content(&self, _: &Task, _: &ContentRef) -> Observed<ContentFact> {
        at(30, ContentFact::Matches)
    }
    fn start(&self, _: &Task, _: &Start) -> Vec<Observed<ActionFact>> {
        self.0.clone()
    }
    fn work(&self, _: &Record) -> Observed<WorkFact> {
        at(30, WorkFact::Open)
    }
}

fn reply(content: Value) -> Reply {
    Reply {
        asked_at: Timestamp(20),
        answered_at: Timestamp(20),
        content,
    }
}

/// Of a task with one start, whose prompt an agent took.
fn status(store: &impl Store, evidence: Vec<Observed<ActionFact>>) -> Status {
    let project = ProjectId::try_from(PROJECT).unwrap();
    let whole = store.read_through(&task(&project), &[], READ_AT).unwrap();
    let submission = serde_json::json!({"submission": {
        "agentId": "mac:s", "requestId": "prompt-1", "delivery": "queue", "state": "completed",
    }});
    let about = AboutPrompt {
        reply: reply(submission),
        session: None,
        busy: Busy::Unknown,
    };
    let facts = OnoFacts {
        project: Some(reply(serde_json::json!({"revision": 1, "project": {
            "id": PROJECT, "orchestrator": {"id": "mac:boss", "host": "mac"},
            "roleBindings": {}, "workerRoles": {},
        }}))),
        holder: None,
        starts: [(prompt(1, 1, "mac:s").id, about)].into(),
    };
    let found = assess(&whole.latest, &facts, &Asked(evidence));
    Status::of(&whole, &found, None)
}

#[test]
fn nothing_holds_a_task_only_if_nothing_is_named_that_does() {
    let dir = std::env::temp_dir().join(format!("onod-standing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let repository = Repository::new(&dir.join("records.git"));
    let project = ProjectId::try_from(PROJECT).unwrap();
    let starts = vec![prompt(1, 1, "mac:s")];
    let evidence = vec![records::text("notes/more.md", offer(3))];
    repository
        .publish_with(&project, 1, evidence, starts)
        .unwrap();
    let store = repository.store();

    let unknown = ActionFact::Unknown;
    let looked = |fact| vec![at(30, fact)];
    let held = [
        ("nobody asked", vec![unasked(unknown(Why::Unread))]),
        ("nobody asked, and no list either", vec![]),
        ("a look that says so", looked(unknown(Why::Unread))),
        (
            "a look before the record",
            vec![at(5, unknown(Why::NoEvidence))],
        ),
        (
            "a proof before the record",
            vec![at(5, ActionFact::Started)],
        ),
        ("evidence for both", looked(unknown(Why::Contradictory))),
        ("an answer that is none", looked(unknown(Why::Unreadable))),
        ("no proper answer", looked(unknown(Why::NotAnswered))),
    ];
    for (what, evidence) in held {
        let status = status(&store, evidence);
        let id = prompt(1, 1, "mac:s").id;
        assert_eq!(
            status.record.unwrap().holds,
            [HeldBy::Start { id }],
            "{what}"
        );
        assert_eq!(status.state, Standing::Held, "{what}");
    }
    // RFD 0016, section 10: the project has looked, and an agent has the prompt.
    let clear = [
        ("begun", looked(ActionFact::Started)),
        ("no evidence", looked(unknown(Why::NoEvidence))),
    ];
    for (what, evidence) in clear {
        let status = status(&store, evidence);
        assert_eq!(status.record.unwrap().holds, [], "{what}");
        assert_eq!(status.state, Standing::NothingHolds, "{what}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
