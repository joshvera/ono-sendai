//! The adapters for `drive/park.spock`: the real engine, with a Rex server that this driver
//! plays, and this driver itself as the tab's Claude Code.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/rex_server.rs"]
mod rex_server;
use common::*;
use ono_harnesses::{
    Start,
    event::{Harness, HostReport, HostResult, Lifecycle},
};
use ono_rex::{Change, RecordId, Report, Status};
use onod::{
    caller::Caller,
    config::{Config, HarnessConfig},
    daemon,
    decision::{Decisions, Restarts},
    delivery::{Place as TabPlace, Session},
    engine::{Action, Engine, HostCommand, Park, ParkStep, Settings},
    handoff::adapter::ProjectAdapters,
    ipc::{self, LastWord, OpenTab, Placement, Receiver},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    worker::link::Approvals,
};
use rex_server::{OnClose, RexServer};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    ffi::OsString,
    fs,
    io::{self, BufRead, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

type Failure = Box<dyn std::error::Error>;
type Outcome<T> = Result<T, Failure>;

const LIMIT: Duration = Duration::from_secs(10);
const OWN: &str = "97b911cb-31df-4cb9-8c43-b234df78b07e";
const OTHER: &str = "c82c3432-ba2e-44bf-8ae5-64d15bd2d598";
const SCHEDULES: &str = ".claude/scheduled_tasks.json";

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Agent {
    AtRest,
    InTurn,
    BesideAJob,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Entry {
    Missing,
    OfAnEarlierTurn,
    OfThisTurn,
}
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
enum Hearing {
    InTime,
    TooLate,
    Never,
}
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
enum Lists {
    Both,
    NoCrons,
    NoJobs,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Choice {
    Model,
    Effort,
    Directory,
    Permission,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Durable {
    NoFile,
    NoTasks,
    ATask,
    Garbage,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Place {
    Here,
    Away,
    Gone,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Stage {
    Fresh,
    Looked,
    Told,
}
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
enum Rex {
    Closes,
    ClosesSilently,
    Refuses,
    LosesIt,
    SaysNothing,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Process {
    NotThere,
    Running,
    Killed,
    Replaced,
    OfAnother,
    Hidden,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Answer {
    Silence,
    Rests,
    Works,
    Jobs,
    Draft,
    News,
    Schedule,
    Chosen(Choice),
    Large,
    SizeUnknown,
    Summary,
    OnDisk,
    Unreadable,
    Later,
    NotClosed,
    Refused,
    Done,
    Opens,
    IsOpen,
}
impl Answer {
    /// From what the worker is told.
    fn to_the_worker(report: &HostReport) -> Outcome<Self> {
        let HostReport::HostResult { result, .. } = report else {
            return Err(format!("no result: {report:?}").into());
        };
        let reason = match result {
            HostResult::Ok => return Ok(Self::Done),
            HostResult::Failed { reason } => reason,
        };
        let known = [
            ("the agent is working", Self::Works),
            ("background work is running", Self::Jobs),
            ("there is text in the composer", Self::Draft),
            ("something has happened in the tab", Self::News),
            ("a wakeup or a cron can be set", Self::Schedule),
            ("the model was changed", Self::Chosen(Choice::Model)),
            ("the effort was changed", Self::Chosen(Choice::Effort)),
            ("a directory was added", Self::Chosen(Choice::Directory)),
            ("a permission was granted", Self::Chosen(Choice::Permission)),
            ("its conversation has 300000 tokens", Self::Large),
            ("the size of its conversation", Self::SizeUnknown),
            ("Claude Code has made a summary", Self::Summary),
            ("a durable cron is set", Self::OnDisk),
            ("a transcript of the tab cannot be read", Self::Unreadable),
            // onod says neither of these to the worker.
            ("the tab is out of sight", Self::Unreadable),
            ("the tab cannot be read", Self::Unreadable),
            ("Rex did not close the tab: ", Self::Refused),
            ("Rex did not close the tab", Self::NotClosed),
        ];
        let found = known.iter().find(|(start, _)| reason.starts_with(start));
        match found {
            Some((_, answer)) => Ok(*answer),
            None if reason.contains("scheduled_tasks.json cannot be read") => Ok(Self::Unreadable),
            None => Err(format!("unexpected reason: {reason}").into()),
        }
    }
}

#[derive(Clone, Serialize)]
struct View {
    agent: Agent,
    set: bool,
    entry: Entry,
    spoken: bool,
    elsewhere: bool,
    of_elsewhere: bool,
    chosen: Option<Choice>,
    is_known: bool,
    is_large: bool,
    has_summary: bool,
    durable: Durable,
    is_cut: bool,
    in_worktree: bool,
    draft: bool,
    news: bool,
    tab: Place,
    ended: bool,
    stage: Option<Stage>,
    closes: usize,
    spoke: bool,
    process: Process,
    answer: Answer,
}
impl View {
    fn new() -> Self {
        Self {
            agent: Agent::AtRest,
            set: false,
            entry: Entry::Missing,
            spoken: false,
            elsewhere: false,
            of_elsewhere: false,
            chosen: None,
            is_known: false,
            is_large: false,
            has_summary: false,
            durable: Durable::NoFile,
            is_cut: false,
            in_worktree: false,
            draft: false,
            news: false,
            tab: Place::Here,
            ended: false,
            stage: None,
            closes: 0,
            spoke: false,
            process: Process::NotThere,
            answer: Answer::Silence,
        }
    }
}

/// A folder with a short path, since a socket is in it.
fn short() -> io::Result<Directory> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = PathBuf::from(format!("/tmp/onod-park-{}-{next}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(Directory(path))
}

/// The park that is asked for, and the last event that the worker had heard of then.
struct Asked {
    command: HostCommand,
    park: Park,
    after: u32,
}

/// What onod has on file of a tab that has just been opened. Each write of the log waits for
/// the disk, so it is only made once.
fn write_log(dir: &Path) -> Outcome<()> {
    static MADE: OnceLock<(PathBuf, Vec<(OsString, String)>)> = OnceLock::new();
    let sessions = dir.join("state/sessions");
    if let Some((first, files)) = MADE.get() {
        let (first, dir) = (first.display().to_string(), dir.display().to_string());
        for (name, text) in files {
            fs::write(sessions.join(name), text.replace(&first, &dir))?;
        }
        return Ok(());
    }
    let mut log = Log::open(&sessions)?;
    let place = TabPlace {
        tab: rex_server::TAB.into(),
        cwd: dir.join("work"),
        config_dir: Some(dir.join("claude")),
        resumed_from: None,
        by_hand: None,
        effort_only: false,
        report_tool: false,
    };
    let start = Start::for_launch(Harness::Claude, None);
    log.place("s", Harness::Claude, "boot", place, Names::default(), start)?;
    // onod has seen it start, or it would take what it finds for the end of a turn.
    let idle = Change::Reported {
        record: RecordId::Main,
        report: Report {
            status: Status::Idle,
            // The first report of `RexServer`.
            updated_at: 1_798_329_600_000_000_000,
        },
        reporter: None,
    };
    log.change("s", idle, &Time::default())?;
    drop(log);
    let mut files = vec![];
    for file in fs::read_dir(&sessions)? {
        let file = file?;
        files.push((file.file_name(), fs::read_to_string(file.path())?));
    }
    // Nothing else sets it.
    let _ = MADE.set((dir.to_owned(), files));
    Ok(())
}

struct Driver {
    // Before its files.
    engine: Option<Engine>,
    /// Waits for the next event from Rex, without a step of onod.
    next_event: Option<Box<dyn Fn()>>,
    rex: RexServer,
    dir: Directory,
    own: ProcessIdentity,
    asked: Option<Asked>,
    seen: View,
}

impl Driver {
    fn new() -> Outcome<Self> {
        let dir = short()?;
        let own = ProcessIdentity::of(std::process::id()).ok_or("this process is unknown")?;
        let rex = RexServer::start(short()?, own.pid);
        rex.shows(drawn(Harness::Claude, "", "", false));
        let state = dir.0.join("state");
        for made in ["state/sessions", "claude", "work", "worktree", "bin"] {
            fs::create_dir_all(dir.0.join(made))?;
        }
        // What a resume needs: the hooks, and the program on the PATH.
        let hooks = dir.0.join("hooks.json");
        fs::write(&hooks, "ono hook --harness claude --event Stop")?;
        let program = dir.0.join("bin/claude");
        fs::write(&program, "#!/bin/sh\n")?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        let entry = HarnessConfig {
            config_dir: dir.0.join("claude"),
            hooks,
        };
        let config = Config {
            harnesses: [("claude".to_owned(), entry)].into(),
            path: Some(dir.0.join("bin").display().to_string()),
            ..Config::default()
        };
        fs::write(state.join("config.json"), serde_json::to_vec(&config)?)?;
        write_log(&dir.0)?;
        let mut driver = Self {
            engine: None,
            next_event: None,
            rex,
            dir,
            own,
            asked: None,
            seen: View::new(),
        };
        for conversation in [OWN, OTHER] {
            driver.write_to(conversation, &json!({"type": "mode", "mode": "auto"}))?;
        }
        driver.start()?;
        driver.hook("SessionStart", json!({"source": "startup"}))?;
        Ok(driver)
    }
    /// One turn has ended, with a `Stop` that left nothing behind.
    fn done() -> Outcome<Self> {
        let mut driver = Self::new()?;
        driver.turn(10, "assistant")?;
        driver.seen.is_known = true;
        Ok(driver)
    }
    fn ended() -> Outcome<Self> {
        let mut driver = Self::done()?;
        driver.rex.tab_leaves();
        driver.rex.program_ends();
        driver.until("the end", Session::ended)?;
        driver.seen.tab = Place::Gone;
        Ok(driver)
    }

    // ─── onod ────────────────────────────────────────────────────────────────

    fn engine(&mut self) -> Outcome<&mut Engine> {
        Ok(self.engine.as_mut().ok_or("no onod")?)
    }
    fn start(&mut self) -> Outcome<()> {
        let state = self.dir.0.join("state");
        self.engine = Some(Engine::open(Settings {
            rex: self.rex.socket.clone(),
            placeholder: vec!["onod".into()],
            reporter: None,
            approvals: Approvals::at(state.join("approval.json"), u32::MAX),
            decisions: Decisions::at(state.join("settle.json"), u32::MAX),
            restarts: Restarts::at(state.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(state.join("etc"), u32::MAX),
            state,
        })?);
        let here = self.seen.tab == Place::Here;
        self.until("Rex", |s| !here || s.gate_open())
    }
    /// Steps on, with Rex, until the session is like this.
    fn until(&mut self, what: &str, done: impl Fn(&Session) -> bool) -> Outcome<()> {
        let deadline = Instant::now() + LIMIT;
        loop {
            let (queue, _) = self.engine()?.step()?;
            if let Some(queue) = queue
                && done(self.session()?)
            {
                self.next_event = Some(Box::new(move || queue.wait(LIMIT)));
                return Ok(());
            }
            if Instant::now() > deadline {
                let session = serde_json::to_string(self.session()?)?;
                let journal = fs::read_to_string(self.dir.0.join("state/onod.log"))?;
                return Err(format!("onod never knew of {what}: {journal}{session}").into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn session(&self) -> Outcome<&Session> {
        Ok(self.engine.as_ref().ok_or("no onod")?.log().session("s")?)
    }

    // ─── The agent ───────────────────────────────────────────────────────────

    fn conversation(&self) -> &'static str {
        if self.seen.elsewhere { OTHER } else { OWN }
    }
    fn transcript_of(&self, conversation: &str) -> PathBuf {
        let folder = match self.seen.in_worktree {
            true => "worktree",
            false => "work",
        };
        self.dir
            .0
            .join(folder)
            .join(format!("{conversation}.jsonl"))
    }
    fn write_to(&self, conversation: &str, line: &Value) -> io::Result<()> {
        self.append(conversation, &format!("{line}\n"))
    }
    fn append(&self, conversation: &str, text: &str) -> io::Result<()> {
        let path = self.transcript_of(conversation);
        let mut file = fs::File::options().create(true).append(true).open(path)?;
        file.write_all(text.as_bytes())
    }
    fn write(&self, line: &Value) -> io::Result<()> {
        self.write_to(self.conversation(), line)
    }
    fn reply(&mut self, tokens: u64, kind: &str) -> io::Result<()> {
        self.write(&json!({"type": kind, "message": {"model": "m",
            "content": [{"type": "text", "text": "ok"}],
            "usage": {"input_tokens": tokens, "output_tokens": 0}}}))
    }
    fn replies(&mut self) -> Outcome<()> {
        self.reply(10, "assistant")?;
        self.seen.spoken = true;
        self.seen.is_known = true;
        Ok(())
    }
    fn payload(&self, event: &str, more: Value) -> Outcome<Vec<u8>> {
        let mut payload = json!({
            "session_id": self.conversation(), "hook_event_name": event,
            "transcript_path": self.transcript_of(self.conversation()),
        });
        let more = more.as_object().cloned().ok_or("no object")?;
        payload.as_object_mut().ok_or("no object")?.extend(more);
        Ok(serde_json::to_vec(&payload)?)
    }
    fn hook(&mut self, event: &str, more: Value) -> Outcome<()> {
        let (_hook, onod) = UnixStream::pair()?;
        self.hear(&onod, event, more)
    }
    /// With the daemon's own wait and its own dispatch. Here nobody else goes on with the
    /// engine during the wait, so this does, at the pace of the daemon's thread for Rex.
    fn hear(&mut self, onod: &UnixStream, event: &str, more: Value) -> Outcome<()> {
        let payload = self.payload(event, more)?;
        let caller = Caller::of(self.own);
        let engine = RefCell::new(self.engine()?);
        daemon::wait_until_known(
            || Ok(engine.borrow().may_know_soon(&caller)),
            |left| {
                let (queue, wait) = engine.borrow_mut().step()?;
                match queue {
                    Some(queue) => queue.wait(wait.min(left)),
                    None => std::thread::sleep(wait.min(left)),
                }
                Ok(())
            },
        )?;
        let (engine, mut said) = (engine.into_inner(), Receiver::new(onod));
        daemon::hear(engine, &mut said, &caller, Harness::Claude, event, &payload)?;
        Ok(())
    }
    fn stop(&mut self, heard: Hearing, lists: Lists, beside: bool) -> Outcome<()> {
        let one = |is_there: bool| match is_there {
            true => json!([{"id": "8c0a94f1"}]),
            false => json!([]),
        };
        let mut more =
            json!({"session_crons": one(self.seen.set), "background_tasks": one(beside)});
        let missing = match lists {
            Lists::Both => None,
            Lists::NoCrons => Some("session_crons"),
            Lists::NoJobs => Some("background_tasks"),
        };
        if let (Some(missing), Some(more)) = (missing, more.as_object_mut()) {
            more.remove(missing);
        }
        match heard {
            Hearing::Never => {}
            Hearing::InTime => {
                self.hook("Stop", more)?;
                (self.seen.spoken, self.seen.of_elsewhere) = (false, self.seen.elsewhere);
            }
            Hearing::TooLate => {
                let (hook, onod) = UnixStream::pair()?;
                ipc::send(&hook, &LastWord::GaveUp)?;
                self.hear(&onod, "Stop", more)?;
            }
        }
        Ok(())
    }
    fn begins(&mut self) -> Outcome<()> {
        self.rex.says("working");
        // So that onod hears of the turn before it finds out anything else, such as the tab's
        // process after a restart. This is the harder order for the turn's hooks.
        if let Some(wait) = &self.next_event {
            wait();
        }
        self.until("the turn", |s| s.turn().is_some())
    }
    fn ends(&mut self) -> Outcome<()> {
        self.rex.says("done");
        self.until("the end of the turn", |s| {
            s.turn().is_none() && s.gate_open()
        })
    }
    /// A whole turn that leaves nothing behind.
    fn turn(&mut self, tokens: u64, kind: &str) -> Outcome<()> {
        self.begins()?;
        self.reply(tokens, kind)?;
        self.stop(Hearing::InTime, Lists::Both, false)?;
        self.ends()
    }

    // ─── The park ────────────────────────────────────────────────────────────

    fn ask(&mut self) -> Outcome<()> {
        let after = self.session()?.sequence();
        let command = HostCommand {
            request: "p".into(),
            session: "s".into(),
            action: Action::Park { after },
        };
        self.asked = Some(Asked {
            command,
            park: Park::new(after),
            after,
        });
        self.seen.stage = Some(Stage::Fresh);
        self.read_ahead()
    }
    /// The daemon does so before every look. What the next steps change comes in between.
    fn read_ahead(&mut self) -> Outcome<()> {
        let parts = self.engine()?.parts_of("s");
        if let Some(asked) = &mut self.asked {
            asked.park.read_ahead(&parts);
        }
        Ok(())
    }
    fn look(&mut self) -> Outcome<Answer> {
        let mut asked = self.asked.take().ok_or("nobody asked")?;
        let before = self.session()?.sequence();
        let step = self.engine()?.park(&asked.command, &mut asked.park)?;
        let (stage, answer) = match step {
            ParkStep::Done(report) => (None, Answer::to_the_worker(&report)?),
            ParkStep::Second => (Some(Stage::Looked), Answer::Rests),
            ParkStep::Later => {
                let told = self.seen.stage == Some(Stage::Told);
                let stage = if told { Stage::Told } else { Stage::Fresh };
                (Some(stage), Answer::Later)
            }
            ParkStep::Rex(work) => {
                let finished = work.run();
                match self.engine()?.complete(finished)? {
                    Some(report) => (None, Answer::to_the_worker(&report)?),
                    None => (Some(Stage::Told), Answer::Later),
                }
            }
        };
        self.seen.spoke = self.session()?.sequence() != before;
        self.seen.stage = stage;
        self.asked = stage.map(|_| asked);
        self.read_ahead()?;
        Ok(answer)
    }

    // ─── The steps ───────────────────────────────────────────────────────────

    fn step(&mut self, action: &str, args: &[Value]) -> Outcome<bool> {
        let View {
            agent,
            set,
            elsewhere,
            is_known,
            is_large,
            has_summary,
            durable,
            is_cut,
            in_worktree,
            draft,
            tab,
            stage,
            process,
            ..
        } = self.seen;
        let ended = self.session()?.ended();
        let mut answer = Answer::Silence;
        match action {
            "turn_starts" if agent == Agent::AtRest => {
                self.begins()?;
                self.seen.agent = Agent::InTurn;
            }
            "works" if agent == Agent::InTurn => {
                self.replies()?;
                self.seen.set |= arg::<bool>(args, 0)?;
            }
            "it_deletes_them" if agent == Agent::InTurn && set => {
                self.replies()?;
                self.seen.set = false;
            }
            "stops" if agent == Agent::InTurn => {
                let (heard, lists) = (arg(args, 0)?, arg(args, 1)?);
                if heard != Hearing::InTime && lists != Lists::Both {
                    return Ok(false);
                }
                self.replies()?;
                self.stop(heard, lists, false)?;
            }
            "turn_ends" if agent != Agent::AtRest => {
                self.ends()?;
                self.seen.agent = Agent::AtRest;
            }
            "a_stop_comes_after_the_end" if agent == Agent::AtRest => {
                self.stop(Hearing::InTime, Lists::Both, false)?;
            }
            "rests_beside_a_job" if agent == Agent::InTurn => {
                self.replies()?;
                self.stop(arg(args, 0)?, Lists::Both, true)?;
                self.rex.says_of_claude("working", "1 shell still running");
                self.until("the rest", rests)?;
                self.seen.agent = Agent::BesideAJob;
            }
            "the_job_sets_a_cron" if agent == Agent::BesideAJob => self.seen.set = true,
            "goes_on" if agent == Agent::BesideAJob => {
                self.rex.says("working");
                self.until("the work", |s| !rests(s))?;
                self.replies()?;
                self.seen.set |= arg::<bool>(args, 0)?;
                self.seen.agent = Agent::InTurn;
            }
            "the_conversation_is_switched" if agent == Agent::AtRest => {
                self.seen.elsewhere = !elsewhere;
                self.hook("SessionStart", json!({"source": "resume"}))?;
            }
            "a_turn_goes_unheard" if agent == Agent::AtRest => {
                self.replies()?;
                self.seen.set |= arg::<bool>(args, 0)?;
            }
            "is_asked_and_looks" => {
                self.ask()?;
                answer = self.look()?;
                (self.asked, self.seen.stage) = (None, None);
            }
            "a_turn_passes" if agent == Agent::AtRest && !set && !is_cut => {
                let (large, known): (bool, bool) = (arg(args, 0)?, arg(args, 1)?);
                if !known && (is_known || large) {
                    return Ok(false);
                }
                let tokens = if large { 300_000 } else { 10 };
                self.turn(tokens, if known { "assistant" } else { "reply" })?;
                (self.seen.is_known, self.seen.is_large) = (known, large);
            }
            "a_person_chooses" if !is_cut => {
                let choice = arg(args, 0)?;
                let command = |name: &str| {
                    json!({"type": "user", "message": {"role": "user",
                    "content": format!("<command-name>/{name}</command-name>")}})
                };
                self.write(&match choice {
                    Choice::Model => command("model"),
                    Choice::Effort => command("effort"),
                    Choice::Directory => command("add-dir"),
                    Choice::Permission => json!({"type": "user", "permissionDecision":
                        {"decision": "accept", "grantScope": "session"}}),
                })?;
                self.seen.chosen.get_or_insert(choice);
            }
            "it_is_compacted" if is_large && !is_cut => {
                self.write(&json!({"type": "system", "subtype": "compact_boundary",
                    "compactMetadata": {"postTokens": 21_000}}))?;
                self.write(&json!({"type": "user", "isCompactSummary": true,
                    "message": {"content": "so far"}}))?;
                self.seen.is_large = false;
            }
            "a_summary_is_made" if !has_summary && !in_worktree => {
                let folder = self.transcript_of(OWN).with_extension("");
                fs::create_dir_all(&folder)?;
                fs::write(folder.join("precompact.json"), "{}")?;
                self.seen.has_summary = true;
            }
            "the_summary_is_used" if has_summary => {
                let folder = self.transcript_of(OWN).with_extension("");
                fs::remove_file(folder.join("precompact.json"))?;
                self.seen.has_summary = false;
            }
            "the_folders_file_is" => {
                let what = arg(args, 0)?;
                if what == durable {
                    return Ok(false);
                }
                self.durable(what)?;
            }
            "a_line_is_begun" if !is_cut => {
                self.append(OWN, "{\"type\":")?;
                self.seen.is_cut = true;
            }
            "the_line_is_finished" if is_cut => {
                self.append(OWN, "\"attachment\"}\n")?;
                self.seen.is_cut = false;
            }
            "the_transcript_moves" if is_known && !is_cut && !has_summary => {
                self.begins()?;
                let from = self.transcript_of(OWN);
                self.seen.in_worktree = !in_worktree;
                fs::rename(from, self.transcript_of(OWN))?;
                self.reply(10, "assistant")?;
                self.stop(Hearing::InTime, Lists::Both, false)?;
                self.ends()?;
                self.seen.is_large = false;
            }
            "is_asked" => self.ask()?,
            "looks" if stage.is_some() => {
                let rex = arg(args, 0)?;
                self.rex.on_close(match rex {
                    Rex::Closes => OnClose::Closes,
                    Rex::ClosesSilently => OnClose::ClosesSilently,
                    Rex::Refuses => OnClose::Refuses,
                    Rex::LosesIt => OnClose::LosesIt,
                    Rex::SaysNothing => OnClose::SaysNothing,
                });
                let closes = self.rex.closes();
                answer = self.look()?;
                if self.rex.closes() > closes {
                    let left = match rex {
                        Rex::Closes | Rex::ClosesSilently => Some(Place::Gone),
                        Rex::LosesIt => Some(Place::Away),
                        Rex::Refuses | Rex::SaysNothing => None,
                    };
                    if let Some(left) = left {
                        self.seen.tab = left;
                        self.until("the close", Session::closing)?;
                    }
                }
            }
            "looks_in_vain" if stage.is_some() && !ended => {
                self.rex.is_mute(true);
                answer = self.look()?;
                self.rex.is_mute(false);
            }
            "the_tab_leaves" if tab == Place::Here => {
                self.rex.tab_leaves();
                self.until("its absence", Session::closing)?;
                self.seen.tab = Place::Away;
            }
            "the_tab_comes_back" if tab == Place::Away && !ended => {
                self.rex.tab_returns();
                self.until("its return", Session::gate_open)?;
                self.seen.tab = Place::Here;
            }
            "it_has_ended" if tab != Place::Here && !ended => {
                self.rex.program_ends();
                self.until("the end", Session::ended)?;
                self.seen.tab = Place::Gone;
            }
            "a_turn_comes_between" if tab == Place::Here => self.turn(10, "assistant")?,
            "a_person_types" if tab == Place::Here && !draft => {
                self.rex
                    .shows(drawn(Harness::Claude, "", "half a thought", false));
                self.seen.draft = true;
            }
            "a_person_clears_it" if tab == Place::Here && draft => {
                self.rex.shows(drawn(Harness::Claude, "", "", false));
                self.seen.draft = false;
            }
            "a_cron_goes_to_the_folder" if durable == Durable::NoFile => {
                self.durable(Durable::ATask)?;
            }
            "the_folder_is_clean_again" if durable == Durable::ATask => {
                self.durable(Durable::NoFile)?;
            }
            "rex_is_lost_and_found" if tab == Place::Here => {
                let before = self.session()?.sequence();
                self.rex.cut();
                self.until("Rex again", |s| s.gate_open() && s.sequence() > before)?;
            }
            "onod_starts_again" => {
                self.engine = None;
                (self.asked, self.seen.stage) = (None, None);
                self.start()?;
            }
            "the_process_is" => {
                let what = arg(args, 0)?;
                if what == process {
                    return Ok(false);
                }
                self.process(what)?;
            }
            "is_told_to_open_it" => {
                let open = OpenTab {
                    harness: Harness::Claude,
                    cwd: self.dir.0.join("work"),
                    config_dir: self.dir.0.join("claude"),
                    placement: Placement::Group("tests".into()),
                    prompt: None,
                    model: None,
                    effort: None,
                    resumed_from: Some("s".into()),
                    label: None,
                    role: None,
                    program: None,
                    env: Default::default(),
                };
                answer = match self.engine()?.opening_launch("t", &open)? {
                    Ok(_) => Answer::Opens,
                    Err(why) if why.contains("its conversation is open") => Answer::IsOpen,
                    Err(why) => return Err(why.into()),
                };
            }
            _ => return Ok(false),
        }
        self.seen.answer = answer;
        Ok(true)
    }

    fn durable(&mut self, what: Durable) -> io::Result<()> {
        let file = self.dir.0.join("work").join(SCHEDULES);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        match what {
            Durable::NoFile => fs::remove_file(file)?,
            Durable::NoTasks => fs::write(file, r#"{"tasks":[]}"#)?,
            Durable::ATask => fs::write(file, r#"{"tasks":[{"id":"8c0a94f1"}]}"#)?,
            Durable::Garbage => fs::write(file, r#"{"tasks":"#)?,
        }
        self.seen.durable = what;
        Ok(())
    }

    fn process(&mut self, what: Process) -> Outcome<()> {
        let records = self.dir.0.join("claude/sessions");
        if records.is_dir() {
            fs::remove_dir_all(&records)?;
        } else if records.exists() {
            fs::remove_file(&records)?;
        }
        let started = self.own.started / 1000;
        // No process has the highest number.
        let nobody = u32::try_from(i32::MAX)?;
        let record = match what {
            Process::NotThere => None,
            Process::Hidden => {
                fs::write(&records, "")?;
                None
            }
            Process::Running => Some((self.own.pid, OWN, started + 100)),
            Process::Killed => Some((nobody, OWN, started + 100)),
            Process::Replaced => Some((self.own.pid, OWN, started - 3_600_000)),
            Process::OfAnother => Some((self.own.pid, OTHER, started + 100)),
        };
        if let Some((pid, conversation, at)) = record {
            fs::create_dir(&records)?;
            let record = json!({"pid": pid, "sessionId": conversation, "startedAt": at});
            fs::write(records.join(format!("{pid}.json")), record.to_string())?;
        }
        self.seen.process = what;
        Ok(())
    }

    /// What onod knows is read from it, and not from what this driver did.
    fn view(&mut self) -> Outcome<View> {
        let session = self.session()?;
        let entry = match (session.clean_stop(), session.turn()) {
            (None, _) => Entry::Missing,
            (Some(stop), Some(turn)) if stop.turn != turn => Entry::OfAnEarlierTurn,
            (Some(_), _) => Entry::OfThisTurn,
        };
        let after = self.asked.as_ref().map(|asked| asked.after);
        let news = after.is_some_and(|after| session.sequence() > after);
        let ended = session
            .events()
            .iter()
            .any(|e| matches!(e.event, Lifecycle::Ended { .. }));
        (self.seen.entry, self.seen.news, self.seen.ended) = (entry, news, ended);
        self.seen.closes = self.rex.closes();
        if entry == Entry::Missing {
            (self.seen.spoken, self.seen.of_elsewhere) = (false, false);
        }
        Ok(self.seen.clone())
    }
}

fn rests(session: &Session) -> bool {
    let main = session.records().get(&RecordId::Main);
    main.is_some_and(|record| record.status == Status::Resting)
}

fn arg<T: DeserializeOwned>(args: &[Value], at: usize) -> Outcome<T> {
    let value = args.get(at).ok_or("an argument is missing")?;
    Ok(serde_json::from_value(value.clone())?)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Told {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

fn main() -> Outcome<()> {
    let part = std::env::args().nth(1).ok_or("which part?")?;
    let start = match part.as_str() {
        "stops" | "turns_alone" | "files" | "files_alone" => Driver::new,
        "steps" | "closes" | "switches" => Driver::done,
        "resumes" => Driver::ended,
        other => return Err(format!("no part {other}").into()),
    };
    let mut driver = start()?;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Told::Quit => break,
            Told::Reset => {
                driver = start()?;
                true
            }
            Told::Step { action, args } => {
                driver.step(action.rsplit("::").next().unwrap_or(&action), &args)?
            }
        };
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome": outcome, "state": driver.view()?}));
    }
    Ok(())
}
