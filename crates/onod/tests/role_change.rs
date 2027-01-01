//! Protocol behavior tests for `Request::ChangeRole` (RFD 0018 §4, specs/role-change-protocol.spock).
mod common;
#[path = "common/machine.rs"]
mod machine;
#[path = "common/rex_server.rs"]
mod rex_server;

use common::Directory;
use machine::{LIMIT, Machine, TOKEN, short};
use ono_harnesses::{
    event::{Assignment, Harness, Role},
    report,
};
use onod::{
    daemon::WorkerClock,
    ipc::{self, Receiver, Request, Response, RoleChange, RoleTool},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    worker::{WorkerStatus, read_message},
};
use rex_server::RexServer;
use serde_json::{Value, json};
use std::{
    io,
    net::{Shutdown, TcpStream},
    os::unix::net::UnixStream,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Error, Message, WebSocket};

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

fn role_change() -> RoleChange {
    RoleChange {
        name: RoleTool::ProjectsRole,
        arguments: serde_json::Map::from_iter([
            ("projectId".into(), json!(PROJECT)),
            ("role".into(), json!("build")),
            ("session".into(), json!("mac:s")),
        ]),
    }
}

struct Rig {
    socket: WebSocket<TcpStream>,
    machine: Machine,
    clock: WorkerClock,
    _rex: RexServer,
}

struct CallGuard {
    stream: Option<UnixStream>,
    rx: mpsc::Receiver<Option<Response>>,
}

impl CallGuard {
    fn cancel(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn recv(&self) -> Option<Response> {
        self.rx.recv_timeout(LIMIT).expect("IPC response timed out")
    }

    fn try_recv(&self, wait: Duration) -> Result<Option<Response>, mpsc::RecvTimeoutError> {
        self.rx.recv_timeout(wait)
    }
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Rig {
    fn start(by_hand: bool, project: Option<&str>, features: Option<&[&str]>) -> Self {
        let clock = WorkerClock::paused();
        let mut machine = Machine::new(None);
        machine.worker_clock = clock.clone();
        let mut log = Log::open(machine.state().join("sessions")).unwrap();
        let mut place = rex_server::place(&machine.dir.0);
        if by_hand {
            place.by_hand = Some(parent());
        }
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)
            .unwrap();
        if !by_hand && let Some(project) = project {
            log.assign("s", assigned(Some(project))).unwrap();
        }
        drop(log);
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state()).unwrap();
        machine.start_with_reporter(Some(machine.dir.0.join("ono")));
        let mut socket = tungstenite::accept(machine.knock()).unwrap();
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(25)))
            .unwrap();
        if let Some(features) = features {
            let hello = json!({"type": "hello", "features": features, "adopted": []});
            socket.send(Message::text(hello.to_string())).unwrap();
        }
        if !by_hand {
            let deadline = Instant::now() + LIMIT;
            while !machine
                .daemon
                .as_ref()
                .unwrap()
                .with(|e| Ok(!e.log().session("s")?.closing()))
                .unwrap()
            {
                assert!(Instant::now() < deadline, "{}", machine.journal());
                thread::sleep(Duration::from_millis(5));
            }
        }
        machine.until("connection", |s| {
            matches!(s, WorkerStatus::Connected { .. })
        });
        Self {
            socket,
            machine,
            clock,
            _rex: rex,
        }
    }

    fn ask_role_change(&self) -> CallGuard {
        let stream = UnixStream::connect(ipc::socket(&self.machine.state())).unwrap();
        let reader = stream.try_clone().unwrap();
        reader.set_read_timeout(Some(LIMIT)).unwrap();
        ipc::send(
            &stream,
            &Request::ChangeRole {
                change: role_change(),
            },
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(Receiver::new(&reader).receive().ok().flatten());
        });
        CallGuard {
            stream: Some(stream),
            rx,
        }
    }

    fn next_role_change(&mut self, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            match read_message(|| self.socket.read()) {
                Ok(Message::Text(text)) => {
                    let wire: Value = serde_json::from_str(&text).unwrap();
                    if wire["type"] == "role_change" {
                        return Some(wire);
                    }
                }
                Ok(_) => {}
                Err(Error::Io(e))
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) => {}
                Err(_) => return None,
            }
        }
        None
    }
}

