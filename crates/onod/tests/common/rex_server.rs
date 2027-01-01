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

/// What it does when it is told to close the tab.
#[derive(Clone, Copy, PartialEq)]
pub enum OnClose {
    Closes,
    ClosesSilently,
    Refuses,
    /// The tab has just left, and nobody knows where to.
    LosesIt,
    /// The connection ends, and the tab stays.
    SaysNothing,
}

struct State {
    root: u32,
    record: Value,
    has_tab: bool,
    is_mute: bool,
    screen: String,
    on_close: OnClose,
    closes: usize,
    events: Vec<Value>,
    hold: Hold,
    hold_process: bool,
    stops: bool,
    open: Vec<UnixStream>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}
impl State {
    /// An event of the tab's session.
    fn tell(&mut self, name: &str, mut payload: Value) {
        payload["block_id"] = json!("block:s");
        payload["creator_name"] = json!(TERMINAL);
        self.events.push(json!({"type":"session_event","payload":{
            "session_id":"session:s","event":{"type":name,"payload":payload}
        }}));
    }
    fn lose_the_tab(&mut self) {
        self.has_tab = false;
        self.tell("block_closed", json!({}));
    }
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

fn record(state: &str, seq: usize, root: u32) -> Value {
    let at = format!("2026-12-27T00:{:02}:{:02}Z", seq / 60, seq % 60);
    json!({"state": state, "updated_at": at, "owner": {"pid": root}})
}

impl RexServer {
    /// In a directory of its own, with a short path. `root` is the tab's process.
    pub fn start(dir: Directory, root: u32) -> Self {
        let socket = dir.0.join("rex");
        let server = UnixListener::bind(&socket).unwrap();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                root,
                record: record("idle", 0, root),
                has_tab: true,
                is_mute: false,
                screen: String::new(),
                on_close: OnClose::Closes,
                closes: 0,
                events: vec![],
                hold: Hold::No,
                hold_process: false,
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
        self.says_of_claude(state, "");
    }
    /// With the words that Claude Code has beside its state.
    pub fn says_of_claude(&self, state: &str, msg: &str) {
        let mut own = self.shared.state();
        let mut record = record(state, own.events.len() + 1, own.root);
        if !msg.is_empty() {
            record["effective_app"] = json!("claude-code");
            record["msg"] = json!(msg);
        }
        own.record = record.clone();
        let payload = json!({"name":"program_status_changed","payload":{"record":record}});
        own.tell("block_event", payload);
    }

    /// What is on the tab's screen from now on.
    pub fn shows(&self, screen: String) {
        self.shared.state().screen = screen;
    }
    /// Whether it refuses to say what the agent does.
    pub fn is_mute(&self, is_mute: bool) {
        self.shared.state().is_mute = is_mute;
    }
    pub fn on_close(&self, what: OnClose) {
        self.shared.state().on_close = what;
    }
    /// How often it was told to close the tab.
    pub fn closes(&self) -> usize {
        self.shared.state().closes
    }
    pub fn tab_leaves(&self) {
        self.shared.state().lose_the_tab();
    }
    pub fn tab_returns(&self) {
        let mut own = self.shared.state();
        own.has_tab = true;
        own.tell("block_created", json!({}));
    }
    /// It says so of a tab that it has let go of, too.
    pub fn program_ends(&self) {
        let payload = json!({"name":"child_exited","payload":{"exit_code":0,"error":null}});
        self.shared.state().tell("block_event", payload);
    }
    /// Ends every connection. The next one is served.
    pub fn cut(&self) {
        for stream in self.shared.state().open.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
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

    /// Holds `com.superlogical.terminal.process` replies so `onod` sees the tab as closing->open
    /// without its root process yet (`lacks_root() == true`, `may_know_soon() == true`).
    pub fn hold_process(&self) {
        self.shared.state().hold_process = true;
    }
    pub fn go_on_process(&self) {
        self.shared.state().hold_process = false;
        self.shared.changed.notify_all();
    }

    pub fn stop(&mut self) {
        let Some(listener) = self.listener.take() else {
            return;
        };
        let mut state = self.shared.state();
        (state.stops, state.hold, state.hold_process) = (true, Hold::No, false);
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
        let answer = match answer {
            Answer::Is(answer) => {
                json!({"type":"response","id":asked["id"],"seq":told,"payload":answer})
            }
            Answer::Error(code) => json!({"type":"response","id":asked["id"],"seq":told,
                "payload":null,"error":{"code":code,"message":"no"}}),
            // Its other handle, in `open`, would keep it.
            Answer::None => return Ok(socket.get_ref().shutdown(Shutdown::Both)?),
        };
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

enum Answer {
    Is(Value),
    Error(&'static str),
    /// The connection ends instead.
    None,
}

fn answer(shared: &Shared, method: &str) -> Answer {
    let mut state = shared.state();
    Answer::Is(match method {
        "server.status" => json!({"instance_id":"private"}),
        "session.attach_all" => json!({"sessions":[{"session_id":"session:s","label":"test"}]}),
        "session.attach" => json!({"view":{"session_id":"session:s","revision":1}}),
        "session.list_blocks" if !state.has_tab => json!({"blocks":[]}),
        "session.list_blocks" => {
            json!({"blocks":[{"block_id":"block:s","creator_name":TERMINAL}]})
        }
        "block.close" => {
            state.closes += 1;
            match state.on_close {
                _ if !state.has_tab => return Answer::Error("not_found"),
                OnClose::Closes => state.lose_the_tab(),
                OnClose::ClosesSilently => {
                    state.lose_the_tab();
                    return Answer::None;
                }
                OnClose::Refuses => return Answer::Error("internal"),
                OnClose::LosesIt => {
                    state.lose_the_tab();
                    return Answer::Error("not_found");
                }
                OnClose::SaysNothing => return Answer::None,
            }
            json!({})
        }
        "com.superlogical.terminal.program_status" if state.is_mute => {
            return Answer::Error("internal");
        }
        "com.superlogical.terminal.process" => {
            if state.hold_process {
                let waited = shared
                    .changed
                    .wait_timeout_while(state, LIMIT, |s| s.hold_process);
                state = waited.unwrap().0;
            }
            json!({"child":{"pid":state.root}})
        }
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
        "com.superlogical.terminal.format" => json!({"content":state.screen}),
        other => panic!("unexpected Rex call {other}"),
    })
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
