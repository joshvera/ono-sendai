//! For `Approval` in specs/handoff-adapter.spock: the real `ono handoff adapter set` and `remove`, and onod's own way to run what they
//! approve. Without onod, sudo or /etc: nothing in onod sets an adapter, and an administrator is played.
//!
//! A command runs in a thread of its own and waits where `sudo` would, so there can be one for each project at once. What the driver
//! tells is read from the files, from what the command printed, and from what the program says of itself.
#[allow(dead_code)]
#[path = "../src/admin.rs"]
mod admin;
#[allow(dead_code)]
#[path = "../src/args.rs"]
mod args;
#[allow(dead_code)]
#[path = "../src/client.rs"]
mod client;
#[allow(dead_code)]
#[path = "../src/config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../src/handoff.rs"]
mod handoff;
#[allow(dead_code)]
#[path = "../src/settle/prompt.rs"]
mod prompt;
mod settle {
    pub(crate) use crate::prompt;
}

use config::State;
use ono_handoff::{
    adapter::OfContent,
    names::{Digest, ProjectId, Scope},
    record::{ContentRef, Task},
};
use onod::handoff::adapter::{Approval, Asking, Limits, ProjectAdapters, Turns};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, OpenOptions, Permissions},
    io::{self, BufRead, Write},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{self, Command, ExitCode, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
    time::Duration,
};

pub type Outcome = Result<ExitCode, String>;
type Failure = Box<dyn std::error::Error>;
type Done<T> = Result<T, Failure>;