#[test]
fn by_hand_agent_waits_for_hello_before_reader_check() {
    let mut rig = Rig::start(true, None, None);
    let call = rig.ask_role_change();
    // Must still be waiting for hello, not immediately refused as NotAdopted.
    match call.try_recv(Duration::from_millis(200)) {
        Err(mpsc::RecvTimeoutError::Timeout) => {}
        Ok(reply) => panic!("refused before hello arrived: {reply:?}"),
        Err(e) => panic!("{e}"),
    }
    let hello = json!({
        "type": "hello",
        "features": ["adopt", "role_changes"],
        "adopted": [{"session": "s", "pending": false}],
    });
    rig.socket.send(Message::text(hello.to_string())).unwrap();
    let reply = call.recv().unwrap();
    match reply {
        Response::Error { message } => {
            assert!(
                message.contains("no project"),
                "expected NoProject after adoption in hello, got: {message}"
            );
        }
        other => panic!("expected NoProject error, got: {other:?}"),
    }
    assert_eq!(rig.next_role_change(Duration::from_millis(100)), None);

    // Once assigned to a project, a subsequent call succeeds.
    let assign = json!({
        "type": "assign",
        "session": "s",
        "assignment": {
            "role": "worker",
            "projectId": PROJECT,
            "projectName": null,
            "instructions": "",
            "revision": 1,
        }
    });
    rig.socket.send(Message::text(assign.to_string())).unwrap();
    let deadline = Instant::now() + LIMIT;
    while rig
        .machine
        .daemon
        .as_ref()
        .unwrap()
        .with(|e| {
            Ok(e.log()
                .session("s")?
                .assignment()
                .and_then(|a| a.project_id.as_deref())
                != Some(PROJECT))
        })
        .unwrap()
    {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }

    let call = rig.ask_role_change();
    let wire = rig
        .next_role_change(LIMIT)
        .expect("expected role_change after assign");
    let reply = json!({
        "type": "role_change_result",
        "request": wire["request"],
        "error": null,
    });
    rig.socket.send(Message::text(reply.to_string())).unwrap();
    assert!(matches!(call.recv(), Some(Response::Done)));
}

#[test]
fn cancelled_client_after_hello_is_never_posed_under_engine_lock() {
    let mut rig = Rig::start(false, Some(PROJECT), Some(&["adopt", "role_changes"]));
    let state_dir = rig.machine.state();
    // Hold the engine lock while the client sends ChangeRole and then cancels.
    // Repeat a few times so a buggy pose-then-forget race is caught reliably.
    for attempt in 0..15 {
        let (locked_tx, locked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        thread::scope(|s| {
            let daemon = rig.machine.daemon.as_ref().unwrap();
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
                    change: role_change(),
                },
            )
            .unwrap();
            // Give serve() time to accept, read the request, and block waiting for the engine lock.
            thread::sleep(Duration::from_millis(25));
            stream.shutdown(Shutdown::Both).unwrap();
            drop(stream);
            // Give the kernel/socket close a moment to register before releasing the engine lock.
            thread::sleep(Duration::from_millis(15));

            let _ = release_tx.send(());
            holder.join().unwrap();
        });
        let answer = rig.next_role_change(Duration::from_millis(30));
        assert_eq!(
            answer, None,
            "cancelled client must never be posed to worker (attempt {attempt})"
        );
    }
}

