//! What `ono` and onod say to each other: one JSON line per message over a Unix
//! socket that only its owner can open.
//!
//! `ReportStatus` only says something of the caller's own turn (RFD 0013). `HandoffStatus` and
//! `HandoffPending` only read, and only of the caller's own project (RFD 0017).
//!
//! There is no request to deliver, clear, stop or approve. Those come from the worker,
//! which knows the person. An agent can run `ono` too (RFD 0001, section 6). So `Settle`
//! does nothing unless an administrator has approved the same decision.
use crate::{
    decision::Undecided,
    handoff::{self, Known, KnownOf},
    report::Mark,
    worker::WorkerStatus,
};
use ono_handoff::names::Scope;
use ono_harnesses::event::{
    BusyState, Effort, Event, Harness, HostResult, ReportState, Role, Settle,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::{Path, PathBuf},
};

/// A prompt with everything pasted into it still has to fit.
pub const MAX_MESSAGE: u64 = 16 * 1024 * 1024;
/// More than `LastWord` takes.
const LAST_WORD: usize = 64;
/// Set in every tab that onod opens, so that its hooks find the right daemon.
pub const SOCKET_VARIABLE: &str = "ONO_SOCKET";

/// The public MCP schema is checked at the account. No caller or host comes from the tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleChange {
    pub name: RoleTool,
    pub arguments: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleTool {
    ProjectsOrchestrate,
    ProjectsRole,
    ProjectsTeamSet,
    ProjectsMove,
    ProjectsCreate,
    ProjectsUpdate,
    AgentsDelete,
}

pub const ROLE_UNCERTAIN: &str = "Unknown outcome. Check the project before trying again.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hook {
        harness: Harness,
        event: String,
        /// The harness's own JSON, untouched.
        payload: String,
    },
    Open {
        request: String,
        open: Box<OpenTab>,
    },
    Focus {
        session: String,
    },
    List,
    /// The tabs of no session, for a person who settles this session's open.
    Strays {
        session: String,
    },
    /// The person says that the open has no tab, having been shown these.
    NoTab {
        session: String,
        shown: Vec<StrayTab>,
    },
    /// The prompts to this session that a person has to decide about.
    Undecided {
        session: String,
    },
    /// The person's decision about one of them.
    Settle {
        settle: Settle,
    },
    /// Events as they are logged, after the ones that nobody has acknowledged if
    /// `all` is set. The connection stays open.
    Watch {
        session: Option<String>,
        all: bool,
    },
    /// Registers an agent that a person started with the worker. It can name no project
    /// and no role, since an agent can send it.
    Adopt {
        /// None is the agent in whose tab the caller runs.
        session: Option<String>,
        name: Option<String>,
        emoji: Option<String>,
    },
    /// What the agent that runs `ono mcp` says of its own turn. It names no session and no
    /// turn: onod finds both, and nothing in here can choose them. The answer is `Done` or an
    /// `Error` that the model reads. A caller that hangs up first has said nothing.
    ReportStatus {
        state: ReportState,
        summary: String,
        marks: Vec<Mark>,
    },
    /// The record of a task, for the agent that runs `ono mcp`. It names no project, since that
    /// is the agent's own. An older onod hangs up on this.
    HandoffStatus {
        task: Scope,
        wakes: Vec<Known>,
    },
    /// The tasks of that project which are not known to be over.
    HandoffPending {
        wakes: Vec<KnownOf>,
    },
    Inbox {
        read: handoff::inbox::Read,
    },
    ChangeRole {
        change: RoleChange,
    },
    Record {
        sign: ono_harnesses::handoff::Write,
        proposal: Box<handoff::records::Proposal>,
    },
    InboxWrite {
        sign: ono_harnesses::handoff::Write,
        entry: Box<ono_handoff::inbox::Entry>,
    },
    /// Which sessions `ono restart` means, and why any of them cannot be restarted.
    RestartPlan {
        targets: Targets,
    },
    /// Restarts the sessions of the approval with this ID (RFD 0010). The connection stays
    /// open, with one `Restarted` for each session and then `Done`.
    Restart {
        approval: String,
    },
    Status,
}

/// What `ono hook` can still say after its request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LastWord {
    /// It waits no longer, and the agent goes on without an answer. If it is killed instead,
    /// as with Esc, it says nothing and the agent does not go on.
    GaveUp,
}

/// Whether `ono hook` still waits for its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patience {
    Waits,
    /// The agent has gone on without one.
    GaveUp,
    /// Somebody killed it, or it said something else. An older one leaves without a word too.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Targets {
    /// The orchestrator of the project with this name or ID.
    Project(String),
    AllOrchestrators,
}

/// An orchestrator that `ono restart` means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub session: String,
    pub project_id: String,
    pub project_name: String,
    /// Why it cannot be restarted. None if it can.
    pub refusal: Option<String>,
}

