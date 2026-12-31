//! A project's adapter: the program that a person has set for it, and that says what only the project knows (RFD 0016, section 10). The
//! rules are `Approval` and `Runs` in `specs/handoff-adapter.spock`, and `Asking` in `specs/handoff-answers.spock`.
//!
//! `ono handoff adapter set` copies the program into onod's own directory, and has an administrator write down its digest. onod runs
//! that copy and nothing else, once for each call of `status` or `pending`. No request to onod sets one.
mod program;

use crate::{admin::AdminFile, engine::new_id};
use ono_handoff::{
    adapter::{NoAnswer, Question, answer_to, asked},
    names::{Digest, ProjectId},
};
use program::Program;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The system's own folders. The person's `PATH` is in a file that any process of the user can write.
const PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// How long an answer may take, and how long all of a call may, from its beginning.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub question: Duration,
    pub call: Duration,
}
impl Limits {
    pub const USUAL: Self = Self {
        question: Duration::from_secs(5),
        call: Duration::from_secs(30),
    };
}

/// Where the approvals of adapters are. Each project has a file of its own, so that two commands at once cannot undo each other.
#[derive(Debug, Clone)]
pub struct ProjectAdapters {
    place: Place,
    limits: Limits,
}
#[derive(Debug, Clone)]
enum Place {
    ThisMachine,
    In { directory: PathBuf, owner: u32 },
}

/// What a person has approved for a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub project: ProjectId,
    /// None if a person took it back.
    pub adapter: Option<Approved>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approved {
    /// Where the file was. onod never opens it.
    pub path: String,
    pub sha256: Digest,
    /// Unix time in milliseconds.
    pub at: u64,
}

impl ProjectAdapters {
    pub fn of_this_machine() -> Self {
        Self {
            place: Place::ThisMachine,
            limits: Limits::USUAL,
        }
    }

    pub fn at(directory: PathBuf, owner: u32) -> Self {
        Self {
            place: Place::In { directory, owner },
            limits: Limits::USUAL,
        }
    }

    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    fn admin_file(&self, project: &ProjectId) -> AdminFile {
        // Such a name has no dot, so this is never the file of another project or of something else.
        let name = project.as_file_name();
        match &self.place {
            Place::ThisMachine => AdminFile::of_this_machine(&format!(".adapter.{name}")),
            Place::In { directory, owner } => {
                AdminFile::at(directory.join(format!("adapter.{name}.json")), *owner)
            }
        }
    }

    /// Where an administrator writes the approval for this project.
    pub fn file(&self, project: &ProjectId) -> PathBuf {
        self.admin_file(project).path().to_owned()
    }

    /// None if nobody has set one, or a person took it back.
    pub fn approved(&self, project: &ProjectId) -> io::Result<Option<Approved>> {
        match self.admin_file(project).read::<Approval>() {
            Ok(approval) if approval.project == *project => Ok(approval.adapter),
            Ok(_) => Err(io::Error::other("it is for another project")),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

// ─── The copies ──────────────────────────────────────────────────────────────

/// The folder with the copies of this project's adapters. It is where they run.
fn folder(state: &Path, project: &ProjectId) -> PathBuf {
    state.join("adapters").join(project.as_file_name())
}

/// The copy with this digest.
pub fn copy(state: &Path, project: &ProjectId, sha256: &Digest) -> PathBuf {
    folder(state, project).join(sha256.as_str())
}

/// What is in this file, if it is one and no link.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The digest of what is in this file now. For whoever compares it with an approval.
pub fn digest(path: &Path) -> io::Result<Digest> {
    Ok(Digest::of(&read(path)?))
}

/// Copies the program for this project, also over a damaged copy, and returns its digest. That approves nothing. A copy that was
/// approved before has another name, or is the same.
pub fn keep(state: &Path, project: &ProjectId, program: &Path) -> io::Result<Digest> {
    let bytes = read(program).map_err(|error| match error.raw_os_error() {
        Some(libc::ELOOP) => io::Error::other("it is a link. Name the file itself"),
        _ => error,
    })?;
    let digest = Digest::of(&bytes);
    let folder = folder(state, project);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)?;
    let new = folder.join(format!(".new.{}", new_id()?));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o500)
            .open(&new)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&new, copy(state, project, &digest))
    })();
    if written.is_err() {
        // It has no name that anybody looks for.
        let _ = fs::remove_file(&new);
    }
    written.map(|()| digest)
}

