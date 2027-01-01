//! Drives `crates/onod/drive/role-change.spock` against the real `onod` daemon over its IPC socket,
//! with a fake WebSocket worker, `RexServer`, and paused `WorkerClock`.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/machine.rs"]
mod machine;
#[path = "../tests/common/rex_server.rs"]
mod rex_server;

use machine::{LIMIT, Machine, TOKEN, short};
use ono_harnesses::event::{Assignment, Harness, Role, Unresolved};
use onod::{
    daemon::WorkerClock,
    ipc::{self, Receiver, Request, Response, RoleChange, RoleTool},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    worker::{WorkerStatus, read_message},
};
use rex_server::RexServer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead},
    net::{Shutdown, TcpStream},
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{Error, Message, WebSocket};

type Done<T> = Result<T, Box<dyn std::error::Error>>;

const PROJECT: &str = "forecast";

fn parent() -> ProcessIdentity {
    ProcessIdentity::of(std::os::unix::process::parent_id()).unwrap()
}

fn assigned(project: Option<&str>) -> Assignment {
    Assignment {
        role: Role::Worker,
        project_id: project.map(str::to_owned),
        project_name: None,
        instructions: String::new(),
        revision: 1,
    }
}

fn sample_change() -> RoleChange {
    RoleChange {
        name: RoleTool::ProjectsRole,
        arguments: serde_json::Map::from_iter([
            ("projectId".into(), json!(PROJECT)),
            ("role".into(), json!("build")),
            ("session".into(), json!("mac:s")),
        ]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Link {
    Down,
    Silent,
    Mute,
    Older,
    Knows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Listing {
    Listed,
    Pending,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Standing {
    Stranger,
    Unassigned,
    Nowhere,
    Member,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Idle,
    WaitingHello,
    Posed,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Why {
    NoTab,
    NotAdopted,
    NoProject,
    NotConnected,
    TooOld,
    NoTime,
    ByWorker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Heard {
    Nothing,
    Done,
    Refused(Why),
    Unsure,
    Unheard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum WorkerState {
    NotThere,
    Has,
    Applied,
    Denied,
    Broke,
}

fn classify_response(resp: Response) -> Done<Heard> {
    Ok(match resp {
        Response::Done => Heard::Done,
        Response::Error { message } => {
            if message == ipc::ROLE_UNCERTAIN {
                Heard::Unsure
            } else if message.contains("does not know this tab")
                || message.contains("does not run in the tab")
            {
                Heard::Refused(Why::NoTab)
            } else if message.contains("nobody has adopted") {
                Heard::Refused(Why::NotAdopted)
            } else if message.contains("no project") {
                Heard::Refused(Why::NoProject)
            } else if message.contains("not connected") {
                Heard::Refused(Why::NotConnected)
            } else if message.contains("too old") {
                Heard::Refused(Why::TooOld)
            } else if message.contains("time for this call was over") {
                Heard::Refused(Why::NoTime)
            } else {
                Heard::Refused(Why::ByWorker)
            }
        }
        other => return Err(format!("unexpected IPC response: {other:?}").into()),
    })
}

struct ActiveCall {
    stream: Option<UnixStream>,
    rx: mpsc::Receiver<Option<Response>>,
    _handle: JoinHandle<()>,
}

impl ActiveCall {
    fn start(socket_path: &std::path::Path) -> Done<Self> {
        let stream = UnixStream::connect(socket_path)?;
        let reader = stream.try_clone()?;
        reader.set_read_timeout(Some(LIMIT))?;
        ipc::send(
            &stream,
            &Request::ChangeRole {
                change: sample_change(),
            },
        )?;
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let reply = Receiver::new(&reader).receive().ok().flatten();
            let _ = tx.send(reply);
        });
        Ok(Self {
            stream: Some(stream),
            rx,
            _handle: handle,
        })
    }

    fn cancel(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
            drop(stream);
        }
    }

    fn try_recv(&self, wait: Duration) -> Option<Option<Response>> {
        self.rx.recv_timeout(wait).ok()
    }

    fn recv(&self) -> Done<Option<Response>> {
        Ok(self.rx.recv_timeout(LIMIT)?)
    }
}

impl Drop for ActiveCall {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Read all queued messages from the worker WebSocket up to a `confirm` fence,
/// returning all `role_change` frames received.
fn fence_and_collect(socket: &mut WebSocket<TcpStream>) -> Done<Vec<Value>> {
    let key = Unresolved {
        message: "fence".into(),
        session: "nobody".into(),
        attempt: "a".into(),
    };
    let confirm = json!({"type": "confirm", "key": key});
    socket.send(Message::text(confirm.to_string()))?;
    let mut role_changes = Vec::new();
    let deadline = Instant::now() + LIMIT;
    while Instant::now() < deadline {
        match read_message(|| socket.read()) {
            Ok(Message::Text(text)) => {
                let wire: Value = serde_json::from_str(&text)?;
                if wire["type"] == "role_change" {
                    role_changes.push(wire);
                } else if wire["type"] == "confirmed" && wire["key"]["session"] == "nobody" {
                    return Ok(role_changes);
                }
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err("worker confirm fence timed out".into())
}

fn poll_role_change(socket: &mut WebSocket<TcpStream>, wait: Duration) -> Done<Option<Value>> {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        match read_message(|| socket.read()) {
            Ok(Message::Text(text)) => {
                let wire: Value = serde_json::from_str(&text)?;
                if wire["type"] == "role_change" {
                    return Ok(Some(wire));
                }
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(None)
}

fn read_standing(machine: &Machine, by_hand: bool) -> Done<Standing> {
    let daemon = machine.daemon.as_ref().ok_or("no daemon")?;
    let (managed, project) = daemon.with(|e| {
        let s = e.log().session("s")?;
        Ok((
            s.is_managed(),
            s.assignment().and_then(|a| a.project_id.clone()),
        ))
    })?;
    Ok(if !managed {
        Standing::Stranger
    } else if project.is_some() {
        Standing::Member
    } else if by_hand {
        Standing::Unassigned
    } else {
        Standing::Nowhere
    })
}

// ─── Model 1: full protocol walk (`call`) ────────────────────────────────────

#[derive(Serialize)]
struct CallView {
    link: Link,
    said_roles: Bool,
    said_inbox: Bool,
    by_hand: Bool,
    listing: Listing,
    standing: Standing,
    phase: Phase,
    heard: Heard,
    worker: WorkerState,
    arrived: u8,
    reconnects: u8,
}
type Bool = bool;

struct CallDriver {
    socket: Option<WebSocket<TcpStream>>,
    machine: Machine,
    clock: WorkerClock,
    _rex: RexServer,
    active: Option<ActiveCall>,
    current_req: Option<String>,
    next_assign_rev: u32,
    adopt_seq: u32,
    view: CallView,
}

impl CallDriver {
    fn new(seed: u64) -> Done<Self> {
        let (by_hand, listing) = match seed % 4 {
            0 => (false, Listing::Listed),
            1 => (true, Listing::Listed),
            2 => (true, Listing::Pending),
            _ => (true, Listing::Absent),
        };
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock.clone();
        let mut log = Log::open(machine.state().join("sessions"))?;
        let mut place = rex_server::place(&machine.dir.0);
        if by_hand {
            place.by_hand = Some(parent());
        }
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        if !by_hand {
            log.assign("s", assigned(Some(PROJECT)))?;
        }
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let deadline = Instant::now() + LIMIT;
        while !machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| Ok(!e.log().session("s")?.closing()))?
        {
            if Instant::now() >= deadline {
                return Err("session stayed closing".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        let standing = if by_hand {
            Standing::Stranger
        } else {
            Standing::Member
        };
        Ok(Self {
            socket: None,
            machine,
            clock,
            _rex: rex,
            active: None,
            current_req: None,
            next_assign_rev: 2,
            adopt_seq: 0,
            view: CallView {
                link: Link::Down,
                said_roles: false,
                said_inbox: false,
                by_hand,
                listing,
                standing,
                phase: Phase::Idle,
                heard: Heard::Nothing,
                worker: WorkerState::NotThere,
                arrived: 0,
                reconnects: 0,
            },
        })
    }

    fn sync_standing(&mut self) -> Done<()> {
        let daemon = self.machine.daemon.as_ref().ok_or("no daemon")?;
        let (managed, assigned_opt) = daemon.with(|e| {
            let s = e.log().session("s")?;
            Ok((s.is_managed(), s.assignment().cloned()))
        })?;
        self.view.standing = if !managed {
            Standing::Stranger
        } else {
            match assigned_opt {
                None => Standing::Unassigned,
                Some(a) if a.project_id.is_some() => Standing::Member,
                Some(_) => Standing::Nowhere,
            }
        };
        Ok(())
    }

    /// Observe whether an in-flight call finishes with a response or poses to the worker.
    fn settle_after_hello_phase(&mut self) -> Done<()> {
        let call = self.active.as_ref().ok_or("no active call")?;
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(resp) = call.try_recv(Duration::from_millis(10)) {
                let resp = resp.ok_or("IPC closed unexpectedly")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                self.active = None;
                return Ok(());
            }
            if let Some(socket) = &mut self.socket
                && let Some(wire) = poll_role_change(socket, Duration::from_millis(10))?
            {
                self.current_req = wire["request"].as_str().map(str::to_owned);
                self.view.arrived = self.view.arrived.saturating_add(1).min(2);
                self.view.worker = WorkerState::Has;
                self.view.phase = Phase::Posed;
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "call neither answered nor posed: {}",
                    self.machine.journal()
                )
                .into());
            }
        }
    }

    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool> {
        match action {
            "connects" => {
                if self.view.link != Link::Down || self.view.reconnects >= 2 {
                    return Ok(false);
                }
                let mut socket =
                    tungstenite::accept(self.machine.knock()).map_err(|e| e.to_string())?;
                socket
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_millis(20)))?;
                self.machine.until("connection", |s| {
                    matches!(s, WorkerStatus::Connected { .. })
                });
                // Check for a broken `replays` mutant without sending any worker message
                // (a message before `hello` would mark the worker as `Older`).
                if poll_role_change(&mut socket, Duration::from_millis(60))?.is_some() {
                    self.view.arrived = self.view.arrived.saturating_add(1).min(2);
                }
                self.socket = Some(socket);
                self.view.link = Link::Silent;
                self.view.said_roles = false;
                self.view.said_inbox = false;
                self.view.reconnects += 1;
                Ok(true)
            }
            "disconnects" => {
                if self.view.link == Link::Down {
                    return Ok(false);
                }
                if let Some(mut socket) = self.socket.take() {
                    let _ = socket.close(None);
                    let _ = socket.get_ref().shutdown(Shutdown::Both);
                }
                self.machine
                    .until("offline", |s| !matches!(s, WorkerStatus::Connected { .. }));
                self.view.link = Link::Down;
                self.view.said_roles = false;
                self.view.said_inbox = false;
                if matches!(self.view.phase, Phase::Posed | Phase::WaitingHello) {
                    let call = self.active.as_ref().ok_or("no active call")?;
                    if let Some(resp) = call.try_recv(Duration::from_millis(300)) {
                        let resp = resp.ok_or("IPC closed on disconnect")?;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                        self.active = None;
                        self.current_req = None;
                    }
                    // If `replays` mutant kept the question open without answering, `phase` stays Posed.
                }
                Ok(true)
            }
            "stays_silent" => {
                if self.view.link != Link::Silent {
                    return Ok(false);
                }
                self.clock.advance_ms(2_000);
                self.view.link = Link::Mute;
                if self.view.phase == Phase::WaitingHello {
                    self.settle_after_hello_phase()?;
                }
                Ok(true)
            }
            "says_something_else" => {
                if self.view.link != Link::Silent {
                    return Ok(false);
                }
                let socket = self.socket.as_mut().ok_or("no socket")?;
                socket.send(Message::text("pong"))?;
                let _ = fence_and_collect(socket)?;
                self.view.link = Link::Older;
                if self.view.phase == Phase::WaitingHello {
                    self.settle_after_hello_phase()?;
                }
                Ok(true)
            }
            "says_hello" => {
                if !matches!(self.view.link, Link::Silent | Link::Mute) {
                    return Ok(false);
                }
                let roles: bool = serde_json::from_value(args[0].clone())?;
                let inbox: bool = serde_json::from_value(args[1].clone())?;
                let mut features = vec!["adopt"];
                if roles {
                    features.push("role_changes");
                }
                if inbox {
                    features.push("inbox");
                }
                let adopted = if self.view.by_hand {
                    match self.view.listing {
                        Listing::Listed => json!([{"session": "s", "pending": false}]),
                        Listing::Pending => json!([{"session": "s", "pending": true}]),
                        Listing::Absent => json!([]),
                    }
                } else {
                    json!([])
                };
                let hello = json!({"type": "hello", "features": features, "adopted": adopted});
                let socket = self.socket.as_mut().ok_or("no socket")?;
                socket.send(Message::text(hello.to_string()))?;
                let frames = fence_and_collect(socket)?;
                self.view.link = Link::Knows;
                self.view.said_roles = roles;
                self.view.said_inbox = inbox;
                self.sync_standing()?;
                if self.view.phase == Phase::WaitingHello {
                    if let Some(wire) = frames.into_iter().next() {
                        self.current_req = wire["request"].as_str().map(str::to_owned);
                        self.view.arrived = self.view.arrived.saturating_add(1).min(2);
                        self.view.worker = WorkerState::Has;
                        self.view.phase = Phase::Posed;
                    } else {
                        self.settle_after_hello_phase()?;
                    }
                } else if !frames.is_empty() {
                    self.view.arrived = self.view.arrived.saturating_add(frames.len() as u8).min(2);
                }
                Ok(true)
            }
            "adopts" => {
                if self.view.link != Link::Knows
                    || self.view.listing != Listing::Pending
                    || self.view.standing != Standing::Stranger
                    || matches!(self.view.phase, Phase::WaitingHello | Phase::Posed)
                {
                    return Ok(false);
                }
                self.adopt_seq += 1;
                let cmd = json!({
                    "type": "host_command",
                    "request": format!("adopt-{}", self.adopt_seq),
                    "host": "mac",
                    "session": "s",
                    "command": {"name": "agents_adopt", "args": {}},
                    "label": "tab",
                });
                let socket = self.socket.as_mut().ok_or("no socket")?;
                socket.send(Message::text(cmd.to_string()))?;
                let deadline = Instant::now() + LIMIT;
                while read_standing(&self.machine, self.view.by_hand)? == Standing::Stranger {
                    if Instant::now() >= deadline {
                        return Err("adoption did not complete".into());
                    }
                    let _ = poll_role_change(socket, Duration::from_millis(10))?;
                }
                self.view.listing = Listing::Listed;
                self.sync_standing()?;
                Ok(true)
            }
            "assigns" => {
                if !matches!(self.view.link, Link::Knows | Link::Older)
                    || self.view.standing == Standing::Stranger
                    || matches!(self.view.phase, Phase::WaitingHello | Phase::Posed)
                {
                    return Ok(false);
                }
                let project: bool = serde_json::from_value(args[0].clone())?;
                let rev = self.next_assign_rev;
                self.next_assign_rev += 1;
                let assign = json!({
                    "type": "assign",
                    "session": "s",
                    "assignment": {
                        "role": "worker",
                        "projectId": if project { json!(PROJECT) } else { Value::Null },
                        "projectName": Value::Null,
                        "instructions": "",
                        "revision": rev,
                    }
                });
                let socket = self.socket.as_mut().ok_or("no socket")?;
                socket.send(Message::text(assign.to_string()))?;
                let _ = fence_and_collect(socket)?;
                self.sync_standing()?;
                Ok(true)
            }
            "asks" => {
                if self.view.phase != Phase::Idle {
                    return Ok(false);
                }
                let call = ActiveCall::start(&ipc::socket(&self.machine.state()))?;
                self.active = Some(call);
                if self.view.link == Link::Silent {
                    // Intact onod waits for hello; a `tab_before_hello` mutant refuses immediately.
                    if let Some(resp) = self
                        .active
                        .as_ref()
                        .unwrap()
                        .try_recv(Duration::from_millis(100))
                    {
                        let resp = resp.ok_or("IPC closed unexpectedly")?;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                        self.active = None;
                    } else {
                        self.view.phase = Phase::WaitingHello;
                    }
                } else {
                    self.settle_after_hello_phase()?;
                }
                Ok(true)
            }
            "cancel_waiting" => {
                if self.view.phase != Phase::WaitingHello {
                    return Ok(false);
                }
                if let Some(mut call) = self.active.take() {
                    call.cancel();
                }
                thread::sleep(Duration::from_millis(120));
                self.view.phase = Phase::Ended;
                self.view.heard = Heard::Unheard;
                Ok(true)
            }
            "nudge" => {
                if self.view.phase != Phase::Posed {
                    return Ok(false);
                }
                let socket = self.socket.as_mut().ok_or("no socket")?;
                let extra = fence_and_collect(socket)?;
                if !extra.is_empty() {
                    self.view.arrived = self.view.arrived.saturating_add(extra.len() as u8).min(2);
                }
                Ok(true)
            }
            "worker_replies" => {
                if self.view.phase != Phase::Posed {
                    return Ok(false);
                }
                let kind: String = serde_json::from_value(args[0].clone())?;
                let req = self.current_req.take().ok_or("no current request")?;
                let socket = self.socket.as_mut().ok_or("no socket")?;
                match kind.as_str() {
                    "ReplyApplied" => {
                        let msg = json!({"type": "role_change_result", "request": req, "error": Value::Null});
                        socket.send(Message::text(msg.to_string()))?;
                        let resp = self
                            .active
                            .take()
                            .ok_or("no call")?
                            .recv()?
                            .ok_or("IPC closed")?;
                        self.view.worker = WorkerState::Applied;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                    }
                    "ReplyDenied" => {
                        let msg = json!({"type": "role_change_result", "request": req, "error": "forbidden"});
                        socket.send(Message::text(msg.to_string()))?;
                        let resp = self
                            .active
                            .take()
                            .ok_or("no call")?
                            .recv()?
                            .ok_or("IPC closed")?;
                        self.view.worker = WorkerState::Denied;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                    }
                    "ReplyBroke" => {
                        let msg = json!({"type": "role_change_result", "request": req, "error": ipc::ROLE_UNCERTAIN});
                        socket.send(Message::text(msg.to_string()))?;
                        let resp = self
                            .active
                            .take()
                            .ok_or("no call")?
                            .recv()?
                            .ok_or("IPC closed")?;
                        self.view.worker = WorkerState::Broke;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                    }
                    "ReplyMissingError" => {
                        let msg = json!({"type": "role_change_result", "request": req});
                        socket.send(Message::text(msg.to_string()))?;
                        // Intact onod ignores malformed JSON and waits until the 10s timeout.
                        let call = self.active.take().ok_or("no call")?;
                        let resp = match call.try_recv(Duration::from_millis(120)) {
                            Some(Some(resp)) => resp,
                            Some(None) => return Err("IPC closed".into()),
                            None => {
                                self.clock.advance_ms(10_000);
                                call.recv()?.ok_or("IPC closed after timeout")?
                            }
                        };
                        self.view.worker = WorkerState::Broke;
                        self.view.heard = classify_response(resp)?;
                        self.view.phase = Phase::Ended;
                    }
                    other => return Err(format!("unknown reply kind {other}").into()),
                }
                Ok(true)
            }
            "times_out" => {
                if !matches!(self.view.phase, Phase::WaitingHello | Phase::Posed) {
                    return Ok(false);
                }
                self.clock.advance_ms(10_000);
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed on timeout")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                self.current_req = None;
                Ok(true)
            }
            "calls_again" => {
                if self.view.phase != Phase::Ended {
                    return Ok(false);
                }
                self.view.phase = Phase::Idle;
                self.view.heard = Heard::Nothing;
                self.view.worker = WorkerState::NotThere;
                self.view.arrived = 0;
                self.current_req = None;
                Ok(true)
            }
            other => Err(format!("unknown action {other}").into()),
        }
    }
}

// ─── Model 2: narrow `tab_wait` (catches `skips_tab_wait`) ───────────────────

#[derive(Serialize)]
struct TabWaitView {
    phase: Phase,
    seen: Bool,
    heard: Heard,
}

struct TabWaitDriver {
    socket: WebSocket<TcpStream>,
    machine: Machine,
    rex: RexServer,
    active: Option<ActiveCall>,
    view: TabWaitView,
}

impl TabWaitDriver {
    fn new() -> Done<Self> {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock;
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        log.assign("s", assigned(Some(PROJECT)))?;
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        // Hold `com.superlogical.terminal.process` so `lacks_root() == true` (`may_know_soon == true`).
        rex.hold_process();
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))?;
        let hello = json!({"type": "hello", "features": ["adopt", "role_changes"], "adopted": []});
        socket.send(Message::text(hello.to_string()))?;
        let _ = fence_and_collect(&mut socket)?;
        // With `hold_process` active, `Engine::connect` blocks on `com.superlogical.terminal.process`,
        // so `link.is_none() && has_unlisted()` holds (`may_know_soon == true`).
        machine.until("connection", |s| {
            matches!(s, WorkerStatus::Connected { .. })
        });
        Ok(Self {
            socket,
            machine,
            rex,
            active: None,
            view: TabWaitView {
                phase: Phase::Idle,
                seen: false,
                heard: Heard::Nothing,
            },
        })
    }

    fn step(&mut self, action: &str) -> Done<bool> {
        match action {
            "ask_unseen" => {
                if self.view.phase != Phase::Idle {
                    return Ok(false);
                }
                let call = ActiveCall::start(&ipc::socket(&self.machine.state()))?;
                // Intact onod waits up to 300ms in wait_for_tab; `skips_tab_wait` refuses immediately.
                if let Some(Some(resp)) = call.try_recv(Duration::from_millis(60)) {
                    self.view.heard = classify_response(resp)?;
                    self.view.phase = Phase::Ended;
                } else {
                    self.active = Some(call);
                    self.view.phase = Phase::WaitingHello;
                }
                Ok(true)
            }
            "tab_arrives" => {
                if self.view.phase != Phase::WaitingHello || self.view.seen {
                    return Ok(false);
                }
                self.rex.go_on_process();
                self.view.seen = true;
                let wire = poll_role_change(&mut self.socket, LIMIT)?
                    .ok_or("role_change did not arrive after tab became known")?;
                let reply = json!({"type": "role_change_result", "request": wire["request"], "error": Value::Null});
                self.socket.send(Message::text(reply.to_string()))?;
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            "tab_times_out" => {
                if self.view.phase != Phase::WaitingHello || self.view.seen {
                    return Ok(false);
                }
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            other => Err(format!("unknown action {other}").into()),
        }
    }
}

// ─── Model 3: narrow `lock_cancel` (catches `poses_for_nobody`) ───────────────

#[derive(Serialize)]
struct LockCancelView {
    checked: Bool,
    posed_for_nobody: Bool,
}

struct LockCancelDriver {
    socket: WebSocket<TcpStream>,
    machine: Machine,
    _rex: RexServer,
    view: LockCancelView,
}

impl LockCancelDriver {
    fn new() -> Done<Self> {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock;
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        log.assign("s", assigned(Some(PROJECT)))?;
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))?;
        let hello = json!({"type": "hello", "features": ["adopt", "role_changes"], "adopted": []});
        socket.send(Message::text(hello.to_string()))?;
        let _ = fence_and_collect(&mut socket)?;
        let deadline = Instant::now() + LIMIT;
        while !machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| Ok(!e.log().session("s")?.closing()))?
        {
            if Instant::now() >= deadline {
                return Err("session stayed closing".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(Self {
            socket,
            machine,
            _rex: rex,
            view: LockCancelView {
                checked: false,
                posed_for_nobody: false,
            },
        })
    }

    fn step(&mut self, action: &str) -> Done<bool> {
        if action != "cancel_under_lock" || self.view.checked {
            return Ok(false);
        }
        let state_dir = self.machine.state();
        for _ in 0..15 {
            let (locked_tx, locked_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            thread::scope(|s| {
                let daemon = self.machine.daemon.as_ref().unwrap();
                let holder = s.spawn(move || {
                    let _ = daemon.with(|_engine| {
                        let _ = locked_tx.send(());
                        let _ = release_rx.recv_timeout(LIMIT);
                        Ok(())
                    });
                });
                locked_rx
                    .recv_timeout(LIMIT)
                    .expect("engine lock holder did not start");

                let stream = UnixStream::connect(ipc::socket(&state_dir)).unwrap();
                ipc::send(
                    &stream,
                    &Request::ChangeRole {
                        change: sample_change(),
                    },
                )
                .unwrap();
                thread::sleep(Duration::from_millis(25));
                stream.shutdown(Shutdown::Both).unwrap();
                drop(stream);
                thread::sleep(Duration::from_millis(15));

                let _ = release_tx.send(());
                holder.join().unwrap();
            });
            let leaked = fence_and_collect(&mut self.socket)?;
            if !leaked.is_empty() {
                self.view.posed_for_nobody = true;
                break;
            }
        }
        self.view.checked = true;
        Ok(true)
    }
}

// ─── Model 4: narrow `forgets` (catches `forgets_nothing`) ───────────────────

#[derive(Serialize)]
struct ForgetsView {
    done: Bool,
    heard: Heard,
    sent_after_end: Bool,
}

struct ForgetsDriver {
    socket: Option<WebSocket<TcpStream>>,
    machine: Machine,
    clock: WorkerClock,
    _rex: RexServer,
    view: ForgetsView,
}

impl ForgetsDriver {
    fn new() -> Done<Self> {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock.clone();
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        log.assign("s", assigned(Some(PROJECT)))?;
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))?;
        let hello = json!({"type": "hello", "features": ["adopt", "role_changes"], "adopted": []});
        socket.send(Message::text(hello.to_string()))?;
        let _ = fence_and_collect(&mut socket)?;
        let deadline = Instant::now() + LIMIT;
        while !machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| Ok(!e.log().session("s")?.closing()))?
        {
            if Instant::now() >= deadline {
                return Err("session stayed closing".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(Self {
            socket: Some(socket),
            machine,
            clock,
            _rex: rex,
            view: ForgetsView {
                done: false,
                heard: Heard::Nothing,
                sent_after_end: false,
            },
        })
    }

    fn step(&mut self, action: &str) -> Done<bool> {
        if action != "timeout_before_drain" || self.view.done {
            return Ok(false);
        }
        // Keep `talk()` inside `socket.hear()` by writing raw pre-encoded unmasked WebSocket
        // "pong" text frames in bulk so `socket.hear()` never hits `WouldBlock` and cannot drain
        // `engine.questions.posed` until the call has already timed out and ended.
        struct StopOnDrop(Arc<AtomicBool>);
        impl Drop for StopOnDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let mut socket = self.socket.take().ok_or("no socket")?;
        socket.get_ref().set_write_timeout(Some(LIMIT))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_guard = StopOnDrop(Arc::clone(&stop));
        let stop_bg = Arc::clone(&stop);
        let pumper = thread::spawn(move || -> WebSocket<TcpStream> {
            use std::io::Write;
            const FRAME: [u8; 6] = [0x81, 0x04, b'p', b'o', b'n', b'g'];
            let batch: Vec<u8> = FRAME
                .iter()
                .copied()
                .cycle()
                .take(FRAME.len() * 4096)
                .collect();
            while !stop_bg.load(Ordering::Relaxed) {
                if socket.get_mut().write_all(&batch).is_err() {
                    break;
                }
            }
            socket
        });
        // Give `talk()` time to enter `socket.hear()`.
        thread::sleep(Duration::from_millis(15));

        let call = ActiveCall::start(&ipc::socket(&self.machine.state()))?;
        // Give `serve()` time to pose the question and enter `wait_for`.
        thread::sleep(Duration::from_millis(35));
        self.clock.advance_ms(10_000);
        let resp = call.recv()?.ok_or("IPC closed on timeout")?;
        self.view.heard = classify_response(resp)?;

        // Call has ended. Now stop pumping so `talk()` exits `socket.hear()` and drains questions.
        drop(stop_guard);
        let mut socket = pumper.join().map_err(|_| "pumper")?;
        let leaked = fence_and_collect(&mut socket)?;
        self.view.sent_after_end = !leaked.is_empty();
        self.view.done = true;
        self.socket = Some(socket);
        Ok(true)
    }
}

// ─── Model 5: narrow `old_reply` (catches `reuses_request`) ──────────────────

#[derive(Serialize)]
struct OldReplyView {
    step: u8,
    second_heard: Heard,
}

struct OldReplyDriver {
    socket: WebSocket<TcpStream>,
    machine: Machine,
    clock: WorkerClock,
    _rex: RexServer,
    old_req: Option<String>,
    second: Option<ActiveCall>,
    view: OldReplyView,
}

impl OldReplyDriver {
    fn new() -> Done<Self> {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock.clone();
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        log.assign("s", assigned(Some(PROJECT)))?;
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))?;
        let hello = json!({"type": "hello", "features": ["adopt", "role_changes"], "adopted": []});
        socket.send(Message::text(hello.to_string()))?;
        let _ = fence_and_collect(&mut socket)?;
        let deadline = Instant::now() + LIMIT;
        while !machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| Ok(!e.log().session("s")?.closing()))?
        {
            if Instant::now() >= deadline {
                return Err("session stayed closing".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(Self {
            socket,
            machine,
            clock,
            _rex: rex,
            old_req: None,
            second: None,
            view: OldReplyView {
                step: 0,
                second_heard: Heard::Nothing,
            },
        })
    }

    fn step(&mut self, action: &str) -> Done<bool> {
        match (self.view.step, action) {
            (0, "first_times_out") => {
                let first = ActiveCall::start(&ipc::socket(&self.machine.state()))?;
                let wire = poll_role_change(&mut self.socket, LIMIT)?
                    .ok_or("first role_change did not arrive")?;
                self.old_req = wire["request"].as_str().map(str::to_owned);
                self.clock.advance_ms(10_000);
                let resp = first.recv()?.ok_or("IPC closed")?;
                if classify_response(resp)? != Heard::Unsure {
                    return Err("first call did not time out as Unsure".into());
                }
                self.view.step = 1;
                Ok(true)
            }
            (1, "second_hears_old_reply") => {
                let second = ActiveCall::start(&ipc::socket(&self.machine.state()))?;
                let _wire2 = poll_role_change(&mut self.socket, LIMIT)?
                    .ok_or("second role_change did not arrive")?;
                let old = self.old_req.take().ok_or("no old req")?;
                let stale =
                    json!({"type": "role_change_result", "request": old, "error": Value::Null});
                self.socket.send(Message::text(stale.to_string()))?;
                let _ = fence_and_collect(&mut self.socket)?;
                if let Some(Some(resp)) = second.try_recv(Duration::from_millis(120)) {
                    self.view.second_heard = classify_response(resp)?;
                } else {
                    // Still waiting as required; cancel cleanly.
                    let mut second = second;
                    second.cancel();
                }
                self.second = None;
                self.view.step = 2;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

// ─── Model 6: narrow `posed` (post-pose replies, missing error, disconnect, timeout) ───

#[derive(Serialize)]
struct PosedView {
    phase: Phase,
    heard: Heard,
}

struct PosedDriver {
    socket: Option<WebSocket<TcpStream>>,
    machine: Machine,
    clock: WorkerClock,
    _rex: RexServer,
    active: Option<ActiveCall>,
    req: Option<String>,
    view: PosedView,
}

impl PosedDriver {
    fn new() -> Done<Self> {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock.clone();
        let mut log = Log::open(machine.state().join("sessions"))?;
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)?;
        log.assign("s", assigned(Some(PROJECT)))?;
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state())?;
        machine.start();
        let mut socket = tungstenite::accept(machine.knock()).map_err(|e| e.to_string())?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))?;
        let hello = json!({"type": "hello", "features": ["adopt", "role_changes"], "adopted": []});
        socket.send(Message::text(hello.to_string()))?;
        let _ = fence_and_collect(&mut socket)?;
        let deadline = Instant::now() + LIMIT;
        while !machine
            .daemon
            .as_ref()
            .unwrap()
            .with(|e| Ok(!e.log().session("s")?.closing()))?
        {
            if Instant::now() >= deadline {
                return Err("session stayed closing".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        let call = ActiveCall::start(&ipc::socket(&machine.state()))?;
        let wire =
            poll_role_change(&mut socket, LIMIT)?.ok_or("posed call did not reach worker")?;
        let req = wire["request"].as_str().map(str::to_owned);
        Ok(Self {
            socket: Some(socket),
            machine,
            clock,
            _rex: rex,
            active: Some(call),
            req,
            view: PosedView {
                phase: Phase::Posed,
                heard: Heard::Nothing,
            },
        })
    }

    fn step(&mut self, action: &str) -> Done<bool> {
        if self.view.phase != Phase::Posed {
            return Ok(false);
        }
        match action {
            "reply_applied" => {
                let req = self.req.take().ok_or("no req")?;
                let socket = self.socket.as_mut().ok_or("no socket")?;
                let msg =
                    json!({"type": "role_change_result", "request": req, "error": Value::Null});
                socket.send(Message::text(msg.to_string()))?;
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            "reply_denied" => {
                let req = self.req.take().ok_or("no req")?;
                let socket = self.socket.as_mut().ok_or("no socket")?;
                let msg =
                    json!({"type": "role_change_result", "request": req, "error": "forbidden"});
                socket.send(Message::text(msg.to_string()))?;
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            "reply_missing_error" => {
                let req = self.req.take().ok_or("no req")?;
                let socket = self.socket.as_mut().ok_or("no socket")?;
                let msg = json!({"type": "role_change_result", "request": req});
                socket.send(Message::text(msg.to_string()))?;
                let call = self.active.take().ok_or("no call")?;
                let resp = match call.try_recv(Duration::from_millis(120)) {
                    Some(Some(resp)) => resp,
                    Some(None) => return Err("IPC closed".into()),
                    None => {
                        self.clock.advance_ms(10_000);
                        call.recv()?.ok_or("IPC closed after timeout")?
                    }
                };
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            "disconnect_while_posed" => {
                if let Some(mut socket) = self.socket.take() {
                    let _ = socket.close(None);
                    let _ = socket.get_ref().shutdown(Shutdown::Both);
                }
                self.machine
                    .until("offline", |s| !matches!(s, WorkerStatus::Connected { .. }));
                let call = self.active.as_ref().ok_or("no call")?;
                if let Some(resp) = call.try_recv(Duration::from_millis(300)) {
                    let resp = resp.ok_or("IPC closed on disconnect")?;
                    self.view.heard = classify_response(resp)?;
                    self.view.phase = Phase::Ended;
                    self.active = None;
                }
                Ok(true)
            }
            "timeout_while_posed" => {
                self.clock.advance_ms(10_000);
                let resp = self
                    .active
                    .take()
                    .ok_or("no call")?
                    .recv()?
                    .ok_or("IPC closed on timeout")?;
                self.view.heard = classify_response(resp)?;
                self.view.phase = Phase::Ended;
                Ok(true)
            }
            other => Err(format!("unknown action {other}").into()),
        }
    }
}

// ─── Main Spock drive loop ───────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Order {
    Reset {
        #[serde(default)]
        seed: u64,
    },
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

enum Mode {
    Call(Option<CallDriver>),
    Member(Option<CallDriver>),
    Posed(Option<PosedDriver>),
    TabWait(Option<TabWaitDriver>),
    LockCancel(Option<LockCancelDriver>),
    Forgets(Option<ForgetsDriver>),
    OldReply(Option<OldReplyDriver>),
}

fn main() -> Done<()> {
    let which = std::env::args().nth(1).unwrap_or_else(|| "call".into());
    let mut mode = match which.as_str() {
        "call" => Mode::Call(None),
        "member" => Mode::Member(None),
        "posed" => Mode::Posed(None),
        "tab_wait" => Mode::TabWait(None),
        "lock_cancel" => Mode::LockCancel(None),
        "forgets" => Mode::Forgets(None),
        "old_reply" => Mode::OldReply(None),
        other => return Err(format!("unknown mode {other}").into()),
    };

    for line in io::stdin().lock().lines() {
        let order: Order = serde_json::from_str(&line?)?;
        let (took, state) = match order {
            Order::Quit => break,
            Order::Reset { seed } => match &mut mode {
                Mode::Call(d) => {
                    *d = None;
                    let next = CallDriver::new(seed)?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::Member(d) => {
                    *d = None;
                    let next = CallDriver::new(0)?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::Posed(d) => {
                    *d = None;
                    let next = PosedDriver::new()?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::TabWait(d) => {
                    *d = None;
                    let next = TabWaitDriver::new()?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::LockCancel(d) => {
                    *d = None;
                    let next = LockCancelDriver::new()?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::Forgets(d) => {
                    *d = None;
                    let next = ForgetsDriver::new()?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
                Mode::OldReply(d) => {
                    *d = None;
                    let next = OldReplyDriver::new()?;
                    let view = serde_json::to_value(&next.view)?;
                    *d = Some(next);
                    (true, view)
                }
            },
            Order::Step { action, args } => {
                let name = action.rsplit("::").next().unwrap_or(&action);
                match &mut mode {
                    Mode::Call(d) | Mode::Member(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name, &args)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                    Mode::Posed(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                    Mode::TabWait(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                    Mode::LockCancel(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                    Mode::Forgets(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                    Mode::OldReply(d) => {
                        let d = d.as_mut().ok_or("not reset")?;
                        let took = d.step(name)?;
                        (took, serde_json::to_value(&d.view)?)
                    }
                }
            }
        };
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome": outcome, "state": state}));
    }
    Ok(())
}