#[test]
fn shared_ten_second_budget_covers_hello_wait_and_worker_reply() {
    // Part A: 10s shared across hello wait (1.5s) and worker reply (8.5s remaining).
    let mut rig = Rig::start(false, Some(PROJECT), None);
    let call = rig.ask_role_change();
    thread::sleep(Duration::from_millis(100));
    rig.clock.advance_ms(1_500);
    let hello = json!({
        "type": "hello",
        "features": ["adopt", "role_changes"],
        "adopted": [],
    });
    rig.socket.send(Message::text(hello.to_string())).unwrap();
    let _wire = rig
        .next_role_change(LIMIT)
        .expect("expected role_change after hello");
    // 1.5s + 8.4s = 9.9s: still within the shared 10s budget.
    rig.clock.advance_ms(8_400);
    match call.try_recv(Duration::from_millis(250)) {
        Err(mpsc::RecvTimeoutError::Timeout) => {}
        Ok(reply) => panic!("timed out too early at 9.9s: {reply:?}"),
        Err(e) => panic!("{e}"),
    }
    // +0.1s = 10.0s: shared budget exhausted -> ROLE_UNCERTAIN.
    rig.clock.advance_ms(100);
    match call.recv().unwrap() {
        Response::Error { message } => assert_eq!(message, ipc::ROLE_UNCERTAIN),
        other => panic!("expected ROLE_UNCERTAIN at 10.0s, got: {other:?}"),
    }

    // Part B: 2s silent worker becomes Mute (by-hand stranger -> NotAdopted, not timeout).
    let rig = Rig::start(true, None, None);
    let call = rig.ask_role_change();
    thread::sleep(Duration::from_millis(100));
    rig.clock.advance_ms(2_000);
    match call.recv().unwrap() {
        Response::Error { message } => {
            assert!(
                message.contains("nobody has adopted"),
                "expected NotAdopted after 2s silent worker, got: {message}"
            );
        }
        other => panic!("expected NotAdopted error, got: {other:?}"),
    }
}

#[test]
fn role_change_requires_neither_inbox_nor_records_nor_handoff_store() {
    // Only role_changes in hello (no inbox, no records, no adopt) and no handoff store configured.
    let mut rig = Rig::start(false, Some(PROJECT), Some(&["role_changes"]));
    let call = rig.ask_role_change();
    let wire = rig
        .next_role_change(LIMIT)
        .expect("role_change should work without inbox/records/store");
    let reply = json!({
        "type": "role_change_result",
        "request": wire["request"],
        "error": null,
    });
    rig.socket.send(Message::text(reply.to_string())).unwrap();
    assert!(matches!(call.recv(), Some(Response::Done)));

    // Converse: inbox + records without role_changes is refused as too old.
    let mut rig = Rig::start(false, Some(PROJECT), Some(&["adopt", "inbox", "records"]));
    let call = rig.ask_role_change();
    match call.recv().unwrap() {
        Response::Error { message } => {
            assert!(
                message.contains("too old for role changes"),
                "unexpected error: {message}"
            );
        }
        other => panic!("expected too old error, got: {other:?}"),
    }
    assert_eq!(rig.next_role_change(Duration::from_millis(100)), None);
}

#[test]
fn missing_error_field_is_rejected_and_times_out_as_uncertain() {
    let mut rig = Rig::start(false, Some(PROJECT), Some(&["adopt", "role_changes"]));
    let call = rig.ask_role_change();
    let wire = rig.next_role_change(LIMIT).expect("expected role_change");
    // Missing `error` field must not parse as success or refusal.
    let malformed = json!({
        "type": "role_change_result",
        "request": wire["request"],
    });
    rig.socket
        .send(Message::text(malformed.to_string()))
        .unwrap();
    match call.try_recv(Duration::from_millis(250)) {
        Err(mpsc::RecvTimeoutError::Timeout) => {}
        Ok(reply) => panic!("malformed reply without error field answered call: {reply:?}"),
        Err(e) => panic!("{e}"),
    }
    rig.clock.advance_ms(10_000);
    match call.recv().unwrap() {
        Response::Error { message } => assert_eq!(message, ipc::ROLE_UNCERTAIN),
        other => panic!("expected ROLE_UNCERTAIN, got: {other:?}"),
    }
    assert!(
        rig.machine
            .journal()
            .contains("cannot read a message of the worker"),
        "{}",
        rig.machine.journal()
    );
}