/// Who has the project's role after a restart, or after one that did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    /// The session that was to be restarted.
    Same,
    /// The one that resumes its conversation.
    New,
    Other,
    Vacant,
    Unknown,
}

/// Whether the worker permits the generic orchestrator recovery commands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    /// No answer, an older peer, or no confirmation of this successor.
    #[default]
    Unverified,
    WorkerGuided,
    Orchestrator,
}

/// How the restart of one session went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub session: String,
    pub project_id: String,
    pub project_name: String,
    /// The session that resumes the conversation, if the worker has made one.
    pub successor: Option<String>,
    /// Whether the tab was closed, or may have been.
    pub closed: bool,
    /// Whether the successor's tab is known to be open.
    #[serde(default)]
    pub opened: bool,
    pub role: Holder,
    #[serde(default)]
    pub recovery: Recovery,
    /// None if all of it was done.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    RestartPlan {
        sessions: Vec<Candidate>,
    },
    Restarted {
        outcome: Box<Outcome>,
    },
    /// Another restart is running, so this one has done nothing.
    RestartUnderWay,
    /// What the hook prints for its harness, if anything.
    Hook {
        output: Option<String>,
    },
    Opened {
        session: String,
        result: HostResult,
    },
    Done,
    Inbox {
        answer: serde_json::Value,
    },
    HandoffStatus {
        status: Box<handoff::Status>,
    },
    HandoffPending {
        pending: handoff::Pending,
    },
    Adopted {
        session: String,
    },
    Sessions {
        sessions: Vec<SessionView>,
    },
    Strays {
        tabs: Vec<StrayTab>,
    },
    Undecided {
        prompts: Vec<Undecided>,
    },
    /// No administrator has approved this decision, so nothing was done.
    NotApproved,
    Event {
        event: Event,
    },
    Status {
        status: DaemonStatus,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTab {
    pub harness: Harness,
    pub cwd: PathBuf,
    pub config_dir: PathBuf,
    pub placement: Placement,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// An ended session whose conversation goes on in the new one.
    pub resumed_from: Option<String>,
    /// What to call the tab.
    pub label: Option<String>,
    /// Initial role sent by the worker (optional for older workers).
    /// `Engine::opening` prefers `self.early.get(id)` over this field.
    #[serde(default)]
    pub role: Option<Role>,
    /// The harness's program, where Rex's own PATH does not lead to it.
    pub program: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// A Rex session by its label, created if missing.
    Group(String),
    /// A pane beside another session's.
    SplitWith(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionView {
    pub id: String,
    pub harness: Harness,
    pub tab: Option<String>,
    pub cwd: Option<PathBuf>,
    pub conversation: Option<String>,
    pub resumed_from: Option<String>,
    pub turn: Option<String>,
    pub hold: Option<String>,
    /// Why nothing can be typed now. None if the session is ready or has ended.
    pub waiting_for: Option<BusyState>,
    pub ended: bool,
    /// Rex never said whether its tab opened.
    pub unanswered: bool,
    /// A person started the agent, and onod found it.
    pub by_hand: bool,
    /// Somebody adopted it since. An older onod does not say.
    #[serde(default)]
    pub adopted: bool,
}

/// A tab in Rex that belongs to no session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrayTab {
    pub tab: String,
    pub label: String,
    /// None if it has ended.
    pub program: Option<String>,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    /// A new request is safe only after this daemon has said so.
    #[serde(default)]
    pub inbox: bool,
    #[serde(default)]
    pub records: bool,
    pub version: String,
    pub pid: u32,
    pub rex: PathBuf,
    /// None while connected.
    pub rex_error: Option<String>,
    pub sessions: usize,
    /// An older onod does not say.
    #[serde(default)]
    pub worker: WorkerStatus,
}

pub fn send(mut stream: &UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)
}

pub struct Receiver<R>(BufReader<R>);

impl<R: Read> Receiver<R> {
    pub fn new(stream: R) -> Self {
        Self(BufReader::new(stream))
    }
    /// None at the end of the stream.
    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let mut line = Vec::new();
        self.0
            .by_ref()
            .take(MAX_MESSAGE)
            .read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message cut off or too long",
            ));
        }
        Ok(Some(serde_json::from_slice(&line)?))
    }
}

impl Receiver<&UnixStream> {
    /// Whether `ono hook` still waits, after its request. Ask with the engine's lock held:
    /// waiting for that is what takes long. So this looks once at what has come and waits
    /// for nothing, whoever is at the other end. All but silence and the whole last word
    /// counts as gone, and so does anything after either answer.
    pub fn patience(&mut self) -> Patience {
        let mut said = self.0.buffer().to_vec();
        self.0.consume(said.len());
        let mut more = [0; LAST_WORD];
        match glance(self.0.get_ref(), &mut more) {
            Ok(None) if said.is_empty() => return Patience::Waits,
            Ok(None) => {}
            // Nothing at the end of the stream.
            Ok(Some(length)) => said.extend(more.iter().take(length)),
            Err(_) => return Patience::Gone,
        }
        match said.strip_suffix(b"\n").map(serde_json::from_slice) {
            Some(Ok(LastWord::GaveUp)) => Patience::GaveUp,
            _ => Patience::Gone,
        }
    }
}

