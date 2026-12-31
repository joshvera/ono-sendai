//! A project's adapter: the program that a person has set for it, and that says what only the project knows (RFD 0016, section 10). The
//! rules are `Approval` and `Runs` in `specs/handoff-adapter.spock`, and `Asking` in `specs/handoff-answers.spock`.
//!
//! With `ono handoff adapter set` an administrator keeps a copy of the program, in a folder that only root can write to, and writes down
//! its digest. onod runs that copy and nothing else, once for each call of `status` or `pending`. No request to onod sets one.
//!
//! onod can only start a program by its path, some time after it has looked at the file. So the look protects nobody from whoever can
//! exchange the file in between. What does is the owner of the folder.
mod program;

use crate::{
    admin::{AdminFile, is_foreign, is_of_the_system, only_of},
    engine::new_id,
};
use ono_handoff::{
    adapter::{NoAnswer, Question, answer_to, asked},
    names::{Digest, ProjectId},
};
use program::Program;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsStr,
    fmt,
    fs::OpenOptions,
    io::{self, ErrorKind, Read},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The system's own folders. The person's `PATH` is in a file that any process of the user can write.
const PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Of a program, in bytes. onod reads all of it before each run.
pub const LARGEST: u64 = 128 * 1024 * 1024;

/// How often onod looks whether anybody still waits for the answer.
const GLANCE: Duration = Duration::from_millis(200);

/// How long an answer may take, how long the project may take for all of its answers and the wait for its turn, and how long a call may
/// take from its beginning, with what ono is asked.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub question: Duration,
    pub call: Duration,
    pub with_ono: Duration,
}
impl Limits {
    /// Codex waits 60 seconds for a tool. `ono mcp` gives up shortly before that, and onod before `ono mcp`.
    pub const USUAL: Self = Self {
        question: Duration::from_secs(5),
        call: Duration::from_secs(30),
        with_ono: Duration::from_secs(50),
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
    pub fn limits(&self) -> Limits {
        self.limits
    }

    fn owner(&self) -> u32 {
        match self.place {
            Place::ThisMachine => 0,
            Place::In { owner, .. } => owner,
        }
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

    /// The folder with the copies of this project's adapters, beside its approval. They run there, and nobody but an administrator can
    /// put anything beside them, such as a library that a program would load.
    fn folder(&self, project: &ProjectId) -> PathBuf {
        self.file(project).with_extension("")
    }

    /// Where an administrator keeps the copy with this digest.
    pub fn copy(&self, project: &ProjectId, sha256: &Digest) -> PathBuf {
        self.folder(project).join(sha256.as_str())
    }

    /// The copy, if it is what was approved, and stays so until it has started: nobody but an administrator can change it, its folder,
    /// or the program that reads it if it is a script.
    pub fn whole(&self, project: &ProjectId, sha256: &Digest) -> Result<PathBuf, Failure> {
        let copy = self.copy(project, sha256);
        let unusable = |error: io::Error| match error.kind() {
            ErrorKind::NotFound => Failure::Gone,
            _ if is_foreign(&error) => {
                Failure::OthersCanChange("onod's copy of the project's adapter".into())
            }
            _ => Failure::Damaged,
        };
        // Whoever can write to this one can exchange the whole folder.
        let approvals = self.file(project);
        let approvals = approvals.parent().ok_or(Failure::Gone)?;
        only_of(self.owner(), approvals).map_err(unusable)?;
        let mut file = AdminFile::at(copy.clone(), self.owner())
            .open()
            .map_err(unusable)?;
        let mut start = vec![];
        let read = file.by_ref().take(FIRST_LINE).read_to_end(&mut start);
        read.map_err(unusable)?;
        let found = digest_of(start.chain(file)).map_err(unusable)?;
        if found != *sha256 {
            return Err(Failure::Damaged);
        }
        check_interpreter(&start)?;
        Ok(copy)
    }
}

// ─── The programs ────────────────────────────────────────────────────────────

/// The system looks no further for the program that a script names.
const FIRST_LINE: u64 = 512;

/// A script is only what its interpreter reads. If others can exchange that one, they choose what runs.
///
/// This is about the program that the system starts, and no more. What this loads or calls by itself is up to whoever wrote it.
pub fn check_interpreter(program: &[u8]) -> Result<(), Failure> {
    let Some(line) = program.strip_prefix(b"#!") else {
        return Ok(());
    };
    let line = line.split(|byte| *byte == b'\n').next().unwrap_or(line);
    let mut words = line.split(u8::is_ascii_whitespace);
    let name = words.find(|word| !word.is_empty()).unwrap_or_default();
    match is_of_the_system(Path::new(OsStr::from_bytes(name))) {
        Ok(true) => Ok(()),
        // Nor can others put one there. The start of the program says so.
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(false) | Err(_) => {
            let name = String::from_utf8_lossy(name);
            let what = format!("{}, which runs the project's adapter", name.escape_debug());
            Err(Failure::OthersCanChange(what))
        }
    }
}

/// Opens a program of a person's, if it is a file and no link. Whoever owns it can change it at any time.
fn open(path: &Path) -> io::Result<impl Read> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path);
    let file = file.map_err(|error| match error.raw_os_error() {
        Some(libc::ELOOP) => io::Error::other("it is a link. Name the file itself"),
        _ => error,
    })?;
    let found = file.metadata()?;
    if !found.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    // It can still grow, so whoever reads it counts for itself.
    if found.len() > LARGEST {
        return Err(too_large());
    }
    Ok(file)
}