/// Whether the copy is there and is what was approved.
pub fn check(state: &Path, project: &ProjectId, sha256: &Digest) -> Result<(), Failure> {
    match digest(&copy(state, project, sha256)) {
        Ok(found) if found == *sha256 => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Err(Failure::Gone),
        Ok(_) | Err(_) => Err(Failure::Damaged),
    }
}

// ─── One at a time ───────────────────────────────────────────────────────────

/// Whose turn it is. For one project one adapter runs at a time, and whoever came first goes first. Projects do not wait for each other.
#[derive(Debug, Default)]
pub struct Turns {
    /// The first of each line has its turn.
    lines: Mutex<Lines>,
    moved: Condvar,
}
#[derive(Debug, Default)]
struct Lines {
    last: u64,
    of: BTreeMap<ProjectId, VecDeque<u64>>,
}

/// A place in the line, until it is dropped.
struct Turn<'a> {
    turns: &'a Turns,
    project: &'a ProjectId,
    number: u64,
}

impl Turns {
    fn lines(&self) -> MutexGuard<'_, Lines> {
        // Nothing in here can stop halfway.
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None if it does not come in time.
    fn wait<'a>(&'a self, project: &'a ProjectId, until: Instant) -> Option<Turn<'a>> {
        let mut lines = self.lines();
        lines.last += 1;
        let number = lines.last;
        lines
            .of
            .entry(project.clone())
            .or_default()
            .push_back(number);
        let turn = Turn {
            turns: self,
            project,
            number,
        };
        let is_next = |lines: &Lines| {
            let line = lines.of.get(project);
            line.and_then(VecDeque::front) == Some(&number)
        };
        while !is_next(&lines) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // The turn takes the lock as it is dropped.
                drop(lines);
                return None;
            }
            let waited = self.moved.wait_timeout(lines, left);
            (lines, _) = waited.unwrap_or_else(PoisonError::into_inner);
        }
        Some(turn)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut lines = self.turns.lines();
        if let Some(line) = lines.of.get_mut(self.project) {
            line.retain(|number| *number != self.number);
            if line.is_empty() {
                lines.of.remove(self.project);
            }
        }
        self.turns.moved.notify_all();
    }
}

// ─── One call ────────────────────────────────────────────────────────────────

/// Why the project gave no answer. None of these says anything of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nobody has set one.
    NoAdapter,
    /// Its approval cannot be read.
    Approval(String),
    Gone,
    Damaged,
    NotRun(String),
    /// Others had the adapter all the time.
    NoTurn,
    TooSlow,
    /// The time of the call is over.
    OutOfTime,
    /// It wrote a line that nobody asked for, or too late.
    AnotherId,
    Unreadable,
    TooLong,
    Ended,
    /// The run was ended before, for this reason.
    After(Box<Failure>),
}
impl Failure {
    /// What went wrong first.
    pub fn cause(&self) -> &Self {
        match self {
            Self::After(why) => why.cause(),
            other => other,
        }
    }
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoAdapter => {
                "no person has set an adapter for the project, with `ono handoff adapter set`"
            }
            Self::Approval(why) => {
                return write!(
                    f,
                    "the approval of the project's adapter cannot be used: {why}"
                );
            }
            Self::Gone => {
                "onod's copy of the project's adapter is gone, and a person has to set it again"
            }
            Self::Damaged => {
                "onod's copy of the project's adapter is damaged, and a person has to set it again"
            }
            Self::NotRun(why) => {
                return write!(f, "the project's adapter cannot be run: {why}");
            }
            Self::NoTurn => "other calls kept the project's adapter busy until the time was over",
            Self::TooSlow => "the project's adapter took too long for this answer",
            Self::OutOfTime => "the time for all answers of the project's adapter was over",
            Self::AnotherId => {
                "the project's adapter wrote something that is no answer to this question"
            }
            Self::Unreadable => {
                "the answer of the project's adapter has a form that ono does not know"
            }
            Self::TooLong => "the answer of the project's adapter is too long",
            Self::Ended => "the project's adapter ended without an answer",
            Self::After(why) => return write!(f, "it was not asked any more, since {why}"),
        })
    }
}
impl From<NoAnswer> for Failure {
    fn from(why: NoAnswer) -> Self {
        match why {
            NoAnswer::AnotherId => Self::AnotherId,
            NoAnswer::Unreadable => Self::Unreadable,
        }
    }
}

