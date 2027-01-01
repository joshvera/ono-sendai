//! Replays `specs/handoff-store.spock` against the real store, for `spock test`.
//!
//! Each writer is a process of its own that calls `publish`. It finds this program as its `git`, which asks before it does anything.
//! So every git can be held, let go or killed at the step that the model names, and it goes on without its writer.
//!
//! This keeps only what the model has beside the store: the requests that were noted, what the product says, and who was told
//! what. Everything else is read from the repository, and not by the code that is tested.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use ono_handoff::facts::{ActionFact, ContentFact, Observed, ProductFacts, WorkFact};
use ono_handoff::git::{GitStore, Published, ref_of};
use ono_handoff::names::{Position, Revision, SessionAddress, Timestamp};
use ono_handoff::pending::{State, rebuild};
use ono_handoff::record::{self, ContentRef, Contents, How as Made, Record};
use ono_handoff::store::{self, PublishError, Receipt, Store, Tip, Wake};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const SOCKET: &str = "HANDOFF_DRIVE_SOCKET";
const GIT: &str = "HANDOFF_DRIVE_GIT";
const HOOKS: &str = "HANDOFF_DRIVE_HOOKS";

// ─── As the model has it ─────────────────────────────────────────────────────

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Maybe<T> {
    None,
    Some(T),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Task {
    One,
    Two,
}
const TASKS: [Task; 2] = [Task::One, Task::Two];

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Text {
    This,
    That,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum How {
    AsItWasMade,
    Otherwise,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Start {
    id: u32,
    against: u32,
    how: How,
}

#[derive(Clone, Copy, Debug, Deserialize)]
enum Edit {
    Keeps,
    Adds,
    AddsLate,
    AddsInFront,
    Swaps,
    Changes,
    Loses,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Body {
    text: Text,
    starts: Vec<Start>,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Entry {
    task: Task,
    operation: String,
    body: Body,
}

type History = Vec<Entry>;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Request {
    task: Task,
    expected: History,
    entry: Entry,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Git {
    request: Request,
    n: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
enum Step {
    Rests,
    Writes,
    Waits(u32),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Work {
    Open,
    Unsaid,
    Over,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Why {
    Broken,
    Lost,
    Diverged,
}

#[derive(Clone, Debug, Serialize)]
enum Answer {
    Nothing,
    At(History),
    Held(Why),
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Shown {
    Absent,
    Pending(u32),
    Unknown(u32),
    IsHeld(Why),
}

#[derive(Clone, Debug, Serialize)]
enum Told {
    Silence,
    Read(Answer),
    View(Vec<(Task, Shown)>),
    Receipt(u32),
    Stale(u32),
    Reused(u32),
    LostStart,
    ChangedStart,
    MovedStart,
    LateStart,
    Trouble(Why),
    NotPublished,
    Unsure,
}

#[derive(Serialize)]
struct View {
    refs: Vec<(Task, History)>,
    objects: BTreeSet<History>,
    broken: BTreeSet<Task>,
    locked: BTreeSet<Task>,
    requests: Vec<(String, Maybe<Request>)>,
    steps: Vec<(String, Step)>,
    gits: Vec<Git>,
    work: Vec<(Task, Work)>,
    word_before: Vec<(Task, Work)>,
    cache: BTreeSet<Task>,
    known: Vec<(Task, BTreeSet<History>)>,
    told: Told,
    power_failures: u32,
    damages: u32,
}

fn why(trouble: &store::Trouble) -> Result<Why> {
    match trouble {
        store::Trouble::Broken { .. } => Ok(Why::Broken),
        store::Trouble::Lost { .. } => Ok(Why::Lost),
        store::Trouble::Diverged(_) => Ok(Why::Diverged),
        other => Err(format!("the model knows no such trouble: {other:?}").into()),
    }
}

fn continues(history: &[Entry], start: &[Entry]) -> bool {
    history.starts_with(start)
}

/// The longest histories that somebody was told of.
fn told_of(known: &mut BTreeSet<History>, history: &History) {
    if history.is_empty() || known.iter().any(|other| continues(other, history)) {
        return;
    }
    known.retain(|other| !continues(history, other));
    known.insert(history.clone());
}

fn edited(before: &[Start], revision: u32, edit: Edit) -> Option<Vec<Start>> {
    let new = Start {
        id: u32::try_from(before.len()).ok()? + 1,
        against: revision,
        how: How::AsItWasMade,
    };
    let mut starts = before.to_vec();
    match edit {
        Edit::Keeps => {}
        Edit::Adds => starts.push(new),
        Edit::AddsLate => starts.push(Start {
            against: revision.checked_sub(1).filter(|against| *against > 0)?,
            ..new
        }),
        Edit::AddsInFront => {
            starts.first()?;
            starts.insert(0, new);
        }
        Edit::Swaps => {
            starts.get(1)?;
            starts.swap(0, 1);
        }
        Edit::Changes => starts.first_mut()?.how = How::Otherwise,
        Edit::Loses => {
            starts.first()?;
            starts.remove(0);
        }
    }
    Some(starts)
}

// ─── And as the crate has it ─────────────────────────────────────────────────

fn task(task: Task) -> Result<record::Task> {
    // They differ in the project alone, and there only by what a disk may not tell apart.
    let project = match task {
        Task::One => "Project",
        Task::Two => "project",
    };
    Ok(record::Task {
        project: project.try_into()?,
        scope: "task".try_into()?,
    })
}

/// The digest does not matter here: nobody looks at the contents.
fn content(name: &str) -> Result<ContentRef> {
    Ok(ContentRef {
        locator: name.try_into()?,
        sha256: "0".repeat(64).as_str().try_into()?,
    })
}

fn made(body: &Body) -> Result<Contents> {
    let session: SessionAddress = "h:session-a".try_into()?;
    let mut starts = Vec::new();
    for start in &body.starts {
        let request = format!("request-{}-{:?}", start.id, start.how);
        starts.push(record::Start {
            late: None,
            id: format!("{}", start.id).as_str().try_into()?,
            against: Revision::new(start.against).ok_or("no revision")?,
            how: Made::Prompt {
                session: session.clone(),
                request: request.as_str().try_into()?,
            },
        });
    }
    Ok(Contents {
        owner: "lead".to_owned().try_into()?,
        decision: content("decision")?,
        acceptance: content(&format!("{:?}", body.text))?,
        evidence: vec![],
        starts,
    })
}

/// The other way round.
fn entry(of: Task, published: &Published, record: &Record) -> Result<Entry> {
    let contents = record.contents();
    let mut starts = Vec::new();
    for start in &contents.starts {
        let Made::Prompt { request, .. } = &start.how else {
            return Err("only prompts are asked for".into());
        };
        starts.push(Start {
            id: start.id.as_str().parse()?,
            against: start.against.get(),
            how: if request.as_str().ends_with("Otherwise") {
                How::Otherwise
            } else {
                How::AsItWasMade
            },
        });
    }
    let text = match contents.acceptance.locator.as_str() {
        "This" => Text::This,
        _ => Text::That,
    };
    let operation = published.operation.as_str();
    Ok(Entry {
        task: of,
        operation: operation.trim_start_matches("operation-").to_owned(),
        body: Body { text, starts },
    })
}

/// When the readers begin. What the product says is asked for later than that, or before.
const BEGAN: Timestamp = Timestamp(10);

/// The product's word on the work, and nothing else.
struct Word {
    work: BTreeMap<record::Task, Work>,
    is_old: bool,
}

impl ProductFacts for Word {
    fn content(&self, _: &record::Task, _: &ContentRef) -> Observed<ContentFact> {
        self.at(ContentFact::Unknown)
    }
    fn start(&self, _: &record::Task, _: &record::Start) -> Vec<Observed<ActionFact>> {
        vec![]
    }
    fn work(&self, record: &Record) -> Observed<WorkFact> {
        self.at(match self.work.get(record.task()) {
            Some(Work::Open) => WorkFact::Open,
            Some(Work::Over) => WorkFact::Over,
            Some(Work::Unsaid) | None => WorkFact::Unknown,
        })
    }
}

impl Word {
    fn at<T>(&self, fact: T) -> Observed<T> {
        let at = Timestamp(if self.is_old { BEGAN.0 } else { BEGAN.0 + 1 });
        Observed {
            fact,
            asked_at: at,
            answered_at: at,
        }
    }
}

// ─── The processes of a writer ───────────────────────────────────────────────

/// What this program is asked by those that it has started.
#[derive(Deserialize, Serialize)]
enum Message {
    /// A git of a writer, before it does anything.
    Git { pid: u32, args: Vec<String> },
    /// `publish` has returned.
    Answer(Outcome),
}

/// [`PublishError`] is not made to be sent.
#[derive(Deserialize, Serialize)]
enum Outcome {
    Receipt(Receipt),
    Stale(Tip),
    Reused(Tip),
    LostStart,
    ChangedStart,
    MovedStart,
    LateStart,
    Broken,
    Lost,
    Diverged,
    NotPublished,
    Unsure,
    Other(String),
}

fn send(stream: &mut UnixStream, value: &impl Serialize) -> Result<()> {
    writeln!(stream, "{}", serde_json::to_string(value)?)?;
    Ok(())
}

fn receive(stream: &UnixStream) -> io::Result<String> {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(line.trim_end().to_owned())
}

/// The process that publishes.
fn write_one(repository: &Path, request: &Path) -> Result<()> {
    let request: store::Request = serde_json::from_slice(&fs::read(request)?)?;
    let opened = GitStore::open(repository).map_err(PublishError::Trouble);
    let outcome = match opened.and_then(|store| store.publish(&request)) {
        Ok(receipt) => Outcome::Receipt(receipt),
        Err(PublishError::Stale(tip)) => Outcome::Stale(tip),
        Err(PublishError::OperationReused(tip)) => Outcome::Reused(tip),
        Err(PublishError::LostStart(_)) => Outcome::LostStart,
        Err(PublishError::ChangedStart(_)) => Outcome::ChangedStart,
        Err(PublishError::MovedStart(_)) => Outcome::MovedStart,
        Err(PublishError::LateStart(_)) => Outcome::LateStart,
        Err(PublishError::NotPublished(_)) => Outcome::NotPublished,
        Err(PublishError::Unsure(_)) => Outcome::Unsure,
        Err(PublishError::Trouble(store::Trouble::Broken { .. })) => Outcome::Broken,
        Err(PublishError::Trouble(store::Trouble::Lost { .. })) => Outcome::Lost,
        Err(PublishError::Trouble(store::Trouble::Diverged(_))) => Outcome::Diverged,
        Err(other) => Outcome::Other(other.to_string()),
    };
    let mut driver = UnixStream::connect(std::env::var_os(SOCKET).ok_or("no socket")?)?;
    send(&mut driver, &Message::Answer(outcome))
}

/// The `git` of a writer.
fn be_git(args: Vec<String>) -> Result<i32> {
    let var = |name: &str| std::env::var_os(name).ok_or("this is not run by a drive");
    let mut driver = UnixStream::connect(var(SOCKET)?)?;
    let message = Message::Git {
        pid: std::process::id(),
        args: args.clone(),
    };
    send(&mut driver, &message)?;
    let mut command = Command::new(var(GIT)?);
    match receive(&driver)?.as_str() {
        "pass" => return Err(command.args(args).exec().into()),
        "go" => {
            command.args(args);
        }
        // It is killed once it holds the lock. A setting that comes later wins.
        "lock" => {
            let mut hooks = OsString::from("core.hooksPath=");
            hooks.push(var(HOOKS)?);
            let at = args.iter().position(|arg| arg == "update-ref");
            let (settings, rest) = args.split_at(at.ok_or("no update of a ref")?);
            command.args(settings).arg("-c").arg(hooks).args(rest);
        }
        // The driver has no use for it any more.
        _ => return Ok(1),
    }
    let status = command.status()?;
    // Its writer may be dead, but it is not alone.
    writeln!(driver, "ended")?;
    // If it is to be killed, that happens now.
    receive(&driver)?;
    Ok(status.code().unwrap_or(1))
}

/// A git that waits for the driver.
struct Held {
    pid: u32,
    gate: UnixStream,
    args: Vec<String>,
}

struct Writer {
    process: Child,
    /// None while its own git is held as one of the gits.
    held: Option<Held>,
    step: Step,
    /// It did not look again. No writer may do that, and the spec has to say so.
    early: Option<Outcome>,
}

// ─── The driver ──────────────────────────────────────────────────────────────

struct Driver {
    dir: PathBuf,
    git: PathBuf,
    has_readers: bool,
    listener: UnixListener,
    store: GitStore,
    /// The history that each commit stands for, and what a tip of it is.
    commits: BTreeMap<String, (History, Tip)>,
    broken: BTreeSet<Task>,
    requests: BTreeMap<String, Request>,
    writers: BTreeMap<String, Writer>,
    gits: BTreeMap<Git, Held>,
    work: BTreeMap<Task, Work>,
    word_before: BTreeMap<Task, Work>,
    cache: BTreeSet<Task>,
    known: BTreeMap<Task, BTreeSet<History>>,
    told: Told,
    power_failures: u32,
    damages: u32,
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop_all();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn which_git() -> Result<PathBuf> {
    let path = std::env::var_os("PATH").ok_or("no PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|file| file.is_file())
        .ok_or_else(|| "no git".into())
}

impl Driver {
    fn new(has_readers: bool) -> Result<Self> {
        // The name of a socket has to be short.
        let base = std::env::temp_dir();
        let mut n = 0;
        let dir = loop {
            let dir = base.join(format!("handoff-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => n += 1,
                made => break made.map(|()| dir)?,
            }
        };
        let git = which_git()?;
        let repository = dir.join("store.git");
        let made = Command::new(&git)
            .args(["init", "--quiet", "--bare", "--object-format=sha1"])
            .arg(&repository)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()?;
        if !made.success() {
            return Err("git init failed".into());
        }
        fs::create_dir(dir.join("bin"))?;
        symlink(std::env::current_exe()?, dir.join("bin/git"))?;
        fs::create_dir(dir.join("hooks"))?;
        let hook = dir.join("hooks/reference-transaction");
        let text = "#!/bin/sh\n[ \"$1\" = prepared ] && kill -9 $PPID\ncat >/dev/null\n";
        fs::write(&hook, text)?;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
        let listener = UnixListener::bind(dir.join("socket"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            store: GitStore::open(&repository)?,
            dir,
            git,
            has_readers,
            listener,
            commits: BTreeMap::new(),
            broken: BTreeSet::new(),
            requests: BTreeMap::new(),
            writers: BTreeMap::new(),
            gits: BTreeMap::new(),
            work: TASKS.map(|task| (task, Work::Open)).into(),
            word_before: TASKS.map(|task| (task, Work::Open)).into(),
            cache: BTreeSet::new(),
            known: TASKS.map(|task| (task, BTreeSet::new())).into(),
            told: Told::Silence,
            power_failures: 0,
            damages: 0,
        })
    }

    fn repository(&self) -> PathBuf {
        self.dir.join("store.git")
    }

    fn file_of(&self, task_: Task) -> Result<PathBuf> {
        Ok(self.repository().join(ref_of(&task(task_)?)))
    }

    fn lock_of(&self, task: Task) -> Result<PathBuf> {
        let mut file = self.file_of(task)?.into_os_string();
        file.push(".lock");
        Ok(file.into())
    }

    /// Without the crate.
    fn ask_git(&self, args: &[&str]) -> Result<Vec<u8>> {
        let output = Command::new(&self.git)
            .arg("--git-dir")
            .arg(self.repository())
            .args(args)
            .output()?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).into_owned();
            return Err(format!("git {args:?}: {reason}").into());
        }
        Ok(output.stdout)
    }

    fn part<T: DeserializeOwned>(&self, commit: &str, name: &str) -> Result<T> {
        let bytes = self.ask_git(&["cat-file", "blob", &format!("{commit}:{name}")])?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Reads a new commit. Those before it are known.
    fn learn(&mut self, commit: &str) -> Result<()> {
        if self.commits.contains_key(commit) {
            return Ok(());
        }
        let text = String::from_utf8(self.ask_git(&["cat-file", "commit", commit])?)?;
        let parent = text.lines().find_map(|line| line.strip_prefix("parent "));
        let mut history = match parent {
            Some(parent) => {
                let (history, _) = self.commits.get(parent).ok_or("an unknown parent")?;
                history.clone()
            }
            None => vec![],
        };
        let published: Published = self.part(commit, "operation.json")?;
        let record: Record = self.part(commit, "record.json")?;
        let of = TASKS
            .into_iter()
            .find(|one| task(*one).is_ok_and(|task| task == *record.task()))
            .ok_or("no such task")?;
        history.push(entry(of, &published, &record)?);
        let tip = Tip {
            revision: record.revision(),
            record: published.record,
            position: Position::try_from(commit)?,
        };
        self.commits.insert(commit.to_owned(), (history, tip));
        Ok(())
    }

    fn at(&self, commit: &str) -> Result<History> {
        let (history, _) = self.commits.get(commit).ok_or("an unknown commit")?;
        Ok(history.clone())
    }

    fn tip_of(&self, history: &[Entry]) -> Result<Option<&Tip>> {
        if history.is_empty() {
            return Ok(None);
        }
        let mut all = self.commits.values();
        let found = all.find(|(other, _)| other == history);
        Ok(Some(&found.ok_or("no such commit")?.1))
    }

    fn chain(&self, task: Task) -> Result<History> {
        match fs::read_to_string(self.file_of(task)?) {
            Ok(id) => self.at(id.trim_end()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(vec![]),
            Err(error) => Err(error.into()),
        }
    }

    // ─── Writers ─────────────────────────────────────────────────────────────

    fn message(&mut self) -> Result<(UnixStream, Message)> {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false)?;
                    let message = serde_json::from_str(&receive(&stream)?)?;
                    return Ok((stream, message));
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
            if Instant::now() > until {
                return Err("a writer says nothing".into());
            }
            sleep(Duration::from_micros(200));
        }
    }

    /// Lets a writer go on until it starts this kind of git, which is held then, or until it has its answer.
    fn run_until(&mut self, kind: &str) -> Result<std::result::Result<Held, Outcome>> {
        loop {
            let (mut gate, message) = self.message()?;
            match message {
                Message::Answer(outcome) => return Ok(Err(outcome)),
                Message::Git { pid, args } if args.iter().any(|arg| arg == kind) => {
                    return Ok(Ok(Held { pid, gate, args }));
                }
                Message::Git { .. } => writeln!(gate, "pass")?,
            }
        }
    }

    fn start(&self, name: &str) -> Result<Child> {
        let noted = self.dir.join(name);
        let request = &self.requests[name];
        let real = store::Request {
            task: task(request.task)?,
            operation: format!("operation-{}", request.entry.operation)
                .as_str()
                .try_into()?,
            expected: self.tip_of(&request.expected)?.cloned(),
            next: made(&request.entry.body)?,
        };
        fs::write(&noted, serde_json::to_vec(&real)?)?;
        let mut path = self.dir.join("bin").into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        Ok(Command::new(std::env::current_exe()?)
            .arg("writer")
            .arg(self.repository())
            .arg(noted)
            .env("PATH", path)
            .env(SOCKET, self.dir.join("socket"))
            .env(GIT, &self.git)
            .env(HOOKS, self.dir.join("hooks"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?)
    }

    fn looks(&mut self, name: &str) -> Result<bool> {
        let Some(request) = self.requests.get(name).cloned() else {
            return Ok(false);
        };
        match self.writers.remove(name) {
            // Before it writes anything.
            None => {
                let process = self.start(name)?;
                match self.run_until("hash-object")? {
                    Ok(held) => {
                        let writer = Writer {
                            process,
                            held: Some(held),
                            step: Step::Writes,
                            early: None,
                        };
                        self.writers.insert(name.to_owned(), writer);
                        self.told = Told::Silence;
                    }
                    Err(outcome) => self.is_told(name, &request, process, outcome)?,
                }
            }
            Some(Writer {
                process,
                early: Some(outcome),
                ..
            }) => self.is_told(name, &request, process, outcome)?,
            // Its git has ended, and it is about to look again.
            Some(Writer {
                process,
                held: Some(mut held),
                step: Step::Waits(_),
                ..
            }) => {
                writeln!(held.gate, "pass")?;
                match self.run_until("hash-object")? {
                    Ok(_) => return Err("it writes twice".into()),
                    Err(outcome) => self.is_told(name, &request, process, outcome)?,
                }
            }
            Some(writer) => {
                self.writers.insert(name.to_owned(), writer);
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_told(
        &mut self,
        name: &str,
        request: &Request,
        mut process: Child,
        outcome: Outcome,
    ) -> Result<()> {
        process.wait()?;
        let is_final = !matches!(
            outcome,
            Outcome::NotPublished
                | Outcome::Unsure
                | Outcome::Broken
                | Outcome::Lost
                | Outcome::Diverged
        );
        self.told = match outcome {
            Outcome::Receipt(receipt) => {
                let history = self.at(receipt.tip.position.as_str())?;
                let known = self.known.entry(request.task).or_default();
                told_of(known, &history);
                if self.has_readers {
                    self.cache.insert(request.task);
                }
                Told::Receipt(receipt.tip.revision.get())
            }
            Outcome::Stale(tip) => Told::Stale(tip.revision.get()),
            Outcome::Reused(tip) => Told::Reused(tip.revision.get()),
            Outcome::LostStart => Told::LostStart,
            Outcome::ChangedStart => Told::ChangedStart,
            Outcome::MovedStart => Told::MovedStart,
            Outcome::LateStart => Told::LateStart,
            Outcome::Broken => Told::Trouble(Why::Broken),
            Outcome::Lost => Told::Trouble(Why::Lost),
            Outcome::Diverged => Told::Trouble(Why::Diverged),
            Outcome::NotPublished => Told::NotPublished,
            Outcome::Unsure => Told::Unsure,
            Outcome::Other(reason) => return Err(reason.into()),
        };
        if is_final {
            self.requests.remove(name);
        }
        Ok(())
    }

    /// Up to the point where its git would move the ref.
    fn writes(&mut self, name: &str) -> Result<bool> {
        let (Some(request), Some(writer)) =
            (self.requests.get(name).cloned(), self.writers.get_mut(name))
        else {
            return Ok(false);
        };
        let (Step::Writes, Some(held)) = (writer.step, writer.held.as_mut()) else {
            return Ok(false);
        };
        writeln!(held.gate, "pass")?;
        writer.held = None;
        let held = match self.run_until("update-ref")? {
            Ok(held) => held,
            Err(_) => return Err("it has an answer before it moved the ref".into()),
        };
        // `update-ref --no-deref <ref> <new> [<old>]`
        let at = held.args.iter().position(|arg| arg == "update-ref");
        let commit = at.and_then(|at| held.args.get(at + 3)).cloned();
        self.learn(&commit.ok_or("it names no commit")?)?;
        let is_used = |n: u32| {
            let is_mine = |other: &str| self.requests.get(other) == Some(&request);
            self.gits
                .keys()
                .any(|git| git.request == request && git.n == n)
                || self
                    .writers
                    .iter()
                    .any(|(other, writer)| writer.step == Step::Waits(n) && is_mine(other))
        };
        let n = (1..).find(|n| !is_used(*n)).ok_or("no number is left")?;
        self.gits.insert(Git { request, n }, held);
        if let Some(writer) = self.writers.get_mut(name) {
            writer.step = Step::Waits(n);
        }
        self.told = Told::Silence;
        Ok(true)
    }

    /// Whoever waits for this git starts to look again, and is held there.
    fn is_over(&mut self, git: &Git) -> Result<()> {
        let waits = |(name, writer): &(&String, &Writer)| {
            writer.step == Step::Waits(git.n) && self.requests.get(*name) == Some(&git.request)
        };
        let name = self
            .writers
            .iter()
            .find(waits)
            .map(|(name, _)| name.clone());
        if let Some(name) = name {
            let next = self.run_until("for-each-ref")?;
            if let Some(writer) = self.writers.get_mut(&name) {
                match next {
                    Ok(held) => writer.held = Some(held),
                    Err(outcome) => writer.early = Some(outcome),
                }
            }
        }
        self.told = Told::Silence;
        Ok(())
    }

    fn moves(&mut self, git: &Git) -> Result<bool> {
        let Some(mut held) = self.gits.remove(git) else {
            return Ok(false);
        };
        writeln!(held.gate, "go")?;
        if receive(&held.gate)? != "ended" {
            return Err("a git was lost".into());
        }
        drop(held);
        self.is_over(git)?;
        Ok(true)
    }

    fn is_killed(&mut self, git: &Git, leaves_a_lock: bool) -> Result<bool> {
        let Some(held) = self.gits.remove(git) else {
            return Ok(false);
        };
        self.kill(held, leaves_a_lock.then_some(git.request.task))?;
        self.is_over(git)?;
        Ok(true)
    }

    /// With a lock, the real git is killed while it holds one. If it did not come so far, since the ref had moved or there was a
    /// lock already, it could still have been killed when it did.
    fn kill(&self, mut held: Held, locks: Option<Task>) -> Result<()> {
        if let Some(task) = locks {
            writeln!(held.gate, "lock")?;
            if receive(&held.gate)? != "ended" {
                return Err("a git was lost".into());
            }
            let lock = self.lock_of(task)?;
            if !lock.exists() {
                fs::create_dir_all(lock.parent().ok_or("no directory")?)?;
                fs::write(lock, "")?;
            }
        }
        let pid = held.pid.to_string();
        Command::new("kill").args(["-9", &pid]).status()?;
        Ok(())
    }

    fn dies(&mut self, name: &str) -> Result<bool> {
        let Some(mut writer) = self.writers.remove(name) else {
            return Ok(false);
        };
        writer.process.kill()?;
        writer.process.wait()?;
        self.told = Told::Silence;
        Ok(true)
    }

    fn stop_all(&mut self) {
        for (_, mut writer) in std::mem::take(&mut self.writers) {
            let _ = writer.process.kill();
            let _ = writer.process.wait();
        }
        for (_, held) in std::mem::take(&mut self.gits) {
            let _ = self.kill(held, None);
        }
    }

    // ─── The rest of the model ───────────────────────────────────────────────

    fn asks(
        &mut self,
        name: &str,
        of: Task,
        operation: String,
        text: Text,
        edit: Edit,
    ) -> Result<bool> {
        if self.requests.contains_key(name) {
            return Ok(false);
        }
        let expected = self.chain(of)?;
        let before = expected.last().map_or(&[][..], |last| &last.body.starts);
        let revision = u32::try_from(expected.len())? + 1;
        let Some(starts) = edited(before, revision, edit) else {
            return Ok(false);
        };
        let entry = Entry {
            task: of,
            operation,
            body: Body { text, starts },
        };
        let request = Request {
            task: of,
            expected,
            entry,
        };
        self.requests.insert(name.to_owned(), request);
        self.told = Told::Silence;
        Ok(true)
    }

    fn wakes(&self, of: Task, histories: &[History]) -> Result<Vec<Wake>> {
        let mut wakes = Vec::new();
        for history in histories {
            if let Some(tip) = self.tip_of(history)? {
                wakes.push(Wake {
                    task: task(of)?,
                    revision: tip.revision,
                    record: tip.record.clone(),
                });
            }
        }
        Ok(wakes)
    }

    fn reads(&mut self, of: Task, histories: &[History]) -> Result<bool> {
        let wakes = self.wakes(of, histories)?;
        self.told = Told::Read(match self.store.read(&task(of)?, &wakes, BEGAN) {
            Ok(latest) => {
                let history = self.at(latest.tip.position.as_str())?;
                let (_, tip) = &self.commits[latest.tip.position.as_str()];
                if latest.tip != *tip || latest.record.revision() != tip.revision {
                    return Err("the record is not that of the tip".into());
                }
                told_of(self.known.entry(of).or_default(), &history);
                Answer::At(history)
            }
            Err(store::Trouble::Nothing) => Answer::Nothing,
            Err(trouble) => Answer::Held(why(&trouble)?),
        });
        Ok(true)
    }

    fn lists(&mut self, has_wakes: bool, is_old: bool) -> Result<bool> {
        let mut wakes = Vec::new();
        for (of, known) in &self.known {
            if has_wakes {
                let known: Vec<History> = known.iter().cloned().collect();
                wakes.extend(self.wakes(*of, &known)?);
            }
        }
        let words = if is_old {
            &self.word_before
        } else {
            &self.work
        };
        let mut work = BTreeMap::new();
        for (of, word) in words {
            work.insert(task(*of)?, *word);
        }
        let found = rebuild(&self.store, &wakes, &Word { work, is_old }, BEGAN)?;
        if !found.unnamed.is_empty() {
            return Err(format!("{:?}", found.unnamed).into());
        }
        let mut view = Vec::new();
        for of in TASKS {
            let real = task(of)?;
            let state = found.tasks.iter().find(|pending| pending.task == real);
            view.push((
                of,
                match state.map(|pending| &pending.state) {
                    None => Shown::Absent,
                    Some(State::Open(tip)) => Shown::Pending(tip.revision.get()),
                    Some(State::Unknown(tip)) => Shown::Unknown(tip.revision.get()),
                    Some(State::Held(trouble)) => Shown::IsHeld(why(trouble)?),
                },
            ));
        }
        let is_shown = |(_, shown): &&(Task, Shown)| !matches!(shown, Shown::Absent);
        self.cache = view.iter().filter(is_shown).map(|(of, _)| *of).collect();
        self.told = Told::View(view);
        Ok(true)
    }

    /// Without the crate as well.
    fn write_object(&self, kind: &str, bytes: &[u8]) -> Result<String> {
        let file = self.dir.join("object");
        fs::write(&file, bytes)?;
        let file = file.to_str().ok_or("no text")?;
        let id = self.ask_git(&["hash-object", "-w", "-t", kind, "--no-filters", file])?;
        Ok(String::from_utf8(id)?.trim_end().to_owned())
    }

    /// The same revision, published by another operation. All of it is sound but the names of its objects, so nothing else shows that
    /// one of them is in the place of the first.
    fn instead_of(&self, commit: &str, part: &str) -> Result<String> {
        let mut published: Published = self.part(commit, "operation.json")?;
        published.operation = "operation-instead".try_into()?;
        let mut bytes = serde_json::to_vec_pretty(&published)?;
        bytes.push(b'\n');
        let operation = self.write_object("blob", &bytes)?;
        if part == ":operation.json" {
            return Ok(operation);
        }
        if part == ":record.json" {
            return self.write_object("blob", b"something else");
        }
        let tree = |id: &str| -> Result<Vec<u8>> { self.ask_git(&["cat-file", "tree", id]) };
        let first = format!("{commit}^{{tree}}");
        let old = String::from_utf8(self.ask_git(&["rev-parse", &first])?)?;
        let raw = |id: &str| -> Result<Vec<u8>> {
            let digits = (0..id.len()).step_by(2);
            Ok(digits
                .map(|at| u8::from_str_radix(&id[at..at + 2], 16))
                .collect::<std::result::Result<_, _>>()?)
        };
        // An entry is `<mode> <name>`, a zero and the ID in bytes, and this one is the first.
        let mut entries = tree(old.trim_end())?;
        let at = entries
            .iter()
            .position(|byte| *byte == 0)
            .ok_or("no entry")?
            + 1;
        let id = raw(&operation)?;
        entries.splice(at..at + id.len(), id);
        let new = self.write_object("tree", &entries)?;
        if part == "^{tree}" {
            return Ok(new);
        }
        let text = String::from_utf8(self.ask_git(&["cat-file", "commit", commit])?)?;
        self.write_object("commit", text.replacen(old.trim_end(), &new, 1).as_bytes())
    }

    /// One object behind its first revision, and another one each time.
    fn damages(&mut self, of: Task, seed: u64) -> Result<bool> {
        let chain = self.chain(of)?;
        let Some(first) = self.tip_of(chain.get(..1).unwrap_or_default())? else {
            return Ok(false);
        };
        let commit = first.position.to_string();
        let parts = ["", "^{tree}", ":operation.json", ":record.json"];
        let part = parts[usize::try_from(seed % 4)?];
        let id = self.ask_git(&["rev-parse", &format!("{commit}{part}")])?;
        let id = String::from_utf8(id)?.trim_end().to_owned();
        let object = |id: &str| {
            let objects = self.repository().join("objects");
            objects.join(&id[..2]).join(&id[2..])
        };
        let file = object(&id);
        // Cut off, or whole and in the wrong place. A writer does not write it again, since there is a file.
        let bytes = if (seed / 4).is_multiple_of(2) {
            let whole = fs::read(&file)?;
            whole[..whole.len() / 2].to_vec()
        } else {
            fs::read(object(&self.instead_of(&commit, part)?))?
        };
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        fs::write(&file, bytes)?;
        self.broken.insert(of);
        self.damages += 1;
        self.told = Told::Silence;
        Ok(true)
    }

    fn power_fails(&mut self, left: [usize; 2], leaves_a_lock: bool) -> Result<bool> {
        let at_work = self.gits.keys().next().map(|git| git.request.task);
        self.stop_all();
        for (of, left) in TASKS.into_iter().zip(left) {
            let chain = self.chain(of)?;
            let tip = self.tip_of(chain.get(..left).ok_or("it never had so many")?)?;
            match tip {
                Some(tip) => fs::write(self.file_of(of)?, format!("{}\n", tip.position))?,
                None if chain.is_empty() => {}
                None => fs::remove_file(self.file_of(of)?)?,
            }
        }
        if leaves_a_lock {
            let lock = self.lock_of(at_work.ok_or("no git was at work")?)?;
            fs::create_dir_all(lock.parent().ok_or("no directory")?)?;
            fs::write(lock, "")?;
        }
        self.power_failures += 1;
        self.told = Told::Silence;
        Ok(true)
    }

    /// Whether that was possible.
    fn act(&mut self, action: &str, args: Vec<Value>, seed: u64) -> Result<bool> {
        fn of<T: DeserializeOwned>(args: Vec<Value>) -> Result<T> {
            Ok(serde_json::from_value(Value::Array(args))?)
        }
        fn one<T: DeserializeOwned>(args: Vec<Value>) -> Result<T> {
            Ok(serde_json::from_value(
                args.into_iter().next().ok_or("no argument")?,
            )?)
        }
        match action {
            "writer_asks" => {
                let (name, task, operation, text, edit): (String, _, _, _, _) = of(args)?;
                self.asks(&name, task, operation, text, edit)
            }
            "writer_looks" => self.looks(&one::<String>(args)?),
            "writer_writes_the_commit" => self.writes(&one::<String>(args)?),
            "git_moves_the_ref" => self.moves(&one(args)?),
            "git_is_killed" => {
                let (git, leaves_a_lock) = of(args)?;
                self.is_killed(&git, leaves_a_lock)
            }
            "writer_dies" => self.dies(&one::<String>(args)?),
            "the_request_is_forgotten" => {
                let name = one::<String>(args)?;
                self.told = Told::Silence;
                Ok(!self.writers.contains_key(&name) && self.requests.remove(&name).is_some())
            }
            "a_person_removes_the_lock" => {
                self.told = Told::Silence;
                Ok(fs::remove_file(self.lock_of(one(args)?)?).is_ok())
            }
            "somebody_reads" => {
                let (task, a, b) = of(args)?;
                self.reads(task, &[a, b])
            }
            "somebody_lists" => {
                let (has_wakes, is_old) = of(args)?;
                self.lists(has_wakes, is_old)
            }
            "the_cache_is_deleted" => {
                self.told = Told::Silence;
                Ok(!std::mem::take(&mut self.cache).is_empty())
            }
            "the_product_says" => {
                let (task, work): (Task, Work) = of(args)?;
                if let Some(before) = self.work.insert(task, work) {
                    self.word_before.insert(task, before);
                }
                self.told = Told::Silence;
                Ok(true)
            }
            "somebody_damages" => self.damages(one(args)?, seed),
            "power_fails" => {
                let (one, two, leaves_a_lock) = of(args)?;
                self.power_fails([one, two], leaves_a_lock)
            }
            other => Err(format!("unknown action {other}").into()),
        }
    }

    fn view(&self, names: &[String]) -> Result<View> {
        let mut refs = Vec::new();
        let mut locked = BTreeSet::new();
        for task in TASKS {
            refs.push((task, self.chain(task)?));
            if self.lock_of(task)?.exists() {
                locked.insert(task);
            }
        }
        let request = |name: &String| match self.requests.get(name) {
            Some(request) => Maybe::Some(request.clone()),
            None => Maybe::None,
        };
        let step = |name: &String| self.writers.get(name).map_or(Step::Rests, |one| one.step);
        Ok(View {
            refs,
            objects: self.commits.values().map(|(one, _)| one.clone()).collect(),
            broken: self.broken.clone(),
            locked,
            requests: names
                .iter()
                .map(|one| (one.clone(), request(one)))
                .collect(),
            steps: names.iter().map(|one| (one.clone(), step(one))).collect(),
            gits: self.gits.keys().cloned().collect(),
            work: self.work.clone().into_iter().collect(),
            word_before: self.word_before.clone().into_iter().collect(),
            cache: self.cache.clone(),
            known: self.known.clone().into_iter().collect(),
            told: self.told.clone(),
            power_failures: self.power_failures,
            damages: self.damages,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Asked {
    Reset {
        seed: u64,
    },
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

fn drive(has_readers: bool, names: &[String]) -> Result<()> {
    let mut driver = None;
    let mut seed = 0;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Asked::Quit => break,
            Asked::Reset { seed: new } => {
                seed = new;
                // The one before is gone first.
                drop(driver.take());
                driver = Some(Driver::new(has_readers)?);
                true
            }
            Asked::Step { action, args } => {
                let driver = driver.as_mut().ok_or("not begun")?;
                driver.act(action.rsplit("::").next().unwrap_or(&action), args, seed)?
            }
        };
        let reply = Reply {
            outcome: if took { "took" } else { "refused" },
            state: driver.as_ref().ok_or("not begun")?.view(names)?,
        };
        println!("{}", serde_json::to_string(&reply)?);
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args();
    let program = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    if Path::new(&program)
        .file_name()
        .is_some_and(|name| name == "git")
    {
        std::process::exit(be_git(args)?);
    }
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["writer", repository, request] => write_one(Path::new(repository), Path::new(request)),
        ["readers"] => drive(true, &["w1".to_owned()]),
        ["one"] => drive(false, &["w1".to_owned()]),
        _ => drive(false, &["w1".to_owned(), "w2".to_owned()]),
    }
}
