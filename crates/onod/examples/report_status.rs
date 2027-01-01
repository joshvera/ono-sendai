//! The adapters for `drive/report-status.spock`, and the processes that call.
//!
//! `binding` and `turns`: whose report it is and of which turn, with real processes over real
//! connections, the log, and a simulated Rex and clock. `served`: the daemon itself, with a
//! Rex server and a worker that this driver plays. `owed`: rests and the count, with the
//! log alone. What the log knows of doubt is in no state, only what follows from it.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/family.rs"]
mod family;
#[path = "../tests/common/machine.rs"]
mod machine;
#[path = "../tests/common/rex_server.rs"]
mod rex_server;
use common::*;
use family::{Family, Kin, Terminal, kin, run_as_kin};
use machine::{Machine, TOKEN};
use ono_harnesses::{Moment, Screen, Start, event};
use ono_harnesses::{
    Moment::{AgentPrompt, Prompt, Stopped},
    event::{Event, HostReport, Lifecycle, ReportState, Unresolved},
};
use ono_rex::{Change, RecordId, Status, TabRead};
use onod::{
    caller::{self, Caller as Chain, Refusal, Roots},
    delivery::{Conversation, Moved, Place as TabPlace, Session, Tab, Unread},
    ipc::{self, Patience, Receiver, Request, Response},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    report::{self, Mark, Refused, Summary},
    worker::read_message,
};
use rex_server::RexServer;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, BufRead, BufReader, Write},
    net::TcpStream,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

type Failure = Box<dyn std::error::Error>;
type Done<T> = Result<T, Failure>;