/// The way to the project, for one call. The adapter starts with the first question, and all of its group is ended with
/// [`end`](Self::end), after the first failure, or as this is dropped.
pub struct Asking<'a> {
    adapters: &'a ProjectAdapters,
    state: &'a Path,
    project: &'a ProjectId,
    turns: &'a Turns,
    until: Instant,
    run: Run<'a>,
    by: Option<Approved>,
    aside: Vec<u8>,
}
enum Run<'a> {
    NotYet,
    /// In this order: the next one starts only once this program has ended.
    On {
        program: Program,
        _turn: Turn<'a>,
    },
    /// What every question gets from now on.
    Failed(Failure),
    Done,
}

impl<'a> Asking<'a> {
    /// Its time counts from now on.
    pub fn new(
        adapters: &'a ProjectAdapters,
        state: &'a Path,
        project: &'a ProjectId,
        turns: &'a Turns,
    ) -> Self {
        Self {
            adapters,
            state,
            project,
            turns,
            until: Instant::now() + adapters.limits.call,
            run: Run::NotYet,
            by: None,
            aside: vec![],
        }
    }

    /// Whose answers these are: the copy that was approved as the run began. None if there was no run.
    pub fn by(&self) -> Option<&Approved> {
        self.by.as_ref()
    }

    /// For onod's log: why the run failed, and the end of what the adapter wrote to its error output.
    pub fn notes(&self) -> Vec<String> {
        let failure = match &self.run {
            // That is no failure of anybody.
            Run::NotYet | Run::On { .. } | Run::Done | Run::Failed(Failure::NoAdapter) => None,
            Run::Failed(why) => Some(why.cause().to_string()),
        };
        let aside = String::from_utf8_lossy(&self.aside);
        let aside = aside.trim();
        // Nothing in it may move the cursor of whoever reads the log.
        let aside = (!aside.is_empty()).then(|| {
            let shown = aside.replace(|c: char| c.is_control(), " ");
            format!("it wrote to its error output: {shown}")
        });
        let project = self.project;
        let line = |what| format!("adapter of {project}: {what}");
        failure.into_iter().chain(aside).map(line).collect()
    }
    /// Asks this, and nothing more once an answer has failed.
    pub fn ask<Q: Question>(&mut self, question: &Q) -> Result<Q::Answer, Failure> {
        if matches!(self.run, Run::NotYet) {
            self.run = match self.begin() {
                Ok((program, _turn)) => Run::On { program, _turn },
                Err(why) => Run::Failed(why),
            };
        }
        let answer = match &mut self.run {
            Run::On { program, .. } => {
                exchange(program, question, self.adapters.limits, self.until)
            }
            Run::Failed(why) => return Err(why.clone()),
            Run::NotYet | Run::Done => return Err(Failure::Ended),
        };
        if let Err(why) = &answer {
            self.end();
            self.run = Run::Failed(Failure::After(Box::new(why.clone())));
        }
        answer
    }

    fn begin(&mut self) -> Result<(Program, Turn<'a>), Failure> {
        let turn = self.turns.wait(self.project, self.until);
        let turn = turn.ok_or(Failure::NoTurn)?;
        let approved = self.adapters.approved(self.project);
        let approved = approved.map_err(|error| Failure::Approval(error.to_string()))?;
        let approved = approved.ok_or(Failure::NoAdapter)?;
        // Before each run, and not only as it is set: any process of the user can change the copy.
        check(self.state, self.project, &approved.sha256)?;
        let copy = copy(self.state, self.project, &approved.sha256);
        let program = Program::start(&copy).map_err(|error| Failure::NotRun(error.to_string()))?;
        self.by = Some(approved);
        Ok((program, turn))
    }

    /// Ends the run, if there is one. Whoever waits for its turn is not kept until this call is answered.
    pub fn end(&mut self) {
        if let Run::On { program, .. } = &mut self.run {
            self.aside = program.end();
            self.run = Run::Done;
        }
    }
}

fn exchange<Q: Question>(
    program: &mut Program,
    question: &Q,
    limits: Limits,
    end_of_call: Instant,
) -> Result<Q::Answer, Failure> {
    // Nobody can guess it, so an answer from before the question has another one.
    let id = new_id().map_err(|error| Failure::NotRun(error.to_string()))?;
    let line = asked(&id, question).map_err(Failure::NotRun)?;
    let until = (Instant::now() + limits.question).min(end_of_call);
    let said = program
        .exchange(&line, until)
        .map_err(|failure| match failure {
            Failure::TooSlow if until == end_of_call => Failure::OutOfTime,
            other => other,
        })?;
    Ok(answer_to::<Q>(&id, &said)?)
}
