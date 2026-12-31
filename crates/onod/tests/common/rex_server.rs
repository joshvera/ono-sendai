//! A Rex server with one tab, whose agent says what a test makes it say. The test decides
//! when a question about that is answered. Everything else in it is real: onod connects over
//! a socket, follows the events and finds the tab's process.
#![allow(dead_code)]
use crate::common::Directory;
use serde_json::{Value, json};
use std::{
    io,
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::Duration,
};
use tungstenite::{Message, WebSocket, handshake::server as ws};

const TERMINAL: &str = "com.superlogical.terminal";
pub const TAB: &str = "session:s/block:s";
/// How soon a connection notices an event.
const LOOK: Duration = Duration::from_millis(5);
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    No,
    Next,
    Held,
}

struct State {
    root: u32,
    record: Value,
    events: Vec<Value>,
    hold: Hold,
    stops: bool,
    open: Vec<UnixStream>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}
impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

pub struct RexServer {
    shared: Arc<Shared>,
    pub socket: PathBuf,
    listener: Option<JoinHandle<()>>,
    // Last: without its socket the listener could not be told to stop.
    _dir: Directory,
}

fn record(state: &str, seq: usize) -> Value {
    let at = format!("2026-12-27T00:{:02}:{:02}Z", seq / 60, seq % 60);
    json!({"state": state, "updated_at": at})
}

impl RexServer {
    /// In a directory of its own, with a short path. `root` is the tab's process.
    pub fn start(dir: Directory, root: u32) -> Self {
        let socket = dir.0.join("rex");
        let server = UnixListener::bind(&socket).unwrap();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                root,
                record: record("idle", 0),
                events: vec![],
                hold: Hold::No,
                stops: false,
                open: vec![],
            }),
            changed: Condvar::new(),
        });
        let own = Arc::clone(&shared);
        let listener = thread::spawn(move || {
            let mut clients = vec![];
            for stream in server.incoming() {
                let stream = stream.unwrap();
                let mut state = own.state();
                if state.stops {
                    break;
                }
                state.open.push(stream.try_clone().unwrap());
                let own = Arc::clone(&own);
                // It ends with its connection.
                clients.push(thread::spawn(move || drop(serve(stream, &own))));
            }
            drop(server);
            for client in clients {
                client.join().unwrap();
            }
        });
        Self {
            shared,
            socket,
            listener: Some(listener),
            _dir: dir,
        }
    }

    pub fn says(&self, state: &str) {
        let mut own = self.shared.state();
        let record = record(state, own.events.len() + 1);
        own.record = record.clone();
        own.events.push(json!({"type":"session_event","payload":{
            "session_id":"session:s","event":{"type":"block_event","payload":{
                "block_id":"block:s","creator_name":TERMINAL,"name":"program_status_changed",
                "payload":{"record":record}
            }}
        }}));
    }

    /// Keeps back the next answer about what the agent does.
    pub fn hold(&self) {
        self.shared.state().hold = Hold::Next;
    }
    /// False if nobody asks.
    pub fn until_asked(&self) -> bool {
        let is_not = |state: &mut State| state.hold != Hold::Held;
        let state = self.shared.state();
        let waited = self.shared.changed.wait_timeout_while(state, LIMIT, is_not);
        !waited.unwrap().1.timed_out()
    }
    pub fn go_on(&self) {
        self.shared.state().hold = Hold::No;
        self.shared.changed.notify_all();
    }

    pub fn stop(&mut self) {
        let Some(listener) = self.listener.take() else {
            return;
        };
        let mut state = self.shared.state();
        (state.stops, state.hold) = (true, Hold::No);
        for stream in state.open.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
        drop(state);
        self.shared.changed.notify_all();
        let _ = UnixStream::connect(&self.socket);
        listener.join().unwrap();
        std::fs::remove_file(&self.socket).unwrap();
    }
}
impl Drop for RexServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(stream: UnixStream, shared: &Shared) -> tungstenite::Result<()> {
    let header = "sec-websocket-protocol";
    #[allow(clippy::result_large_err)]
    let greet = |asked: &ws::Request, mut answer: ws::Response| {
        let protocol = asked.headers()[header].clone();
        answer.headers_mut().insert(header, protocol);
        Ok(answer)
    };
    let Ok(mut socket) = tungstenite::accept_hdr(stream, greet) else {
        return Ok(());
    };
    socket.get_ref().set_read_timeout(Some(LOOK))?;
    let mut is_greeted = false;
    // Each connection has numbers of its own, from 1.
    let before = shared.state().events.len();
    let mut told = 0;
    loop {
        let text = match socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {
                if is_greeted {
                    tell(&mut socket, shared, before, &mut told)?;
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        let asked: Value = serde_json::from_str(&text).unwrap();
        if asked["type"] == "hello" {
            let welcome = json!({"type":"welcome","protocol":"rex.control.v1"});
            socket.send(Message::text(welcome.to_string()))?;
            is_greeted = true;
            continue;
        }
        let method = asked["method"].as_str().unwrap();
        let answer = answer(shared, method);
        // An answer includes every event that came before it.
        tell(&mut socket, shared, before, &mut told)?;
        let answer = json!({"type":"response","id":asked["id"],"seq":told,"payload":answer});
        socket.send(Message::text(answer.to_string()))?;
    }
}

fn tell(
    socket: &mut WebSocket<UnixStream>,
    shared: &Shared,
    before: usize,
    told: &mut usize,
) -> tungstenite::Result<()> {
    let new: Vec<_> = shared.state().events[before + *told..].to_vec();
    for event in new {
        *told += 1;
        let event = json!({"type":"event","seq":*told,"payload":event});
        socket.send(Message::text(event.to_string()))?;
    }
    Ok(())
}

fn answer(shared: &Shared, method: &str) -> Value {
    let mut state = shared.state();
    match method {
        "server.status" => json!({"instance_id":"private"}),
        "session.attach_all" => json!({"sessions":[{"session_id":"session:s","label":"test"}]}),
        "session.attach" => json!({"view":{"session_id":"session:s","revision":1}}),
        "session.list_blocks" => {
            json!({"blocks":[{"block_id":"block:s","creator_name":TERMINAL}]})
        }
        "com.superlogical.terminal.process" => json!({"child":{"pid":state.root}}),
        "com.superlogical.terminal.program_status" => {
            if state.hold == Hold::Next {
                state.hold = Hold::Held;
                shared.changed.notify_all();
                let is_held = |state: &mut State| state.hold == Hold::Held;
                let waited = shared.changed.wait_timeout_while(state, LIMIT, is_held);
                state = waited.unwrap().0;
            }
            json!({"records":[state.record]})
        }
        "com.superlogical.terminal.format" => json!({"content":""}),
        other => panic!("unexpected Rex call {other}"),
    }
}

/// What onod's log says of the tab.
pub fn place(cwd: &Path) -> onod::delivery::Place {
    onod::delivery::Place {
        tab: TAB.into(),
        cwd: cwd.to_owned(),
        config_dir: None,
        resumed_from: None,
        by_hand: None,
        effort_only: false,
        report_tool: false,
    }
}
