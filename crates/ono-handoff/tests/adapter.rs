//! The lines between ono and a project's program: what is asked, what counts as an answer, and what a program in Rust says.

mod common;

use std::cell::Cell;
use std::io::BufReader;

use common::{contents, start, task};
use ono_handoff::adapter::{
    Adapter, Evidence, Found, NoAnswer, OfContent, OfStart, OfWork, answer, answer_to, asked,
};
use ono_handoff::facts::{ContentFact, MatchInPart, WorkFact};
use ono_handoff::names::{ProjectId, Revision};
use ono_handoff::record::{ContentRef, Record, Start, Task};
use serde_json::{Value, json};

fn in_part() -> Evidence {
    let fields = |name: &str| vec![name.try_into().unwrap()];
    Evidence::MatchedInPart(MatchInPart::new(fields("key"), fields("number")).unwrap())
}

/// Says this of everything, and counts how often it is asked.
struct Project {
    content: ContentFact,
    start: Found,
    work: WorkFact,
    asked: Cell<u32>,
}
impl Project {
    fn new(content: ContentFact, start: Found, work: WorkFact) -> Self {
        let asked = Cell::new(0);
        Self {
            content,
            start,
            work,
            asked,
        }
    }
    fn is_asked(&self) {
        self.asked.set(self.asked.get() + 1);
    }
    /// What its program writes if it reads this.
    fn answers(&self, questions: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut said = Vec::new();
        answer(self, BufReader::new(&*questions.concat()), &mut said).unwrap();
        let lines = said.split_inclusive(|byte| *byte == b'\n');
        lines.map(<[u8]>::to_vec).collect()
    }
}
impl Adapter for Project {
    fn content(&self, _: &Task, _: &ContentRef) -> ContentFact {
        self.is_asked();
        self.content
    }
    fn start(&self, _: &Task, _: &Start) -> Found {
        self.is_asked();
        self.start.clone()
    }
    fn work(&self, _: &Record) -> WorkFact {
        self.is_asked();
        self.work
    }
}

fn record() -> Record {
    let contents = contents("acceptance", vec![start("one", 1)]);
    Record::new(task("p", "t"), Revision::FIRST, None, contents).unwrap()
}

#[test]
fn whatever_a_project_says_arrives_as_it_was_said() {
    let record = record();
    let (task, of) = (record.task(), record.contents());
    let content = OfContent {
        task,
        content: &of.decision,
    };
    let start = OfStart {
        task,
        start: &of.starts[0],
    };
    let work = OfWork { record: &record };
    let questions = [
        asked("a", &content).unwrap(),
        asked("b", &start).unwrap(),
        asked("c", &work).unwrap(),
    ];
    let contents = [
        ContentFact::Matches,
        ContentFact::Differs,
        ContentFact::Missing,
        ContentFact::Unknown,
    ];
    let starts = [
        Found::Evidence(vec![]),
        Found::Evidence(vec![Evidence::Started, Evidence::NotStarted]),
        Found::Evidence(vec![in_part()]),
        Found::Unknown,
    ];
    let works = [
        WorkFact::Open,
        WorkFact::Over,
        WorkFact::Unknown,
        WorkFact::Open,
    ];
    for ((content, start), work) in contents.into_iter().zip(starts).zip(works) {
        let project = Project::new(content, start.clone(), work);
        let said = project.answers(&questions);
        assert_eq!(said.len(), 3);
        assert_eq!(answer_to::<OfContent>("a", &said[0]), Ok(content));
        assert_eq!(answer_to::<OfStart>("b", &said[1]), Ok(start));
        assert_eq!(answer_to::<OfWork>("c", &said[2]), Ok(work));
    }
}

/// A project in another language goes by these.
#[test]
fn the_lines_are_as_the_documentation_has_them() {
    let record = record();
    let (task, of) = (record.task(), record.contents());
    let read = |line: Vec<u8>| -> Value {
        assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1);
        serde_json::from_slice(&line).unwrap()
    };
    let named = json!({"project": "p", "scope": "t"});
    let content = &of.decision;
    assert_eq!(
        read(asked("a", &OfContent { task, content }).unwrap()),
        json!({"id": "a", "ask": "content", "task": named, "content": {"locator": content.locator, "sha256": content.sha256}})
    );
    let start = &of.starts[0];
    assert_eq!(
        read(asked("a", &OfStart { task, start }).unwrap()),
        json!({"id": "a", "ask": "start", "task": named, "start": {
            "id": "one", "against": 1, "how": {"prompt": {"session": "h:session-a", "request": "request-one"}},
        }})
    );
    let work = read(asked("a", &OfWork { record: &record }).unwrap());
    assert_eq!(
        (&work["ask"], &work["record"]["version"]),
        (&json!("work"), &json!(1))
    );

    let project = Project::new(
        ContentFact::Matches,
        Found::Evidence(vec![Evidence::Started, in_part()]),
        WorkFact::Over,
    );
    let said = project.answers(&[
        asked("a", &OfContent { task, content }).unwrap(),
        asked("b", &OfStart { task, start }).unwrap(),
        asked("c", &OfWork { record: &record }).unwrap(),
    ]);
    let said: Vec<_> = said.into_iter().map(read).collect();
    assert_eq!(
        said,
        [
            json!({"id": "a", "answer": "matches"}),
            json!({"id": "b", "answer": ["started", {"matched_in_part": {"by": ["key"], "unproved": ["number"]}}]}),
            json!({"id": "c", "answer": "over"}),
        ]
    );
}