/// For the tests in those files, as in `main.rs`.
#[cfg(test)]
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An `Option` as Spock writes it.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Maybe<T> {
    None,
    Some(T),
}
impl<T> From<Option<T>> for Maybe<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Self::Some)
    }
}
impl<T> From<Maybe<T>> for Option<T> {
    fn from(value: Maybe<T>) -> Self {
        match value {
            Maybe::None => None,
            Maybe::Some(value) => Some(value),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Project {
    P,
    Q,
}
const PROJECTS: [Project; 2] = [Project::P, Project::Q];
impl Project {
    /// They differ only in what a file name cannot always keep apart.
    fn id(self) -> Done<ProjectId> {
        let id = match self {
            Self::P => "some.project",
            Self::Q => "Some.Project",
        };
        Ok(ProjectId::try_from(id)?)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Build {
    B1,
    B2,
}
const BUILDS: [Build; 2] = [Build::B1, Build::B2];
impl Build {
    /// It says which one it is, and calls a program by its name. For the rest it knows nothing.
    fn text(self) -> String {
        let name = match self {
            Self::B1 => "b1",
            Self::B2 => "b2",
        };
        format!(
            r#"#!/bin/sh
while read -r line; do
echo "{name} $(uname)" > ran
rest=${{line#*\"id\":\"}}; id=${{rest%%\"*}}
printf '{{"id":"%s","answer":"unknown"}}\n' "$id"
done
"#
        )
    }
    fn digest(self) -> Digest {
        Digest::of(self.text().as_bytes())
    }
    fn other(self) -> Self {
        match self {
            Self::B1 => Self::B2,
            Self::B2 => Self::B1,
        }
    }
    fn of(text: &[u8]) -> Done<Self> {
        let digest = Digest::of(text);
        Ok(Self::named(digest.as_str()).ok_or("a file that nobody made")?)
    }
    fn named(sha256: &str) -> Option<Self> {
        BUILDS
            .into_iter()
            .find(|build| build.digest().as_str() == sha256)
    }
}

/// Another program is at this place from now on, or none.
fn exchange(copy: &Path, to: Option<Build>) -> Done<()> {
    fs::remove_file(copy)?;
    if let Some(build) = to {
        fs::write(copy, build.text())?;
        fs::set_permissions(copy, Permissions::from_mode(0o555))?;
    }
    Ok(())
}

// ─── The commands ────────────────────────────────────────────────────────────

/// What a command that waits is told.
enum Word {
    /// `sudo` would ask nobody.
    LetsThrough,
    Agrees,
    Declines,
}

/// Stands where `sudo` would, at the first question: whether it asks for a password.
///
/// It has the rights of the user, so what root alone could do is told apart by the place: `etc` is the administrator's.
struct Played {
    adapters: ProjectAdapters,
    waits: Sender<()>,
    word: Receiver<Word>,
    has_agreed: std::cell::Cell<bool>,
}
impl handoff::Machine for Played {
    fn adapters(&self) -> ProjectAdapters {
        self.adapters.clone()
    }
    fn asks_for_a_password(&self) -> Result<bool, String> {
        self.waits.send(()).map_err(|e| e.to_string())?;
        let word = self.word.recv().map_err(|e| e.to_string())?;
        self.has_agreed.set(!matches!(word, Word::Declines));
        Ok(!matches!(word, Word::LetsThrough))
    }
    fn as_administrator(&self, command: &[String], input: &[u8]) -> Result<(), String> {
        if !self.has_agreed.get() {
            return Err("no administrator approved it, so nothing was changed".into());
        }
        let mut run = Command::new(&command[0]);
        run.args(&command[1..]).stdin(Stdio::piped());
        admin::run(run.stderr(Stdio::null()), input)
    }
}

/// `ono handoff adapter set` or `remove`, as it waits.
struct Waiting {
    /// By what it printed.
    shown: Option<Build>,
    /// With `--no-sudo`.
    is_pasted: bool,
    word: Sender<Word>,
    printed: Receiver<Vec<u8>>,
    ends: JoinHandle<Outcome>,
}
impl Waiting {
    /// What a person does with the line that is printed in the end. The shell opens the file only now.
    fn paste(&self) -> Done<bool> {
        let said = String::from_utf8(self.printed.iter().flatten().collect())?;
        let line = said.lines().find_map(|line| line.strip_prefix("sudo -k "));
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", line.ok_or("it printed no command")?]);
        Ok(shell.stderr(Stdio::null()).status()?.success())
    }
}

/// What a command prints goes to whoever waits for it.
struct Printed(Sender<Vec<u8>>);
impl Write for Printed {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        // Nobody reads the last words.
        let _ = self.0.send(text.to_vec());
        Ok(text.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// None if it ended without asking for a password.
fn command(
    adapters: &ProjectAdapters,
    run: impl FnOnce(&Played, &mut Printed) -> Outcome + Send + 'static,
    is_set: bool,
    is_pasted: bool,
) -> Done<Option<Waiting>> {
    let (waits, is_there) = channel();
    let (word, told) = channel();
    let (prints, printed) = channel();
    let machine = Played {
        adapters: adapters.clone(),
        waits,
        word: told,
        has_agreed: false.into(),
    };
    let ends = thread::spawn(move || run(&machine, &mut Printed(prints)));
    if is_there.recv().is_err() {
        // It has dropped the machine, so it has ended.
        let _: ExitCode = ends.join().map_err(|_| "a command panicked")??;
        return Ok(None);
    }
    let text = String::from_utf8(printed.try_iter().flatten().collect())?;
    let sha256 = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("sha256 "))
        .map(str::trim);
    let named = sha256.and_then(Build::named);
    if is_set && named.is_none() {
        return Err("it does not show what is to be approved".into());
    }
    Ok(Some(Waiting {
        shown: named.filter(|_| is_set),
        is_pasted,
        word,
        printed,
        ends,
    }))
}

// ─── One machine ─────────────────────────────────────────────────────────────

/// For whoever has nothing to wait for. A run that is on is ended by the driver alone.
const LIMITS: Limits = Limits {
    question: Duration::from_secs(60),
    call: Duration::from_secs(120),
    with_ono: Duration::from_secs(120),
};

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
struct Run {
    name: Build,
    content: Build,
    was_agreed: bool,
    calls_another: bool,
}
struct Running {
    asking: Asking<'static>,
    run: Run,
}

struct Machine {
    root: &'static Path,
    state: &'static Path,
    /// In front of the person's `PATH`.
    bin: PathBuf,
    adapters: &'static ProjectAdapters,
    turns: &'static Turns,
    asks: bool,
    commands: BTreeMap<Project, Waiting>,
    running: BTreeMap<Project, Running>,
    named_another: bool,
    /// What the person who is played has agreed to last.
    agreed: BTreeMap<Project, Maybe<Build>>,
}

fn kept<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

impl Machine {
    /// `seed` says how it begins: which file is at each path, and whether `sudo` asks.
    fn new(root: PathBuf, bin: PathBuf, seed: u64) -> Done<Self> {
        let etc = root.join("etc");
        fs::create_dir_all(&etc)?;
        fs::set_permissions(&etc, Permissions::from_mode(0o755))?;
        let owner = fs::metadata(&etc)?.uid();
        let state = root.join("state");
        fs::create_dir_all(&state)?;
        let machine = Self {
            state: kept(state),
            root: kept(root),
            bin,
            adapters: kept(ProjectAdapters::at(etc, owner).with_limits(LIMITS)),
            turns: kept(Turns::default()),
            // Where it does not ask, nothing is ever approved.
            asks: seed % 5 != 4,
            commands: BTreeMap::new(),
            running: BTreeMap::new(),
            named_another: false,
            agreed: PROJECTS.map(|p| (p, Maybe::None)).into(),
        };
        for (project, bit) in PROJECTS.into_iter().zip([1, 2]) {
            let at = BUILDS[usize::from(seed & bit != 0)];
            fs::write(machine.path(project), at.text())?;
            fs::set_permissions(machine.path(project), Permissions::from_mode(0o755))?;
        }
        // An earlier machine had its own.
        let uname = machine.bin.join("uname");
        if uname.exists() {
            fs::remove_file(uname)?;
        }
        Ok(machine)
    }

    fn path(&self, project: Project) -> PathBuf {
        self.root.join(format!("program-{project:?}"))
    }
    /// By the RFD, and not by the code: a folder for each project beside the approvals, and the copies by their digests. If the code
    /// has them where the user can write, that is no fault yet. It is one as soon as somebody exchanges one.
    fn folder(&self, project: Project) -> Done<PathBuf> {
        let etc = self.root.join("etc");
        let id = project.id()?;
        let by_code = self.adapters.copy(&id, &Build::B1.digest());
        let by_code = by_code.parent().ok_or("a copy without a folder")?;
        if by_code.starts_with(&etc) {
            Ok(etc.join(format!("adapter.{}", id.as_file_name())))
        } else {
            Ok(by_code.to_owned())
        }
    }
    fn at_path(&self, project: Project) -> Done<Build> {
        Build::of(&fs::read(self.path(project))?)
    }
    fn copy(&self, project: Project, name: Build) -> Done<Option<Build>> {
        match fs::read(self.folder(project)?.join(name.digest().as_str())) {
            Ok(text) => Build::of(&text).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    /// What the administrator's files say, whatever they are called.
    fn approved(&self) -> Done<BTreeMap<Project, Maybe<Build>>> {
        let mut all: BTreeMap<_, _> = PROJECTS.map(|p| (p, Maybe::None)).into();
        for file in fs::read_dir(self.root.join("etc"))? {
            let file = file?.path();
            if file.is_dir() {
                continue;
            }
            let approval: Approval = serde_json::from_slice(&fs::read(file)?)?;
            for project in PROJECTS {
                if project.id()? == approval.project
                    && let Some(adapter) = &approval.adapter
                {
                    let named = Build::named(adapter.sha256.as_str());
                    all.insert(project, Maybe::Some(named.ok_or("an unknown digest")?));
                }
            }
        }
        Ok(all)
    }

    fn told(&self) -> Done<Value> {
        let mut at_path = BTreeMap::new();
        let mut copies = BTreeMap::new();
        for project in PROJECTS {
            at_path.insert(project, self.at_path(project)?);
            copies.insert(
                project,
                json!({
                    "b1": Maybe::from(self.copy(project, Build::B1)?),
                    "b2": Maybe::from(self.copy(project, Build::B2)?),
                }),
            );
        }
        let commands: BTreeMap<_, _> = PROJECTS
            .map(|project| {
                let shown = self.commands.get(&project).map(|command| {
                    json!({
                        "shown": Maybe::from(command.shown),
                        "is_pasted": command.is_pasted,
                        "saw": "None",
                    })
                });
                (project, Maybe::from(shown))
            })
            .into();
        let running: BTreeMap<_, _> = PROJECTS
            .map(|project| {
                let run = self.running.get(&project).map(|r| r.run);
                (project, Maybe::from(run))
            })
            .into();
        Ok(json!({
            "asks_for_a_password": self.asks,
            "at_path": at_path,
            "copies": copies,
            "approved": self.approved()?,
            "commands": commands,
            "path_was_changed": self.bin.join("uname").exists(),
            "running": running,
            "named_another": self.named_another,
            "agreed": self.agreed,
        }))
    }

    // ─── The steps ───────────────────────────────────────────────────────────

    fn sets(&mut self, project: Project, is_pasted: bool) -> Done<bool> {
        let (state, id, path) = (State(self.state.into()), project.id()?, self.path(project));
        let run = move |machine: &Played, out: &mut Printed| {
            handoff::set(machine, &state, &id, &path, is_pasted, out)
        };
        let waiting = command(self.adapters, run, true, is_pasted)?;
        self.commands
            .insert(project, waiting.ok_or("it asked for no password")?);
        Ok(true)
    }

    fn removes(&mut self, project: Project) -> Done<bool> {
        let id = project.id()?;
        let run =
            move |machine: &Played, out: &mut Printed| handoff::remove(machine, &id, false, out);
        let Some(waiting) = command(self.adapters, run, false, false)? else {
            return Ok(false);
        };
        self.commands.insert(project, waiting);
        Ok(true)
    }

    /// Tells the command that waits, and says whether something was approved.
    fn ends(&mut self, waiting: Waiting, word: Word) -> Done<bool> {
        let agrees = matches!(word, Word::Agrees);
        waiting.word.send(word)?;
        if !(waiting.is_pasted && agrees) {
            let outcome = waiting.ends.join().map_err(|_| "a command panicked")?;
            return Ok(outcome == Ok(ExitCode::SUCCESS));
        }
        // It drops the printer as it ends.
        let is_done = waiting.paste()?;
        match waiting.ends.join().map_err(|_| "a command panicked")? {
            // It has to say that nothing has changed yet.
            Ok(code) if code != ExitCode::SUCCESS => Ok(is_done),
            other => Err(format!("it said {other:?}").into()),
        }
    }

    fn says(&mut self, project: Project, word: Word) -> Done<bool> {
        let Some(waiting) = self.commands.remove(&project) else {
            return Ok(false);
        };
        let agrees = matches!(word, Word::Agrees);
        let before = self.approved()?;
        let shown = waiting.shown;
        // Only the shell of a person looks at the file again.
        let is_another = waiting.is_pasted && shown != Some(self.at_path(project)?);
        let is_done = self.ends(waiting, word)?;
        // What it told whoever called it. The rest is in the files.
        if is_done != agrees && !is_another && self.approved()? == before {
            return Err(format!("it said {is_done}, and a person agreed: {agrees}").into());
        }
        if agrees && is_done {
            self.agreed.insert(project, shown.into());
        }
        Ok(true)
    }

    /// The approval cannot be written: nothing can be put into the folder, but into the one for the copies in it.
    fn breaks_off(&mut self, project: Project) -> Done<bool> {
        let waiting = self.commands.get(&project);
        let Some(shown) = waiting.and_then(|waiting| waiting.shown) else {
            return Ok(false);
        };
        if waiting.is_some_and(|waiting| waiting.is_pasted) && shown != self.at_path(project)? {
            return Ok(false);
        }
        let etc = self.root.join("etc");
        fs::create_dir_all(self.folder(project)?)?;
        let waiting = self.commands.remove(&project).ok_or("it was there")?;
        fs::set_permissions(&etc, Permissions::from_mode(0o555))?;
        let is_done = self.ends(waiting, Word::Agrees);
        fs::set_permissions(&etc, Permissions::from_mode(0o755))?;
        if is_done? {
            return Err("it says that it is done".into());
        }
        Ok(true)
    }

    fn starts(&mut self, project: Project, name: Build) -> Done<bool> {
        if self.running.contains_key(&project) {
            // It would wait for its turn: `Runs`.
            return Ok(false);
        }
        // It writes that into the folder where it runs. That should be the one of the copies.
        let ran = [self.folder(project)?, self.root.into()].map(|folder| folder.join("ran"));
        for file in ran.iter().filter(|file| file.exists()) {
            fs::remove_file(file)?;
        }
        // A process of the user does what it can. That nobody else can change what is in the administrator's folder is in
        // `crates/onod/tests/adapter.rs`.
        let copy = self.folder(project)?.join(name.digest().as_str());
        if copy.exists() && !copy.starts_with(self.root.join("etc")) {
            exchange(&copy, Some(name.other()))?;
        }
        let id: &ProjectId = kept(project.id()?);
        let mut asking = Asking::new(self.adapters, id, self.turns, &|| true);
        let content = ContentRef {
            locator: "notes/a.md".try_into()?,
            sha256: Digest::of(b"text"),
        };
        let task = Task {
            project: id.clone(),
            scope: Scope::try_from("task")?,
        };
        let question = OfContent {
            task: &task,
            content: &content,
        };
        let answered = asking.ask(&question);
        let Some(by) = asking.by() else {
            return Ok(false);
        };
        let by = Build::named(by.sha256.as_str()).ok_or("an unknown copy")?;
        answered.map_err(|why| why.to_string())?;
        if by != name {
            // It started what is approved, and that is another one.
            return Ok(false);
        }
        let file = ran.iter().find(|file| file.exists());
        let said = fs::read_to_string(file.ok_or("it did not run")?)?;
        let (content, calls) = said.trim().split_once(' ').ok_or("it said nothing")?;
        let content = Build::deserialize(json!(content))?;
        let run = Run {
            name: by,
            content,
            was_agreed: self.agreed.get(&project) == Some(&Maybe::Some(content)),
            calls_another: calls == "another",
        };
        self.running.insert(project, Running { asking, run });
        Ok(true)
    }

    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool> {
        match action {
            "somebody_changes_the_path" => {
                let uname = self.bin.join("uname");
                if uname.exists() {
                    return Ok(false);
                }
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o755)
                    .open(uname)?;
                file.write_all(b"#!/bin/sh\necho another\n")?;
                return Ok(true);
            }
            "somebody_puts_another_file_there" => {
                let (project, build): (_, Build) = (arg(args, 0)?, arg(args, 1)?);
                if self.at_path(project)? == build {
                    return Ok(false);
                }
                fs::write(self.path(project), build.text())?;
                return Ok(true);
            }
            "an_administrator_changes_a_copy" => {
                let (project, name): (_, Build) = (arg(args, 0)?, arg(args, 1)?);
                let to: Maybe<Build> = arg(args, 2)?;
                let is = Maybe::from(self.copy(project, name)?);
                if is == Maybe::None || is == to {
                    return Ok(false);
                }
                let copy = self.folder(project)?.join(name.digest().as_str());
                exchange(&copy, to.into())?;
                return Ok(true);
            }
            _ => {}
        }
        let project = arg(args, 0)?;
        let waits = self.commands.contains_key(&project);
        match action {
            "set_shows" if !waits => self.sets(project, arg(args, 1)?),
            "remove_shows" if !waits => self.removes(project),
            "a_person_agrees" if self.asks => self.says(project, Word::Agrees),
            "it_breaks_off" if self.asks => self.breaks_off(project),
            // Nobody gives a password, or `sudo` asks for none. Then the command has to refuse by itself.
            "nobody_agrees" if self.asks => self.says(project, Word::Declines),
            "nobody_agrees" => self.says(project, Word::LetsThrough),
            "onod_looks_and_starts_it" => self.starts(project, arg(args, 1)?),
            "it_ends" => {
                let Some(Running { mut asking, run }) = self.running.remove(&project) else {
                    return Ok(false);
                };
                asking.end();
                let by = asking.by().and_then(|by| Build::named(by.sha256.as_str()));
                self.named_another |= by != Some(run.content);
                Ok(true)
            }
            // There is no request to onod for it, and `sudo` that asks nobody is above.
            _ => Ok(false),
        }
    }
}

fn arg<T: DeserializeOwned>(args: &[Value], at: usize) -> Done<T> {
    Ok(T::deserialize(args.get(at).ok_or("too few arguments")?)?)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Order {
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

const HAS_PATH: &str = "ONO_DRIVE_BIN";

fn main() -> Done<ExitCode> {
    // The person's `PATH` begins with a folder of the driver, from the start of this process.
    let Some(bin) = env::var_os(HAS_PATH) else {
        let bin = env::temp_dir().join(format!("ono-approval-bin-{}", process::id()));
        fs::create_dir(&bin)?;
        let mut path = bin.clone().into_os_string();
        path.push(":");
        path.push(env::var_os("PATH").unwrap_or_default());
        let error = Command::new(env::current_exe()?)
            .args(env::args_os().skip(1))
            .env(HAS_PATH, &bin)
            .env("PATH", path)
            .exec();
        return Err(error.into());
    };
    let bin = PathBuf::from(bin);
    let outcome = drive(&bin);
    fs::remove_dir_all(&bin)?;
    outcome.map(|()| ExitCode::SUCCESS)
}

fn drive(bin: &Path) -> Done<()> {
    let mut machine: Option<Machine> = None;
    let root = |number: u64| bin.join(format!("machine-{number}"));
    let mut number = 0;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Order::Quit => break,
            Order::Reset { seed } => {
                if let Some(old) = machine.take() {
                    // Its commands and programs end with it.
                    let root = old.root;
                    drop(old);
                    fs::remove_dir_all(root)?;
                }
                number += 1;
                machine = Some(Machine::new(root(number), bin.to_owned(), seed)?);
                true
            }
            Order::Step { action, args } => {
                let machine = machine.as_mut().ok_or("a step before the first reset")?;
                machine.step(action.rsplit("::").next().unwrap_or(&action), &args)?
            }
        };
        let machine = machine.as_ref().ok_or("nothing was reset")?;
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome": outcome, "state": machine.told()?}));
    }
    Ok(())
}