const SUMMARY: &str = "No write access to the release bucket.";
const PROMPT: Option<&str> = Some("Review the branch.");

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum State {
    Finished,
    Stuck,
    Broken,
}
impl State {
    fn reported(self) -> ReportState {
        match self {
            Self::Finished => ReportState::Done,
            Self::Stuck => ReportState::Blocked,
            Self::Broken => ReportState::Failed,
        }
    }
    fn of(state: ReportState) -> Self {
        match state {
            ReportState::Done => Self::Finished,
            ReportState::Blocked => Self::Stuck,
            ReportState::Failed => Self::Broken,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Harness {
    Claude,
    Agy,
    Codex,
    Pi,
}
impl Harness {
    fn real(self) -> event::Harness {
        match self {
            Self::Claude => event::Harness::Claude,
            Self::Agy => event::Harness::Agy,
            Self::Codex => event::Harness::Codex,
            Self::Pi => event::Harness::Pi,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Answer {
    Silence,
    Taken,
    NoTab,
    Nested,
    ForLater,
    Subagent,
    NotAdopted,
    InBackground,
    OldWorker,
    Unread,
    NoTurn,
    Unclear,
    TooMany,
    HungUp,
}
impl Answer {
    fn of(result: &Result<(), Refused>) -> Done<Self> {
        Ok(match result {
            Ok(()) => Self::Taken,
            Err(Refused::Caller(Refusal::NoTab)) => Self::NoTab,
            Err(Refused::Caller(Refusal::Nested)) => Self::Nested,
            Err(Refused::Harness(_)) => Self::ForLater,
            Err(Refused::Subagent) => Self::Subagent,
            Err(Refused::NotAdopted) => Self::NotAdopted,
            Err(Refused::InBackground) => Self::InBackground,
            Err(Refused::OldWorker) => Self::OldWorker,
            Err(Refused::Unread(_)) => Self::Unread,
            Err(Refused::NoTurn) => Self::NoTurn,
            Err(Refused::Unclear) => Self::Unclear,
            Err(Refused::TooMany) => Self::TooMany,
            Err(Refused::HungUp) => Self::HungUp,
            Err(other) => return Err(format!("unexpected refusal: {other}").into()),
        })
    }
    /// From what the model reads.
    fn read(response: Response) -> Done<Self> {
        let message = match response {
            Response::Done => return Ok(Self::Taken),
            Response::Error { message } => message,
            other => return Err(format!("unexpected answer {other:?}").into()),
        };
        let known = [
            (Refused::Caller(Refusal::NoTab), Self::NoTab),
            (Refused::Caller(Refusal::Nested), Self::Nested),
            (Refused::Harness(event::Harness::Codex), Self::ForLater),
            (Refused::Harness(event::Harness::Pi), Self::ForLater),
            (Refused::Subagent, Self::Subagent),
            (Refused::OldWorker, Self::OldWorker),
            (Refused::Unread(Unread::Closing), Self::Unread),
            (Refused::Unread(Unread::NoAnswer), Self::Unread),
            (Refused::NoTurn, Self::NoTurn),
            (Refused::Unclear, Self::Unclear),
        ];
        let found = known.iter().find(|(why, _)| why.to_string() == message);
        found
            .map(|(_, answer)| *answer)
            .ok_or_else(|| format!("unexpected refusal: {message}").into())
    }
}

// ─── Who calls ───────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Caller {
    TheAgent,
    ItsSubagent,
    ItsScript,
    NestedInShell,
    NestedInPlace,
    TheDaemons,
    TheOther,
    BehindAWrapper,
}
impl Caller {
    /// The process that stands in for its `ono mcp`.
    fn server(self) -> &'static str {
        match self {
            Self::TheAgent | Self::ItsSubagent => "the agent's server",
            Self::ItsScript => "the script's server",
            Self::NestedInShell => "the server in the shell",
            Self::NestedInPlace => "the server in place",
            Self::TheDaemons => "the daemon's server",
            Self::TheOther => "the other's server",
            Self::BehindAWrapper => "the wrapped server",
        }
    }
    /// What this harness puts beside a call. Claude Code does not tell a subagent's.
    fn marks(self, harness: Harness) -> Vec<Mark> {
        let keys: &[&str] = match (harness, self) {
            (Harness::Agy, Self::ItsSubagent) => &[
                "antigravity.google/conversation_id",
                "antigravity.google/root_conversation_id",
                "antigravity.google/parent_conversation_id",
            ],
            (Harness::Agy, _) => &[
                "antigravity.google/conversation_id",
                "antigravity.google/root_conversation_id",
            ],
            _ => &["claudecode/toolUseId", "progressToken"],
        };
        keys.iter().filter_map(|key| Mark::of(key)).collect()
    }
    fn request(self, harness: Harness, said: State) -> Request {
        Request::ReportStatus {
            state: said.reported(),
            summary: SUMMARY.into(),
            marks: self.marks(harness),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Order {
    Call {
        socket: PathBuf,
        request: Box<Request>,
    },
    Answer,
    HangUp,
}

/// Does what this driver says, as `ono mcp` does what its harness says. Each call has a
/// connection of its own.
fn take_orders(control: &Path) -> io::Result<()> {
    let line = UnixStream::connect(control)?;
    writeln!(&line, "{}", std::process::id())?;
    let mut call = None;
    for order in BufReader::new(&line).lines() {
        let mut answer = None;
        match serde_json::from_str(&order?)? {
            Order::Call { socket, request } => {
                let stream = UnixStream::connect(socket)?;
                ipc::send(&stream, &request)?;
                call = Some(stream);
            }
            Order::Answer => {
                if let Some(stream) = call.take() {
                    answer = Receiver::new(&stream).receive::<Response>()?;
                }
            }
            Order::HangUp => drop(call.take()),
        }
        writeln!(&line, "{}", serde_json::to_string(&answer)?)?;
    }
    Ok(())
}

/// The agents, and all that they start. They run for as long as this driver does.
struct Callers {
    lines: BTreeMap<u32, BufReader<UnixStream>>,
    family: Family,
    _dir: Directory,
}
fn people() -> Vec<Kin> {
    let below = |name, program, children| kin(name, program, Terminal::Inherited, children);
    let server = |caller: Caller| below(caller.server(), "ono", vec![]);
    let nested = |name, caller| below(name, "claude", vec![server(caller)]);
    let shell = vec![
        server(Caller::ItsScript),
        nested("nested in the shell", Caller::NestedInShell),
    ];
    let agent = vec![
        server(Caller::TheAgent),
        below("the shell", "sh", shell),
        nested("nested in place", Caller::NestedInPlace),
    ];
    let wrapped = vec![nested("wrapped", Caller::BehindAWrapper)];
    let first = |name, program, children| kin(name, program, Terminal::None, children);
    vec![
        first("agent", "claude", agent),
        first("daemon's", "claude", vec![server(Caller::TheDaemons)]),
        first("other", "claude", vec![server(Caller::TheOther)]),
        first("wrapper", "sh", wrapped),
    ]
}
impl Callers {
    fn start() -> Done<Self> {
        fn count(kin: &[Kin]) -> usize {
            kin.iter().map(|k| 1 + count(&k.children)).sum()
        }
        let dir = machine::short();
        let control = dir.0.join("control");
        let listener = UnixListener::bind(&control)?;
        let people = people();
        let all = count(&people);
        let path = control.to_str().ok_or("a path that is no text")?;
        let family = Family::start(&dir.0, people, &["kin", path]);
        let mut lines = BTreeMap::new();
        for _ in 0..all {
            let mut line = BufReader::new(listener.accept()?.0);
            let mut pid = String::new();
            line.read_line(&mut pid)?;
            lines.insert(pid.trim().parse()?, line);
        }
        Ok(Self {
            lines,
            family,
            _dir: dir,
        })
    }
    fn process(&self, name: &str) -> Done<ProcessIdentity> {
        let found = ProcessIdentity::of(self.family.pid(name));
        Ok(found.ok_or_else(|| format!("{name} is gone"))?)
    }
    fn tell(&mut self, by: Caller, order: &Order) -> Done<Option<Response>> {
        let pid = self.family.pid(by.server());
        let line = self.lines.get_mut(&pid).ok_or("it takes no orders")?;
        writeln!(line.get_mut(), "{}", serde_json::to_string(order)?)?;
        let mut told = String::new();
        line.read_line(&mut told)?;
        Ok(serde_json::from_str(&told)?)
    }
}

// ─── binding, turns ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Began {
    Opened,
    Adopted,
    Found,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Says {
    Idle,
    Rests,
    Works,
    Blocked,
}
impl Says {
    fn status(self) -> Status {
        match self {
            Self::Idle => Status::Done,
            Self::Rests => Status::Resting,
            Self::Works => Status::Working,
            Self::Blocked => Status::Blocked {
                kind: "permission".into(),
            },
        }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Place {
    InTheTab,
    InADaemon,
    Copied,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum End {
    Lives,
    HasEnded,
    IsAnother,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Meanwhile {
    Quiet,
    HangsUp,
    RexIsSilent,
}
#[derive(Clone, Copy, Serialize)]
enum Of {
    Mine,
    Theirs,
}
#[derive(Clone, Copy, Serialize)]
struct Logged {
    of: Of,
    turn: usize,
    state: State,
}

#[derive(Clone, Serialize)]
struct BindingView {
    harness: Option<Harness>,
    began: Began,
    end: End,
    place: Place,
    view: Says,
    coming: Vec<Says>,
    turn: usize,
    turns: usize,
    call: Option<Caller>,
    said: State,
    waits: bool,
    answer: Answer,
    by: Option<Caller>,
    logged: Option<Logged>,
}

struct Call {
    stream: UnixStream,
    caller: Chain,
    request: Request,
}

/// Its tab, where the caller can hang up while onod reads it.
struct Watched<'a> {
    rex: &'a mut Rex,
    upon_read: Option<&'a mut dyn FnMut()>,
}
impl Tab for Watched<'_> {
    fn read(&mut self, deadline: u64) -> Option<TabRead> {
        let read = self.rex.read(deadline);
        if let Some(happens) = self.upon_read.take() {
            happens();
        }
        read
    }
    fn pending(&mut self, deadline: u64) -> Option<Change> {
        self.rex.pending(deadline)
    }
    fn processed_seq(&self) -> u64 {
        self.rex.processed_seq()
    }
    fn screen(&mut self, deadline: u64) -> Option<Screen> {
        self.rex.screen(deadline)
    }
    fn send(&mut self, text: &str) {
        self.rex.send(text)
    }
    fn enter(&mut self) {
        self.rex.enter()
    }
    fn delete_text(&mut self) {
        self.rex.delete_text()
    }
    fn escape(&mut self) -> bool {
        self.rex.escape()
    }
    fn ctrl_c(&mut self) -> bool {
        self.rex.ctrl_c()
    }
    fn dismiss_banner(&mut self) -> bool {
        self.rex.dismiss_banner()
    }
}

/// How onod knows the agents of the tabs: "s", "t", and "w" with a shell around its agent.
struct Binding {
    callers: Callers,
    listener: UnixListener,
    socket: PathBuf,
    _dir: Directory,
    host: Host,
    other: Rex,
    roots: Roots,
    coming: VecDeque<Says>,
    prompts: usize,
    call: Option<Call>,
    seen: BindingView,
    /// The harness that it begins with, if the model does not open one.
    at_first: Option<Harness>,
}

/// The turns of this session, in order.
fn turns(s: &Session) -> impl Iterator<Item = &str> {
    let events = s.events().iter();
    events
        .filter(|e| matches!(e.event, Lifecycle::Working))
        .map(|e| e.id.as_str())
}
fn number(s: &Session, turn: &str) -> Done<usize> {
    let at = turns(s).position(|t| t == turn);
    Ok(at.ok_or("a turn that never began")? + 1)
}
fn reports(events: &[Event]) -> impl Iterator<Item = (&str, State, &str)> {
    events.iter().filter_map(|e| match &e.event {
        Lifecycle::Reported {
            turn,
            state,
            summary,
        } => Some((turn.as_str(), State::of(*state), summary.as_str())),
        _ => None,
    })
}
fn events(s: &Session) -> Vec<Event> {
    s.events().iter().cloned().collect()
}

impl Binding {
    fn new(at_first: Option<Harness>) -> Done<Self> {
        let dir = machine::short();
        let socket = dir.0.join("onod");
        let mut own = Self {
            callers: Callers::start()?,
            listener: UnixListener::bind(&socket)?,
            socket,
            _dir: dir,
            host: Host::new(event::Harness::Claude),
            other: Rex::default(),
            roots: Roots::new(),
            coming: VecDeque::new(),
            prompts: 0,
            call: None,
            seen: Self::unopened(),
            at_first,
        };
        own.reset()?;
        Ok(own)
    }
    fn unopened() -> BindingView {
        BindingView {
            harness: None,
            began: Began::Opened,
            end: End::Lives,
            place: Place::InTheTab,
            view: Says::Idle,
            coming: vec![],
            turn: 0,
            turns: 0,
            call: None,
            said: State::Finished,
            waits: false,
            answer: Answer::Silence,
            by: None,
            logged: None,
        }
    }
    fn reset(&mut self) -> Done<()> {
        self.call = None;
        self.coming.clear();
        self.seen = Self::unopened();
        if let Some(harness) = self.at_first {
            self.open(harness, Began::Opened)?;
        }
        Ok(())
    }

    fn open(&mut self, harness: Harness, began: Began) -> Done<()> {
        let agent = self.callers.process("agent")?;
        let by_hand = (began != Began::Opened).then_some(agent);
        // The `idle` and the `working` below are those with which `agy` ends its start.
        self.host = match by_hand {
            None => Host::launched(harness.real(), PROMPT),
            by_hand => Host::with_agent(harness.real(), by_hand),
        };
        let h = &mut self.host;
        h.tab.reporter = by_hand.map(|agent| agent.pid);
        if began == Began::Adopted {
            h.log.adopt("s", Names::adopted(None, None))?;
        }
        h.report(Status::Idle);
        h.report(Status::Working);
        let conversation = Conversation {
            id: "c1".into(),
            transcript: None,
        };
        h.log.converse("s", conversation, &Moment::Start, false)?;

        let place = TabPlace {
            tab: tab_in(1).0,
            by_hand: None,
            ..h.s().place().cloned().ok_or("no place")?
        };
        let claude = event::Harness::Claude;
        h.log
            .place("t", claude, "boot", place, Names::default(), None)?;
        self.other = Rex {
            home: 1,
            ..Rex::default()
        };
        for status in [Status::Idle, Status::Working] {
            // The simulated host has one tab of its own, so this one's reports go by hand.
            std::mem::swap(&mut h.tab, &mut self.other);
            h.queue(RecordId::Main, status);
            while let Some(change) = h.tab.pending.pop_front() {
                h.log.change("t", change, &h.time)?;
            }
            std::mem::swap(&mut h.tab, &mut self.other);
        }
        self.roots = Roots::from([
            ("s".into(), agent),
            ("t".into(), self.callers.process("other")?),
            ("w".into(), self.callers.process("wrapper")?),
        ]);
        (self.seen.harness, self.seen.began) = (Some(harness), began);
        self.look()
    }

    fn look(&mut self) -> Done<()> {
        let s = self.host.s();
        let left = self.host.tab.pending.len();
        while self.coming.len() > left {
            self.coming.pop_front();
        }
        let seen = &mut self.seen;
        seen.coming = self.coming.iter().copied().collect();
        seen.view = match &s.records()[&RecordId::Main].status {
            Status::Idle | Status::Done => Says::Idle,
            Status::Working => Says::Works,
            Status::Resting => Says::Rests,
            Status::Blocked { .. } => Says::Blocked,
            other => return Err(format!("nobody said {other:?}").into()),
        };
        seen.turn = s.turn().map_or(Ok(0), |turn| number(s, turn))?;
        seen.turns = turns(s).count();
        seen.place = if s.copy().is_some() {
            Place::Copied
        } else if s.goes_on_elsewhere() {
            Place::InADaemon
        } else {
            Place::InTheTab
        };
        Ok(())
    }

    fn last(&self) -> Says {
        self.coming.back().copied().unwrap_or(self.seen.view)
    }
    fn may_say(&self, says: Says) -> bool {
        let last = self.last();
        self.coming.len() < 2
            && match says {
                Says::Idle => last != Says::Idle,
                Says::Works => last != Says::Works,
                Says::Rests => last == Says::Works && self.seen.harness == Some(Harness::Claude),
                Says::Blocked => last == Says::Works,
            }
    }

    fn prompt(&mut self, by_itself: bool, is_read: bool) -> Done<()> {
        self.prompts += 1;
        let native = format!("p{}", self.prompts);
        let h = &mut self.host;
        let (moment, text) = if by_itself {
            h.log.unprompted("s", Some(&native))?;
            (AgentPrompt, None)
        } else {
            h.log.prompted("s", &native)?;
            (Prompt, Some("a person's"))
        };
        h.tab.timeout = !is_read;
        h.log.hook("s", moment, text, &mut h.tab, &h.time)?;
        h.tab.timeout = false;
        Ok(())
    }

    fn move_to(&mut self, to: Place) -> Done<()> {
        let log = &mut self.host.log;
        log.goes_on_in_its_tab("s")?;
        match to {
            Place::InTheTab => {}
            Place::InADaemon => log.goes_on_in("s", self.callers.process("daemon's")?)?,
            Place::Copied => log.note_move(
                "s",
                Moved {
                    from: "c1".into(),
                    copy: "c2".into(),
                },
            )?,
        }
        Ok(())
    }

    fn calls(&mut self, by: Caller, harness: Harness, said: State) -> Done<()> {
        let request = Box::new(by.request(harness, said));
        let socket = self.socket.clone();
        self.callers.tell(by, &Order::Call { socket, request })?;
        let (stream, _) = self.listener.accept()?;
        let caller = caller::connected(&stream)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let request = Receiver::new(&stream).receive()?.ok_or("no request")?;
        self.call = Some(Call {
            stream,
            caller,
            request,
        });
        let seen = &mut self.seen;
        (seen.call, seen.said, seen.waits) = (Some(by), said, true);
        Ok(())
    }

    /// In the order of `Engine::report_status`.
    fn answers(&mut self, by: Caller, call: Call, meanwhile: Meanwhile) -> Done<()> {
        let Request::ReportStatus {
            state,
            summary,
            marks,
        } = &call.request
        else {
            return Err("another request".into());
        };
        let summary = Summary::new(summary).map_err(|why| why.to_string())?;
        let mut said = Receiver::new(&call.stream);
        let before = [events(self.host.s()), events(self.host.log.session("t")?)];
        let whose = report::whose(&self.host.log, &self.roots, &call.caller, marks);
        let result = match whose.map(str::to_owned) {
            Err(why) => Err(why),
            Ok(id) => {
                let h = &mut self.host;
                let rex = if id == "s" {
                    &mut h.tab
                } else {
                    &mut self.other
                };
                rex.timeout = meanwhile == Meanwhile::RexIsSilent;
                let callers = &mut self.callers;
                let mut hung_up = Ok(None);
                let mut hangs_up = || hung_up = callers.tell(by, &Order::HangUp);
                let mut tab = Watched {
                    rex,
                    upon_read: (meanwhile == Meanwhile::HangsUp).then_some(&mut hangs_up),
                };
                let waits = || said.patience() == Patience::Waits;
                let state = *state;
                let result = h
                    .log
                    .report(&id, state, &summary, &mut tab, &h.time, waits)?;
                tab.rex.timeout = false;
                hung_up?;
                result
            }
        };
        self.seen.answer = Answer::of(&result)?;
        self.seen.by = Some(by);
        (self.seen.call, self.seen.waits) = (None, false);
        for ((id, of), before) in [("s", Of::Mine), ("t", Of::Theirs)].into_iter().zip(before) {
            let s = self.host.log.session(id)?;
            let now = events(s);
            let new = now.get(before.len()..).unwrap_or_default();
            for (turn, state, text) in reports(new) {
                if text != SUMMARY || self.seen.logged.is_some() {
                    return Err("another report than the one that was made".into());
                }
                let turn = number(s, turn)?;
                self.seen.logged = Some(Logged { of, turn, state });
            }
        }
        Ok(())
    }

    fn after(&mut self) {
        let seen = &mut self.seen;
        (seen.answer, seen.by, seen.logged) = (Answer::Silence, None, None);
    }
}

fn arg<T: DeserializeOwned>(args: &[serde_json::Value], at: usize) -> Done<T> {
    let value = args.get(at).ok_or("an argument is missing")?;
    Ok(serde_json::from_value(value.clone())?)
}

trait Driver {
    fn reset(&mut self) -> Done<()>;
    /// Whether the action was possible.
    fn step(&mut self, action: &str, args: &[serde_json::Value]) -> Done<bool>;
    fn view(&self) -> Done<serde_json::Value>;
}

impl Driver for Binding {
    fn reset(&mut self) -> Done<()> {
        Binding::reset(self)
    }
    fn view(&self) -> Done<serde_json::Value> {
        Ok(serde_json::to_value(&self.seen)?)
    }
    fn step(&mut self, action: &str, args: &[serde_json::Value]) -> Done<bool> {
        if action == "opens" {
            let is_free = self.seen.harness.is_none() || self.seen.end != End::Lives;
            if !is_free || self.call.is_some() {
                return Ok(false);
            }
            self.coming.clear();
            self.seen = Self::unopened();
            self.open(arg(args, 0)?, arg(args, 1)?)?;
            return Ok(true);
        }
        let Some(harness) = self.seen.harness else {
            return Ok(false);
        };
        let is_open = self.seen.end != End::HasEnded;
        let is_claude = is_open && harness == Harness::Claude;
        match action {
            "rex_says" if is_open && self.may_say(arg(args, 0)?) => {
                let says: Says = arg(args, 0)?;
                self.after();
                self.host.queue(RecordId::Main, says.status());
                self.coming.push_back(says);
                if arg(args, 1)? {
                    self.host.flush();
                }
            }
            "onod_hears" if is_open && !self.coming.is_empty() => {
                self.after();
                self.host.flush();
            }
            "prompt_comes" if is_claude && self.last() != Says::Blocked => {
                self.after();
                self.prompt(arg(args, 0)?, arg(args, 1)?)?;
            }
            "time_passes" if is_open => {
                self.after();
                self.host.tick(5_000);
            }
            "conversation_moves" if is_claude && self.seen.place != arg(args, 0)? => {
                self.after();
                self.move_to(arg(args, 0)?)?;
            }
            "agent_goes" if self.seen.end == End::Lives && arg::<End>(args, 0)? != End::Lives => {
                self.after();
                self.seen.end = arg(args, 0)?;
                if self.seen.end == End::HasEnded {
                    self.host.log.leave("s")?;
                    self.host.tab.pending.clear();
                } else if let Some(root) = self.roots.get_mut("s") {
                    root.started -= 1;
                }
            }
            "calls" | "reports" if self.call.is_none() => {
                let by = arg(args, 0)?;
                let is_own = matches!(by, Caller::TheAgent | Caller::ItsSubagent);
                let is_plain = arg::<State>(args, 1)? == State::Finished;
                if !is_own && (action == "reports" || !is_plain) {
                    return Ok(false);
                }
                self.after();
                self.calls(by, harness, arg(args, 1)?)?;
                if action == "reports" {
                    let call = self.call.take().ok_or("nobody calls")?;
                    self.answers(by, call, Meanwhile::Quiet)?;
                }
            }
            "caller_hangs_up" if self.seen.waits => {
                let by = self.seen.call.ok_or("nobody calls")?;
                self.after();
                self.callers.tell(by, &Order::HangUp)?;
                self.seen.waits = false;
            }
            "onod_answers" => {
                let meanwhile: Meanwhile = arg(args, 0)?;
                if meanwhile == Meanwhile::HangsUp && !self.seen.waits {
                    return Ok(false);
                }
                let (Some(by), Some(call)) = (self.seen.call, self.call.take()) else {
                    return Ok(false);
                };
                self.after();
                self.answers(by, call, meanwhile)?;
            }
            _ => return Ok(false),
        }
        self.look()?;
        Ok(true)
    }
}

// ─── served ──────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Worker {
    Nobody,
    Old,
    New,
}

#[derive(Clone, Serialize)]
struct ServedView {
    harness: Option<Harness>,
    worker: Worker,
    has_rex: bool,
    works: bool,
    taken: usize,
    told: usize,
    stood_in: usize,
    answer: Answer,
}

struct Served {
    // In the order in which they end: whoever is connected first, then onod, then Rex.
    socket: Option<WebSocket<TcpStream>>,
    machine: Option<Machine>,
    rex: Option<RexServer>,
    callers: Callers,
    seen: ServedView,
}

impl Served {
    fn new() -> Done<Self> {
        Ok(Self {
            socket: None,
            machine: None,
            rex: None,
            callers: Callers::start()?,
            seen: Self::unopened(),
        })
    }
    fn unopened() -> ServedView {
        ServedView {
            harness: None,
            worker: Worker::Nobody,
            has_rex: true,
            works: false,
            taken: 0,
            told: 0,
            stood_in: 0,
            answer: Answer::Silence,
        }
    }

    fn open(&mut self, harness: Harness, worker: Worker) -> Done<()> {
        let mut machine = Machine::new(None);
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        let start = Start::for_launch(harness.real(), PROMPT);
        log.place("s", harness.real(), "boot", place, Names::default(), start)?;
        drop(log);
        let agent = self.callers.process("agent")?;
        let rex = RexServer::start(machine::short(), agent.pid);
        machine.rex = rex.socket.clone();
        if harness == Harness::Agy {
            // The `idle` of its start came before onod was there. So onod waits for it, up to
            // 15 seconds, while the agent reports in its first turn.
            rex.says("working");
        }
        self.rex = Some(rex);
        self.machine = Some(machine);
        self.seen.harness = Some(harness);
        self.start(worker)
    }

    /// onod starts, and this worker lets it connect.
    fn start(&mut self, worker: Worker) -> Done<()> {
        let machine = self.machine.as_mut().ok_or("no machine")?;
        let link = machine.link(TOKEN);
        if worker == Worker::Nobody {
            // Without an approval it stays on its own.
            let _ = std::fs::remove_file(machine.dir.0.join("approval.json"));
        } else {
            machine.approve(&link);
            link.save(&machine.state())?;
        }
        machine.start();
        (self.seen.worker, self.seen.told, self.seen.stood_in) = (worker, 0, 0);
        let mut features = vec!["effort", "names", "adopt"];
        if worker == Worker::New {
            features.push("reports");
        }
        if worker != Worker::Nobody {
            let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
            let hello = json!({"type": "hello", "features": features, "adopted": []});
            socket.send(Message::text(hello.to_string()))?;
            self.socket = Some(socket);
        }
        self.until(|s| !s.closing() && s.records().contains_key(&RecordId::Main))
    }

    fn log<T>(&self, f: impl FnOnce(&Session) -> T) -> Done<T> {
        let machine = self.machine.as_ref().ok_or("no machine")?;
        let daemon = machine.daemon.as_ref().ok_or("no onod")?;
        Ok(daemon.with(|engine| Ok(f(engine.log().session("s")?)))?)
    }
    fn until(&self, f: impl Fn(&Session) -> bool) -> Done<()> {
        let deadline = Instant::now() + machine::LIMIT;
        while !self.log(&f)? {
            if Instant::now() > deadline {
                let journal = self.machine.as_ref().map(Machine::journal);
                return Err(format!("onod never knew: {}", journal.unwrap_or_default()).into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
    fn says(&mut self, state: &str, status: Status) -> Done<()> {
        self.rex.as_ref().ok_or("no Rex")?.says(state);
        self.seen.works = status == Status::Working;
        self.until(|s| s.records()[&RecordId::Main].status == status)
    }

    /// Everything that onod had to say before this has been heard.
    fn listen(&mut self) -> Done<()> {
        let Some(socket) = &mut self.socket else {
            return Ok(());
        };
        let key = Unresolved {
            message: "m".into(),
            session: "nobody".into(),
            attempt: "a".into(),
        };
        let confirm = json!({"type": "confirm", "key": key});
        socket.send(Message::text(confirm.to_string()))?;
        loop {
            let message = read_message(|| socket.read())?;
            let said: serde_json::Value = serde_json::from_str(message.to_text()?)?;
            if said["type"] == "event" {
                let event: Event = serde_json::from_value(said["event"].clone())?;
                match event.event {
                    Lifecycle::Reported { summary, .. } if summary == SUMMARY => {
                        self.seen.told += 1
                    }
                    Lifecycle::Unblocked {
                        record: Some(record),
                    } if record == "onod/reported" => self.seen.stood_in += 1,
                    _ => {}
                }
            } else if let Ok(HostReport::Confirmed { .. }) = serde_json::from_value(said) {
                return Ok(());
            }
        }
    }

    fn call(&mut self, by: Caller, said: State) -> Done<()> {
        let machine = self.machine.as_ref().ok_or("no machine")?;
        let socket = ipc::socket(&machine.state());
        let request = Box::new(by.request(self.seen.harness.ok_or("no agent")?, said));
        self.callers.tell(by, &Order::Call { socket, request })?;
        Ok(())
    }
    /// The caller goes while Rex holds back its answer. Only onod's log tells what became of it.
    fn call_and_hang_up(&mut self) -> Done<()> {
        const DROPPED: &str = "refused a report: nobody waits";
        let count = |machine: &Machine| machine.journal().matches(DROPPED).count();
        let before = self.machine.as_ref().map(count);
        self.rex.as_ref().ok_or("no Rex")?.hold();
        self.call(Caller::TheAgent, State::Stuck)?;
        let rex = self.rex.as_ref().ok_or("no Rex")?;
        if !rex.until_asked() {
            let journal = self.machine.as_ref().map(Machine::journal);
            return Err(format!("nobody asked Rex: {}", journal.unwrap_or_default()).into());
        }
        let hung_up = self.callers.tell(Caller::TheAgent, &Order::HangUp);
        rex.go_on();
        hung_up?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.machine.as_ref().map(count) == before {
            if Instant::now() > deadline {
                self.seen.answer = Answer::Taken;
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.seen.answer = Answer::HungUp;
        Ok(())
    }
    /// Whether onod may take a report of the agent's now.
    fn is_heard(&self) -> bool {
        let seen = &self.seen;
        seen.worker != Worker::Old && seen.has_rex && seen.works
    }
}

impl Driver for Served {
    fn reset(&mut self) -> Done<()> {
        self.socket = None;
        self.machine = None;
        self.rex = None;
        self.seen = Self::unopened();
        Ok(())
    }
    fn view(&self) -> Done<serde_json::Value> {
        Ok(serde_json::to_value(&self.seen)?)
    }
    fn step(&mut self, action: &str, args: &[serde_json::Value]) -> Done<bool> {
        let (has_rex, works) = (self.seen.has_rex, self.seen.works);
        if self.seen.harness.is_none() {
            if action != "opens" || matches!(arg(args, 0)?, Harness::Codex | Harness::Pi) {
                return Ok(false);
            }
            self.open(arg(args, 0)?, arg(args, 1)?)?;
            self.says("working", Status::Working)?;
            self.listen()?;
            return Ok(true);
        }
        let mut answer = Answer::Silence;
        match action {
            "turn_starts" if has_rex && !works => self.says("working", Status::Working)?,
            "turn_ends" if has_rex && works => self.says("done", Status::Done)?,
            "rex_goes" if has_rex && self.seen.taken > 0 => {
                self.rex.as_mut().ok_or("no Rex")?.stop();
                self.seen.has_rex = false;
                self.until(Session::closing)?;
            }
            "onod_starts_again" if has_rex => {
                self.socket = None;
                self.machine.as_mut().ok_or("no machine")?.daemon = None;
                self.start(arg(args, 0)?)?;
            }
            "calls" | "reports" => {
                let (by, said) = match action {
                    "reports" => (Caller::TheAgent, arg(args, 0)?),
                    _ => (arg(args, 0)?, State::Finished),
                };
                let is_other = matches!(
                    by,
                    Caller::ItsSubagent | Caller::ItsScript | Caller::TheDaemons
                );
                if action == "calls" && !is_other {
                    return Ok(false);
                }
                self.call(by, said)?;
                let response = self.callers.tell(by, &Order::Answer)?;
                answer = Answer::read(response.ok_or("onod hung up")?)?;
            }
            "calls_and_hangs_up" if self.is_heard() => {
                self.call_and_hang_up()?;
                answer = self.seen.answer;
            }
            _ => return Ok(false),
        }
        self.seen.answer = answer;
        self.listen()?;
        self.seen.taken = self.log(|s| reports(&events(s)).count())?;
        Ok(true)
    }
}

// ─── owed ────────────────────────────────────────────────────────────────────

#[derive(Clone, Serialize)]
struct RestingView {
    harness: Option<Harness>,
    is_at_rest: bool,
    count: usize,
    rests: usize,
    answer: Answer,
}

struct Resting {
    host: Option<Host>,
    seen: RestingView,
    /// Rex says too that the agent rests.
    is_shown: bool,
}
impl Resting {
    fn new() -> Self {
        let seen = RestingView {
            harness: None,
            is_at_rest: false,
            count: 0,
            rests: 0,
            answer: Answer::Silence,
        };
        Self {
            host: None,
            seen,
            is_shown: false,
        }
    }
    fn look(&mut self) {
        let Some(host) = &self.host else {
            return;
        };
        let s = host.s();
        let open = s.turn();
        let events = events(s);
        let own = reports(&events).filter(|(turn, ..)| Some(*turn) == open);
        self.seen.count = own.count();
        let is_rest = |e: &&Event| matches!(&e.event, Lifecycle::Resting { turn } if Some(turn.as_str()) == open);
        self.seen.rests = events.iter().filter(is_rest).count();
    }
}
/// The agent reports, and waits for the answer.
fn says(host: &mut Host, said: State) -> Done<Answer> {
    let summary = Summary::new(SUMMARY).map_err(|why| why.to_string())?;
    let (log, tab, time) = (&mut host.log, &mut host.tab, &host.time);
    let result = log.report("s", said.reported(), &summary, tab, time, || true)?;
    Answer::of(&result)
}
/// A hook of the agent's that has no prompt.
fn tells(host: &mut Host, moment: Moment) -> Done<()> {
    host.log
        .hook("s", moment, None, &mut host.tab, &host.time)?;
    Ok(())
}
/// After a rest. Rex has something to say only if it has said that the agent rests.
fn goes_on(host: &mut Host, harness: Harness, was_shown: bool) -> Done<()> {
    let moment = match harness {
        Harness::Agy => Moment::Other,
        _ => AgentPrompt,
    };
    tells(host, moment)?;
    if was_shown {
        host.report(Status::Working);
    }
    Ok(())
}

impl Driver for Resting {
    fn reset(&mut self) -> Done<()> {
        *self = Self::new();
        Ok(())
    }
    fn view(&self) -> Done<serde_json::Value> {
        Ok(serde_json::to_value(&self.seen)?)
    }
    fn step(&mut self, action: &str, args: &[serde_json::Value]) -> Done<bool> {
        let is_at_rest = self.seen.is_at_rest;
        let is_agy = self.seen.harness == Some(Harness::Agy);
        let Some(host) = &mut self.host else {
            let is_in_trouble = action == "opens_in_trouble";
            if action != "opens" && !is_in_trouble
                || matches!(arg(args, 0)?, Harness::Codex | Harness::Pi)
            {
                return Ok(false);
            }
            let harness: Harness = arg(args, 0)?;
            let mut host = Host::launched(harness.real(), PROMPT);
            host.report(Status::Idle);
            host.report(Status::Working);
            if is_in_trouble {
                tells(&mut host, Stopped { background: true })?;
                host.tick(600_000);
                goes_on(&mut host, harness, false)?;
                says(&mut host, State::Stuck)?;
                tells(&mut host, Stopped { background: true })?;
                host.tick(300_000);
            }
            self.host = Some(host);
            self.seen.harness = Some(harness);
            self.seen.is_at_rest = is_in_trouble;
            self.look();
            return Ok(true);
        };
        let mut answer = Answer::Silence;
        match action {
            "next_turn" => {
                tells(host, Stopped { background: false })?;
                host.report(Status::Done);
                host.report(Status::Working);
                self.seen.is_at_rest = false;
            }
            "comes_to_rest" if !is_at_rest => {
                let (is_shown, is_long) = (arg(args, 0)?, arg(args, 1)?);
                if is_shown && is_agy {
                    return Ok(false);
                }
                tells(host, Stopped { background: true })?;
                if is_shown {
                    host.report(Status::Resting);
                }
                if is_long {
                    host.tick(300_000);
                    host.tick(300_000);
                }
                self.is_shown = is_shown;
                self.seen.is_at_rest = true;
            }
            "goes_on" if is_at_rest => {
                let (reports, said): (bool, State) = (arg(args, 0)?, arg(args, 1)?);
                if !reports && said != State::Finished {
                    return Ok(false);
                }
                goes_on(host, self.seen.harness.ok_or("nobody")?, self.is_shown)?;
                self.seen.is_at_rest = false;
                if reports {
                    answer = says(host, said)?;
                }
            }
            "reports" if !(is_at_rest && self.is_shown) => {
                let (said, often) = (arg(args, 0)?, arg(args, 1)?);
                if often && said != State::Finished {
                    return Ok(false);
                }
                // Claude Code's subagent has called it, and the agent goes on resting.
                self.seen.is_at_rest &= !is_agy;
                for _ in 0..if often { 19 } else { 1 } {
                    answer = says(host, said)?;
                }
            }
            "five_minutes_pass" => host.tick(300_000),
            "onod_starts_again" => {
                if let Some(mut host) = self.host.take().map(Host::reopen) {
                    host.tab.pending.clear();
                    host.read();
                    self.host = Some(host);
                }
            }
            _ => return Ok(false),
        }
        self.seen.answer = answer;
        self.look();
        Ok(true)
    }
}

// ─── The driver ──────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Told {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<serde_json::Value>,
    },
    Quit,
}

fn main() -> Done<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut driver: Box<dyn Driver> = match args[..] {
        ["kin", control] => {
            let control = PathBuf::from(control);
            std::thread::spawn(move || {
                // Without the driver there is nothing left to do.
                let ended = take_orders(&control);
                std::process::exit(i32::from(ended.is_err()));
            });
            run_as_kin();
            return Ok(());
        }
        ["binding"] => Box::new(Binding::new(None)?),
        ["turns"] => Box::new(Binding::new(Some(Harness::Claude))?),
        ["served"] => Box::new(Served::new()?),
        ["owed"] => Box::new(Resting::new()),
        _ => return Err("which part?".into()),
    };
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Told::Quit => break,
            Told::Reset => {
                driver.reset()?;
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