/// What is in this file. For whoever has it approved, and reads it only this once.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    open(path)?.take(LARGEST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        return Err(too_large());
    }
    Ok(bytes)
}

/// The digest of what is in this file now. For whoever compares it with an approval.
pub fn digest(path: &Path) -> io::Result<Digest> {
    digest_of(open(path)?)
}

/// It keeps nothing of what it reads, and does not read on for ever.
fn digest_of(program: impl Read) -> io::Result<Digest> {
    let mut program = program.take(LARGEST + 1);
    let digest = Digest::of_all(&mut program)?;
    if program.limit() == 0 {
        return Err(too_large());
    }
    Ok(digest)
}

fn too_large() -> io::Error {
    let most = LARGEST / 1024 / 1024;
    io::Error::new(
        ErrorKind::FileTooLarge,
        format!("it is larger than {most} MB"),
    )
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

    /// Until it comes, the time is over, or nobody waits for the answer any more.
    fn wait<'a>(
        &'a self,
        project: &'a ProjectId,
        until: Instant,
        is_waited_for: &dyn Fn() -> bool,
    ) -> Result<Turn<'a>, Failure> {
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
            let failure = if left.is_zero() {
                Some(Failure::NoTurn)
            } else if !is_waited_for() {
                Some(Failure::NobodyWaits)
            } else {
                None
            };
            if let Some(failure) = failure {
                // The turn takes the lock as it is dropped.
                drop(lines);
                return Err(failure);
            }
            let waited = self.moved.wait_timeout(lines, left.min(GLANCE));
            (lines, _) = waited.unwrap_or_else(PoisonError::into_inner);
        }
        Ok(turn)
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
    /// This, which would run, is not only an administrator's.
    OthersCanChange(String),
    NotRun(String),
    /// Others had the adapter all the time.
    NoTurn,
    /// Whoever asked has hung up.
    NobodyWaits,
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
            Self::OthersCanChange(what) => {
                return write!(
                    f,
                    "others than an administrator can change {what}, so it is not run"
                );
            }
            Self::NotRun(why) => {
                return write!(f, "the project's adapter cannot be run: {why}");
            }
            Self::NobodyWaits => "nobody waits for the answer any more",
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
    project: &'a ProjectId,
    turns: &'a Turns,
    is_waited_for: &'a dyn Fn() -> bool,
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
    /// Its time counts from now on. `is_waited_for` says whether anybody will still read the answer. It must not wait for anything.
    pub fn new(
        adapters: &'a ProjectAdapters,
        project: &'a ProjectId,
        turns: &'a Turns,
        is_waited_for: &'a dyn Fn() -> bool,
    ) -> Self {
        Self {
            adapters,
            project,
            turns,
            is_waited_for,
            until: Instant::now() + adapters.limits.call,
            run: Run::NotYet,
            by: None,
            aside: vec![],
        }
    }

    /// The call that this is for is over then, however much time the project would have.
    pub fn within(self, until: Instant) -> Self {
        Self {
            until: self.until.min(until),
            ..self
        }
    }

    /// Whose answers these are: the copy that was approved as the run began. None if there was no run.
    pub fn by(&self) -> Option<&Approved> {
        self.by.as_ref()
    }

    /// For onod's log: why the run failed, and the end of what the adapter wrote to its error output.
    pub fn notes(&self) -> Vec<String> {
        let failure = match &self.run {
            Run::NotYet | Run::On { .. } | Run::Done => None,
            Run::Failed(why) => match why.cause() {
                // That is no failure of anybody.
                Failure::NoAdapter | Failure::NobodyWaits => None,
                cause => Some(cause.to_string()),
            },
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
                let limits = self.adapters.limits;
                exchange(program, question, limits, self.until, self.is_waited_for)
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
        let turn = self
            .turns
            .wait(self.project, self.until, self.is_waited_for)?;
        // It can have come only because the caller before this one is gone too.
        if !(self.is_waited_for)() {
            return Err(Failure::NobodyWaits);
        }
        let approved = self.adapters.approved(self.project);
        let approved = approved.map_err(|error| Failure::Approval(error.to_string()))?;
        let approved = approved.ok_or(Failure::NoAdapter)?;
        // Before each run, and not only as it is set: an administrator can have changed something by hand.
        let copy = self.adapters.whole(self.project, &approved.sha256)?;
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
    is_waited_for: &dyn Fn() -> bool,
) -> Result<Q::Answer, Failure> {
    // Nobody can guess it, so an answer from before the question has another one.
    let id = new_id().map_err(|error| Failure::NotRun(error.to_string()))?;
    let line = asked(&id, question).map_err(Failure::NotRun)?;
    let until = (Instant::now() + limits.question).min(end_of_call);
    let said = program
        .exchange(&line, until, is_waited_for)
        .map_err(|failure| match failure {
            Failure::TooSlow if until == end_of_call => Failure::OutOfTime,
            other => other,
        })?;
    Ok(answer_to::<Q>(&id, &said)?)
}