#[test]
fn whatever_is_not_in_the_list_is_no_answer() {
    let unreadable = [
        "",
        "over",
        "{",
        "null",
        "[]",
        r#"{"id": "a"}"#,
        r#"{"answer": "over"}"#,
        r#"{"id": 1, "answer": "over"}"#,
        r#"{"id": "a", "answer": null}"#,
        r#"{"id": "a", "answer": "Over"}"#,
        r#"{"id": "a", "answer": "finished"}"#,
        // A word of another question.
        r#"{"id": "a", "answer": "matches"}"#,
        r#"{"id": "a", "answer": []}"#,
        r#"{"id": "a", "answer": "over", "why": "it said so"}"#,
        r#"{"id": "a", "answer": "over", "answer": "open"}"#,
        r#"{"id": "a", "answer": "over"} {"id": "a", "answer": "over"}"#,
    ];
    for line in unreadable {
        let said = answer_to::<OfWork>("a", line.as_bytes());
        assert_eq!(said, Err(NoAnswer::Unreadable), "{line}");
    }
    for start in [
        r#""over""#,
        r#"["started", "unknown"]"#,
        r#"["started", "no_evidence"]"#,
        // Nothing agrees, nothing is left to prove, a field is both, or its name is a value.
        r#"[{"matched_in_part": {"by": [], "unproved": ["number"]}}]"#,
        r#"[{"matched_in_part": {"by": ["key"], "unproved": []}}]"#,
        r#"[{"matched_in_part": {"by": ["key"], "unproved": ["key"]}}]"#,
        r#"[{"matched_in_part": {"by": ["KEY 7"], "unproved": ["number"]}}]"#,
        r#"[{"matched_in_part": {"by": ["key"], "unproved": ["number"], "at": 5}}]"#,
    ] {
        let line = format!(r#"{{"id": "a", "answer": {start}}}"#);
        let said = answer_to::<OfStart>("a", line.as_bytes());
        assert_eq!(said, Err(NoAnswer::Unreadable), "{line}");
    }
    // Whatever else is wrong with it: it may be a proper answer to an earlier question.
    for line in [
        r#"{"id": "b", "answer": "over"}"#,
        r#"{"id": "b", "answer": "matches"}"#,
        r#"{"id": "A", "answer": "over"}"#,
    ] {
        let said = answer_to::<OfWork>("a", line.as_bytes());
        assert_eq!(said, Err(NoAnswer::AnotherId), "{line}");
    }
}

/// Otherwise one new record would leave all others without an answer.
#[test]
fn a_question_from_a_later_version_is_unknown_and_the_next_one_is_answered() {
    let record = record();
    let work = asked("last", &OfWork { record: &record }).unwrap();
    let changed = |change: fn(&mut Value)| {
        let mut question: Value = serde_json::from_slice(&work).unwrap();
        question["id"] = json!("later");
        change(&mut question);
        format!("{question}\n").into_bytes()
    };
    for later in [
        changed(|q| q["record"]["version"] = json!(2)),
        changed(|q| q["record"]["urgency"] = json!("high")),
        changed(|q| q["since"] = json!(5)),
        changed(|q| q["ask"] = json!("cost")),
        changed(|q| q["record"] = json!(null)),
    ] {
        let project = Project::new(ContentFact::Matches, Found::Unknown, WorkFact::Over);
        let said = project.answers(&[later, work.clone()]);
        assert_eq!(
            answer_to::<OfWork>("later", &said[0]),
            Ok(WorkFact::Unknown)
        );
        // It is a word of every question.
        assert_eq!(answer_to::<OfStart>("later", &said[0]), Ok(Found::Unknown));
        assert_eq!(answer_to::<OfWork>("last", &said[1]), Ok(WorkFact::Over));
        assert_eq!(project.asked.get(), 1, "only the last one is asked about");
    }
}

#[test]
fn a_program_ends_with_its_input_also_in_the_middle_of_a_question() {
    let project = Project::new(ContentFact::Matches, Found::Unknown, WorkFact::Over);
    assert!(project.answers(&[]).is_empty());
    let whole = asked("a", &OfWork { record: &record() }).unwrap();
    let cut = whole[..whole.len() - 1].to_vec();
    assert!(project.answers(&[cut]).is_empty());
    // There is no ID to answer to.
    let mut said = Vec::new();
    assert!(answer(&project, BufReader::new(&b"what?\n"[..]), &mut said).is_err());
    assert!(said.is_empty());
    assert_eq!(project.asked.get(), 0);
}

#[test]
fn two_projects_never_have_the_same_file_name() {
    let name = |id: &str| ProjectId::try_from(id).unwrap().as_file_name();
    assert_eq!(name("a_b-1"), "a_b-1");
    assert_eq!(name("Ab.c:d"), "%41b%2ec%3ad");
    assert_ne!(name("Ab"), name("ab"));
}