/// Whether nothing has come and the other end is open. Does not wait. What has come is lost.
pub(crate) fn is_silent(stream: &UnixStream) -> bool {
    matches!(glance(stream, &mut [0]), Ok(None))
}

/// What has come, up to this much of it: None if nothing has, and 0 bytes at the end of the
/// stream. Does not wait, whatever the stream's own timeouts are.
fn glance(stream: &UnixStream, room: &mut [u8]) -> io::Result<Option<usize>> {
    loop {
        // SAFETY: `room` is valid for writes of its length.
        let got = unsafe {
            libc::recv(
                stream.as_raw_fd(),
                room.as_mut_ptr().cast(),
                room.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if let Ok(length) = usize::try_from(got) {
            return Ok(Some(length));
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::WouldBlock => return Ok(None),
            io::ErrorKind::Interrupted => {}
            _ => return Err(error),
        }
    }
}

/// `~/Library/Application Support/ono`, or its equivalent elsewhere.
pub fn default_state(home: &Path) -> PathBuf {
    if cfg!(target_vendor = "apple") {
        home.join("Library/Application Support/ono")
    } else {
        home.join(".local/state/ono")
    }
}

pub fn socket(state: &Path) -> PathBuf {
    state.join("onod.sock")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn pair() -> (UnixStream, UnixStream) {
        let (onod, hook) = UnixStream::pair().unwrap();
        // What the daemon sets. Nothing here may wait that long.
        onod.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        (onod, hook)
    }
    fn patience_after(said: &[u8], ends: bool) -> Patience {
        let (onod, mut hook) = pair();
        hook.write_all(said).unwrap();
        if ends {
            // Not by dropping it: a process that another test starts just now can have a copy.
            hook.shutdown(std::net::Shutdown::Both).unwrap();
        }
        let began = Instant::now();
        let patience = Receiver::new(&onod).patience();
        assert!(began.elapsed() < Duration::from_secs(2), "it waited");
        patience
    }

    #[test]
    fn a_hook_waits_until_it_says_its_last_word_or_ends() {
        const WORD: &[u8] = b"{\"type\":\"gave_up\"}\n";
        assert_eq!(patience_after(b"", false), Patience::Waits);
        assert_eq!(patience_after(WORD, false), Patience::GaveUp);
        assert_eq!(patience_after(WORD, true), Patience::GaveUp);
        assert_eq!(patience_after(b"", true), Patience::Gone);
    }

    /// The engine's lock is held meanwhile, and anybody can be at the other end.
    #[test]
    fn half_a_word_or_another_one_counts_as_gone_and_is_not_waited_for() {
        assert_eq!(patience_after(b"{\"type\":\"ga", false), Patience::Gone);
        assert_eq!(patience_after(b"{\"type\":\"ga", true), Patience::Gone);
        assert_eq!(
            patience_after(b"{\"type\":\"status\"}\n", false),
            Patience::Gone
        );
        assert_eq!(patience_after(&[b'x'; 4096], false), Patience::Gone);
    }

    #[test]
    fn a_last_word_that_came_with_the_request_counts() {
        let (onod, hook) = pair();
        send(&hook, &Request::Status).unwrap();
        send(&hook, &LastWord::GaveUp).unwrap();
        let mut said = Receiver::new(&onod);
        assert!(matches!(said.receive(), Ok(Some(Request::Status))));
        assert_eq!(said.patience(), Patience::GaveUp);
    }

    #[test]
    fn role_change_rejects_missing_null_extra_and_unlisted_fields() {
        for name in [
            "projects_orchestrate",
            "projects_role",
            "projects_team_set",
            "projects_move",
            "projects_create",
            "projects_update",
            "agents_delete",
        ] {
            let raw = format!(r#"{{"name":"{name}","arguments":{{}}}}"#);
            assert!(serde_json::from_str::<RoleChange>(&raw).is_ok(), "{raw}");
        }
        for bad in [
            r#"{"arguments":{}}"#,
            r#"{"name":"projects_role"}"#,
            r#"{"name":null,"arguments":{}}"#,
            r#"{"name":"projects_role","arguments":null}"#,
            r#"{"name":"projects_role","arguments":{},"session":"mac:a"}"#,
            r#"{"name":"projects_role","arguments":{},"host":"mac"}"#,
            r#"{"name":"projects_role","arguments":{},"caller":{"host":"mac","tab":"a"}}"#,
            r#"{"name":"agents_prompt","arguments":{}}"#,
        ] {
            assert!(
                serde_json::from_str::<RoleChange>(bad).is_err(),
                "must reject invalid RoleChange: {bad}"
            );
        }
    }
}
