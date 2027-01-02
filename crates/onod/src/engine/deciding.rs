//! `ono settle` for a prompt that nobody could confirm. The worker has these prompts, so onod
//! only passes on what is asked and answered. Nothing is kept for another connection: the
//! approval is still there when the person asks again.
use super::*;
use crate::{
    decision::{Decision, Undecided},
    handoff::Wanted,
    ipc::{Holder, Recovery},
};
use ono_handoff::names::ProjectId;
use serde::Deserialize;
use serde_json::Value;

/// What onod asks the worker for `ono`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Question {
    Prompts {
        session: String,
    },
    Decide(Decision),
    Restart {
        session: String,
        apply: bool,
    },
    RoleChange {
        session: String,
        project: ProjectId,
        change: crate::ipc::RoleChange,
    },
    Inbox {
        session: String,
        project: ProjectId,
        query: Box<ono_harnesses::inbox::InboxQuery>,
    },
    /// For the agent of this session, which is in this project as far as onod knows.
    LookUp {
        session: String,
        project: ProjectId,
        wanted: Vec<Wanted>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Told {
    Prompts(Vec<Undecided>),
    Settled,
    RoleChanged,
    Restart(Restarted),
    /// None if the session is not in that project any more.
    Found(Option<Vec<Value>>),
    Inbox(ono_harnesses::inbox::InboxAnswer),
}

/// What the worker says of a restart.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Restarted {
    /// The session that resumes the conversation, once there is one.
    #[serde(default)]
    pub successor: Option<String>,
    pub role: Holder,
    #[serde(default)]
    pub recovery: Recovery,
    /// This error came from applying the restart, independent of who now has the role.
    #[serde(default, rename = "applyFailed")]
    pub apply_failed: bool,
    /// Why it is not done, or cannot be.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug)]
struct Posed {
    question: Question,
    is_sent: bool,
    told: Option<Result<Told, String>>,
}

#[derive(Debug, Default)]
pub(super) struct Questions {
    /// The worker of this connection has said that it knows them. An older one would close
    /// the connection.
    is_known: bool,
    /// The same for restarts.
    takes_restarts: bool,
    /// The same for what agents report of their turns.
    pub(super) takes_reports: bool,
    /// The same for what an agent asks of a task.
    pub(super) takes_lookups: bool,
    takes_inbox: bool,
    takes_records: bool,
    takes_role_changes: bool,
    posed: BTreeMap<String, Posed>,
}

impl Engine {
    /// The worker's `hello`.
    pub(crate) fn worker_takes_decisions(&mut self, does: bool) {
        self.questions.is_known = does;
    }

    pub(crate) fn worker_takes_restarts(&mut self, does: bool) {
        self.questions.takes_restarts = does;
    }

    pub(crate) fn worker_takes_role_changes(&mut self, does: bool) {
        self.questions.takes_role_changes = does;
    }

    pub(crate) fn worker_takes_inbox(&mut self, features: &[String]) {
        self.questions.takes_inbox = crate::handoff::inbox::supports(features);
        self.questions.takes_records = crate::handoff::records::supports(features);
    }

    pub(crate) fn records_available(&self) -> bool {
        self.has_connection() && self.questions.takes_records
    }

    pub(crate) fn inbox_available(&self) -> bool {
        self.has_connection() && self.questions.takes_inbox
    }

    /// The only way to a `Question::Decide`. None if no administrator has approved it.
    pub(crate) fn approved(&self, settle: &Settle) -> Option<Question> {
        let approved = self.settings.decisions.approved(settle);
        approved.map(Question::Decide)
    }

    /// Returns the request, to ask for the answer with.
    pub(crate) fn pose(&mut self, question: Question) -> io::Result<Result<String, String>> {
        if !self.has_connection() {
            let refusal = "onod is not connected to a worker, see `ono daemon status`";
            return Ok(Err(refusal.into()));
        }
        let (is_known, refusal) = match question {
            Question::Restart { .. } => (
                self.questions.takes_restarts,
                "the worker is too old to restart a session",
            ),
            Question::RoleChange { .. } => (
                self.questions.takes_role_changes,
                "the worker is too old for role changes from a tab",
            ),
            Question::Inbox { ref query, .. }
                if matches!(
                    query.as_ref(),
                    ono_harnesses::inbox::InboxQuery::Heads { .. }
                        | ono_harnesses::inbox::InboxQuery::Record { .. }
                ) =>
            {
                (
                    self.questions.takes_records,
                    "the worker cannot verify record heads",
                )
            }
            Question::Inbox { .. } => (
                self.questions.takes_inbox,
                "the worker is too old for the role inbox",
            ),
            Question::LookUp { .. } => (
                self.questions.takes_lookups,
                "the ono-worker that onod is connected to is too old for this question",
            ),
            Question::Prompts { .. } | Question::Decide(_) => (
                self.questions.is_known,
                "the worker is too old to settle a prompt from here: use ono-web",
            ),
        };
        if !is_known {
            return Ok(Err(refusal.into()));
        }
        let request = new_id()?;
        let posed = Posed {
            question,
            is_sent: false,
            told: None,
        };
        self.questions.posed.insert(request.clone(), posed);
        Ok(Ok(request))
    }

    /// What the connection has to pass on. Nothing that another one has failed already.
    pub(crate) fn drain_questions(&mut self) -> Vec<(String, Question)> {
        let posed = self.questions.posed.iter_mut();
        posed
            .filter(|(_, posed)| !posed.is_sent && posed.told.is_none())
            .map(|(request, posed)| {
                posed.is_sent = true;
                (request.clone(), posed.question.clone())
            })
            .collect()
    }

    /// Whether any posed question has not yet been drained to the worker connection.
    pub(crate) fn has_unsent_questions(&self) -> bool {
        self.questions
            .posed
            .values()
            .any(|posed| !posed.is_sent && posed.told.is_none())
    }

    pub(crate) fn tell(&mut self, request: &str, told: Result<Told, String>) {
        if let Some(posed) = self.questions.posed.get_mut(request) {
            posed.told.get_or_insert(told);
        }
    }

    /// The answer, once there is one.
    pub(crate) fn told(&mut self, request: &str) -> Option<Result<Told, String>> {
        self.questions.posed.get(request)?.told.as_ref()?;
        self.questions.posed.remove(request)?.told
    }

    /// Nobody waits for it any more.
    pub(crate) fn forget_question(&mut self, request: &str) {
        self.questions.posed.remove(request);
    }

    /// The connection is over, and with it whatever had no answer.
    pub(super) fn end_questions(&mut self) {
        self.questions.is_known = false;
        self.questions.takes_restarts = false;
        self.questions.takes_reports = false;
        self.questions.takes_lookups = false;
        self.questions.takes_inbox = false;
        self.questions.takes_records = false;
        self.questions.takes_role_changes = false;
        for posed in self.questions.posed.values_mut() {
            posed.told.get_or_insert_with(|| {
                Err(match posed.question {
                    Question::Prompts { .. }
                    | Question::Restart { .. }
                    | Question::Inbox { .. }
                    | Question::LookUp { .. } => {
                        "the connection to the worker broke"
                    }
                    Question::RoleChange { .. } => crate::ipc::ROLE_UNCERTAIN,
                    Question::Decide(_) => {
                        "the connection to the worker broke, so it is not known whether the prompt was settled: run this again"
                    }
                }
                .into())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::settings;

    #[test]
    fn a_question_that_a_lost_connection_did_not_send_is_not_sent_on_the_next() {
        let state = std::env::temp_dir().join(format!("onod-deciding-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        engine.worker_begins();
        engine.worker_takes_decisions(true);
        let session = "s".to_owned();
        let request = engine.pose(Question::Prompts { session }).unwrap().unwrap();
        engine.worker_gone();
        assert_eq!(engine.drain_questions(), []);
        assert!(matches!(engine.told(&request), Some(Err(_))));
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_lost_role_change_is_uncertain_and_never_replayed_even_to_a_newer_worker() {
        let state = std::env::temp_dir().join(format!("onod-role-change-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        let change = Question::RoleChange {
            session: "tab".into(),
            project: "forecast".try_into().unwrap(),
            change: crate::ipc::RoleChange {
                name: crate::ipc::RoleTool::ProjectsOrchestrate,
                arguments: serde_json::Map::from_iter([
                    ("projectId".into(), "forecast".into()),
                    ("session".into(), "mac:oak".into()),
                ]),
            },
        };
        engine.worker_begins();
        engine.worker_takes_inbox(&["inbox".into()]);
        assert!(engine.pose(change.clone()).unwrap().is_err());
        engine.worker_takes_role_changes(true);
        let lost = engine.pose(change.clone()).unwrap().unwrap();
        engine.worker_gone();
        engine.worker_begins();
        assert!(engine.pose(change).unwrap().is_err());
        engine.worker_takes_role_changes(true);
        assert!(engine.drain_questions().is_empty());
        assert_eq!(
            engine.told(&lost),
            Some(Err(crate::ipc::ROLE_UNCERTAIN.into()))
        );
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn has_unsent_questions_tracks_posed_drained_and_ended_questions() {
        let state = std::env::temp_dir().join(format!("onod-unsent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        engine.worker_begins();
        engine.worker_takes_decisions(true);
        assert!(!engine.has_unsent_questions());
        let session = "s".to_owned();
        let _ = engine
            .pose(Question::Prompts {
                session: session.clone(),
            })
            .unwrap()
            .unwrap();
        assert!(engine.has_unsent_questions());
        assert_eq!(engine.drain_questions().len(), 1);
        assert!(!engine.has_unsent_questions());
        let _ = engine.pose(Question::Prompts { session }).unwrap().unwrap();
        assert!(engine.has_unsent_questions());
        engine.worker_gone();
        assert!(!engine.has_unsent_questions());
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_reconnection_neither_inherits_inbox_support_nor_replays_an_unanswered_write() {
        use ono_harnesses::inbox::{InboxQuery, InboxWrite};
        let state = std::env::temp_dir().join(format!("onod-inbox-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        let write = Question::Inbox {
            session: "tab".into(),
            project: "forecast".try_into().unwrap(),
            query: Box::new(InboxQuery::Commit {
                task: "rain".into(),
                operation: "call-rain".into(),
                digest: "a".repeat(64),
                first: "tab".into(),
                conversation: "cloud".into(),
                write: InboxWrite::Offer {
                    r#as: "research".into(),
                    home: "eng".into(),
                },
            }),
        };
        engine.worker_begins();
        engine.worker_takes_inbox(&["inbox".into(), "records".into()]);
        assert!(engine.records_available());
        let lost = engine.pose(write.clone()).unwrap().unwrap();
        engine.worker_gone();
        engine.worker_begins();
        assert!(!engine.inbox_available());
        assert!(!engine.records_available());
        assert!(engine.pose(write.clone()).unwrap().is_err());
        engine.worker_takes_inbox(&["inbox".into()]);
        assert!(!engine.records_available());
        let heads = Question::Inbox {
            session: "tab".into(),
            project: "forecast".try_into().unwrap(),
            query: Box::new(InboxQuery::Heads { task: None }),
        };
        assert!(engine.pose(heads).unwrap().is_err());
        engine.worker_takes_inbox(&["lookups".into()]);
        assert!(engine.pose(write).unwrap().is_err());
        assert!(engine.drain_questions().is_empty());
        assert!(matches!(engine.told(&lost), Some(Err(_))));
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_silent_worker_is_waited_for_until_two_seconds_are_over() {
        let state = std::env::temp_dir().join(format!("onod-silent-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        let clock = crate::daemon::WorkerClock::paused();
        // So that a deadline by the clock alone would be over already.
        clock.advance_ms(10_000);
        engine.worker_clock = clock.clone();
        assert_eq!(engine.silence_before_hello(), None);
        engine.worker_begins();
        assert!(!engine.is_greeted());
        clock.advance_ms(1_999);
        assert_eq!(engine.silence_before_hello(), Some(1_999));
        clock.advance_ms(1);
        assert_eq!(engine.silence_before_hello(), None);
        assert!(!engine.is_greeted());
        engine.worker_begins();
        assert_eq!(engine.silence_before_hello(), Some(0));
        engine.worker_is_older();
        assert_eq!(engine.silence_before_hello(), None);
        assert!(engine.is_greeted());
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }

    /// `Engine::worker` still says that there is one, until the next connection is tried.
    #[test]
    fn a_lost_connection_is_not_called_an_older_worker() {
        let state = std::env::temp_dir().join(format!("onod-deciding-lost-{}", std::process::id()));
        std::fs::create_dir(&state).unwrap();
        let mut engine = Engine::open(settings(&state, &state.join("no-rex.sock"))).unwrap();
        engine.worker = WorkerStatus::Connected {
            worker: "https://ono.example".into(),
            host: "mac".into(),
        };
        engine.worker_begins();
        engine.worker_gone();
        let session = "s".to_owned();
        let refusal = engine.pose(Question::Prompts { session }).unwrap();
        assert!(
            refusal.as_ref().is_err_and(|e| e.contains("not connected")),
            "{refusal:?}"
        );
        drop(engine);
        std::fs::remove_dir_all(state).unwrap();
    }
}