#[test]
fn codex_launch_includes_ono_handoff_without_report_tool() {
    let dir = Directory::create();
    let ono = dir.0.join("ono");
    assert!(matches!(
        report::is_ready(Harness::Codex, &dir.0, &ono),
        Err(report::Lacks::NotForThisHarness)
    ));
    let mut machine = Machine::new(None);
    machine.start_with_reporter(Some(ono.clone()));
    let open = ipc::OpenTab {
        harness: Harness::Codex,
        cwd: dir.0.clone(),
        config_dir: dir.0.clone(),
        placement: ipc::Placement::Group("cloud".into()),
        prompt: None,
        model: None,
        effort: None,
        resumed_from: None,
        label: None,
        role: Some(Role::Worker),
        program: None,
        env: Default::default(),
    };
    let (launch, has_report_tool) = machine
        .daemon
        .as_ref()
        .unwrap()
        .with(|e| e.opening_launch("codex-tab", &open))
        .unwrap()
        .unwrap();
    assert!(!has_report_tool);
    let args: Vec<_> = launch.args.iter().map(|a| a.to_string_lossy()).collect();
    assert!(args.iter().any(|a| a == "--no-daemon"), "{args:?}");
    assert!(
        args.iter().any(|a| {
            a.contains("mcp_servers.ono_handoff=")
                && a.contains("ONO_SOCKET")
                && a.contains("handoff")
                && a.contains(ono.to_str().unwrap())
        }),
        "{args:?}"
    );
    assert!(
        !args.iter().any(|a| a.contains("mcp_servers.ono_report")),
        "{args:?}"
    );
}

#[test]
fn pending_adoption_and_older_worker_and_cancel_during_hello_wait() {
    // 1. Pending adoption in hello stays NotAdopted until `agents_adopt` + `assign`.
    let mut rig = Rig::start(true, None, None);
    let hello = json!({
        "type": "hello",
        "features": ["adopt", "role_changes"],
        "adopted": [{"session": "s", "pending": true}],
    });
    rig.socket.send(Message::text(hello.to_string())).unwrap();
    let call = rig.ask_role_change();
    match call.recv().unwrap() {
        Response::Error { message } => assert!(message.contains("nobody has adopted"), "{message}"),
        other => panic!("expected NotAdopted for pending adoption, got: {other:?}"),
    }

    // 2. A worker that speaks something other than hello counts as Older immediately (no 2s wait).
    let mut rig = Rig::start(true, None, None);
    let call = rig.ask_role_change();
    thread::sleep(Duration::from_millis(50));
    rig.socket.send(Message::text("pong")).unwrap();
    match call.recv().unwrap() {
        Response::Error { message } => assert!(message.contains("nobody has adopted"), "{message}"),
        other => panic!("expected NotAdopted after non-hello message, got: {other:?}"),
    }

    // 3. A client that cancels during hello wait is never posed even when hello arrives later.
    let mut rig = Rig::start(false, Some(PROJECT), None);
    let mut call = rig.ask_role_change();
    thread::sleep(Duration::from_millis(100));
    call.cancel();
    thread::sleep(Duration::from_millis(150));
    let hello = json!({
        "type": "hello",
        "features": ["adopt", "role_changes"],
        "adopted": [],
    });
    rig.socket.send(Message::text(hello.to_string())).unwrap();
    let _ = call.recv();
    assert_eq!(
        rig.next_role_change(Duration::from_millis(200)),
        None,
        "client cancelled during hello wait must never be posed"
    );
}
