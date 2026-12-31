//! Only the external Rex server is a test double. Run the real Engine, Link,
//! event readers and control clients over a private Unix socket.
#![allow(dead_code)]
use crate::common::{Directory, mail};
use ono_harnesses::event::{BusyState, Delivery, DeliveryResult, Harness, HostReport};
use ono_rex::MuxDriver;
use onod::{
    decision::{Decisions, Restarts},
    delivery::Place,
    engine::{Action, Engine, Finished, HostCommand, Next, Settings, new_id},
    handoff::adapter::ProjectAdapters,
    log::Log,
    names::Names,
    worker::link::Approvals,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    net::Shutdown,
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{Message, handshake::server as ws};

const TABS: [&str; 5] = ["a", "b", "c", "d", "e"];
const TERMINAL: &str = "com.superlogical.terminal";
pub const INPUT: &str = "com.superlogical.terminal.input";
pub const FOCUS: &str = "session.focus_block";
pub const CLOSE: &str = "block.close";
const WAIT: Duration = Duration::from_secs(5);

pub enum Answer {
    Yes,
    Eof,
    Missing,
    Refuse,
    Exit,
}
struct Pause {
    method: &'static str,
    arrived: mpsc::Sender<Instant>,
    release: mpsc::Receiver<Answer>,
    pong: mpsc::Sender<()>,
}

pub struct Held {
    arrived: mpsc::Receiver<Instant>,
    release: mpsc::Sender<Answer>,
    pong: mpsc::Receiver<()>,
}
impl Held {
    pub fn arrived(&self) -> Instant {
        self.arrived.recv_timeout(WAIT).unwrap()
    }
    pub fn answer(&self, answer: Answer) {
        self.release.send(answer).unwrap();
    }
    // A pong after the delayed response proves the same socket is still in use.
    pub fn saved(self, since: Instant) -> bool {
        thread::sleep(Duration::from_secs(11).saturating_sub(since.elapsed()));
        self.answer(Answer::Yes);
        self.pong.recv_timeout(WAIT).is_ok()
    }
}

#[derive(Default)]
pub struct Seen {
    pub closes: Vec<usize>,
    pub pastes: Vec<String>,
    pub reject_next: bool,
    pub rejected: bool,
    stop: bool,
    pause: Option<Pause>,
}

fn serve(socket: UnixStream, index: usize, state: Arc<Mutex<Seen>>) {
    let header = "sec-websocket-protocol";
    let Ok(mut ws) = tungstenite::accept_hdr(socket, |req: &ws::Request, mut r: ws::Response| {
        r.headers_mut()
            .insert(header, req.headers()[header].clone());
        Ok(r)
    }) else {
        return;
    };
    let mut seq = 0;
    let mut missing = false;
    let mut probe: Option<mpsc::Sender<()>> = None;
    while let Ok(msg) = ws.read() {
        if let Message::Pong(_) = msg
            && let Some(done) = probe.take()
        {
            let _ = done.send(());
        }
        let Message::Text(text) = msg else { continue };
        let request: Value = serde_json::from_str(&text).unwrap();
        if request["type"] == "hello" {
            let welcome = json!({"type":"welcome","protocol":"rex.control.v1"});
            if ws.send(Message::text(welcome.to_string())).is_err() {
                return;
            }
            continue;
        }
        let method = request["method"].as_str().unwrap();
        let pause =
            {
                let mut seen = state.lock().unwrap();
                if method == CLOSE {
                    seen.closes.push(index);
                }
                if method == INPUT && request["payload"]["args"]["parts"][0]["paste"].is_string() {
                    seen.pastes
                        .push(request["payload"]["block_id"].as_str().unwrap().into());
                }
                if seen.pause.as_ref().is_some_and(|p| {
                    p.method == method && (method != "session.attach" || index == 0)
                }) {
                    seen.pause.take()
                } else {
                    None
                }
            };
        let mut answer = Answer::Yes;
        if let Some(pause) = pause {
            let _ = pause.arrived.send(Instant::now());
            let Ok(released) = pause.release.recv_timeout(Duration::from_secs(25)) else {
                return;
            };
            answer = released;
            if matches!(answer, Answer::Eof) {
                let _ = ws.get_ref().shutdown(Shutdown::Both);
                return;
            }
            if matches!(answer, Answer::Yes) {
                probe = Some(pause.pong);
            }
            if matches!(answer, Answer::Exit) {
                seq += 1;
                let exit = json!({"type":"event","seq":seq,"payload":{"type":"session_event","payload":{
                    "session_id":"session:s","event":{"type":"block_event","payload":{
                        "block_id":"block:a","creator_name":TERMINAL,"name":"child_exited","payload":{"exit_code":0}
                    }}
                }}});
                ws.send(Message::text(exit.to_string())).unwrap();
            }
        }
        let mut reply = json!({"type":"response","id":request["id"],"seq":seq});
        if matches!(answer, Answer::Missing | Answer::Refuse) {
            missing = matches!(answer, Answer::Missing);
            let code = if missing { "not_found" } else { "bad_request" };
            reply["error"] = json!({"code":code,"message":"close refused"});
        } else {
            reply["payload"] = match method {
                "server.status" => json!({"instance_id":"private"}),
                "session.attach_all" => {
                    json!({"sessions":[{"session_id":"session:s","label":"test"}]})
                }
                "session.attach" => json!({"view":{"session_id":"session:s","revision":1}}),
                "session.list_blocks" => {
                    let blocks: Vec<_> = TABS
                        .into_iter()
                        .filter(|t| !missing || *t != "a")
                        .map(|t| json!({"block_id":format!("block:{t}"),"creator_name":TERMINAL}))
                        .collect();
                    json!({"blocks":blocks})
                }
                "com.superlogical.terminal.process" => json!({"child":{"pid":std::process::id()}}),
                "com.superlogical.terminal.program_status" => {
                    json!({"records":[{"state":"idle","updated_at":"2026-12-27T00:00:00Z"}]})
                }
                "com.superlogical.terminal.format" => {
                    json!({"content":"\r\n› \x1b[2mAsk Codex to do anything\x1b[0m\r\n\x1b[2;3H"})
                }
                CLOSE | INPUT | FOCUS => json!({}),
                _ => panic!("unexpected Rex call {method}"),
            };
        }
        if ws.send(Message::text(reply.to_string())).is_err() {
            break;
        }
        if probe.is_some() && ws.send(Message::Ping(Default::default())).is_err() {
            break;
        }
    }
}

pub struct Peer {
    pub engine: Engine,
    pub seen: Arc<Mutex<Seen>>,
    listener: Option<JoinHandle<()>>,
    dir: Directory,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.seen.lock().unwrap().stop = true;
        let _ = UnixStream::connect(self.dir.0.join("rex"));
        self.listener.take().unwrap().join().unwrap();
    }
}

impl Peer {
    pub fn new() -> Self {
        let path = PathBuf::from("/tmp").join(format!("ono-{}", new_id().unwrap()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let dir = Directory(path);
        let socket = dir.0.join("rex");
        let server = UnixListener::bind(&socket).unwrap();
        fs::create_dir(dir.0.join("sessions")).unwrap();
        let mut log = Log::open(dir.0.join("sessions")).unwrap();
        for name in TABS {
            let place = Place {
                tab: format!("session:s/block:{name}"),
                cwd: dir.0.clone(),
                config_dir: None,
                resumed_from: None,
                by_hand: None,
                effort_only: false,
                report_tool: false,
            };
            log.place(name, Harness::Codex, "boot", place, Names::default(), None)
                .unwrap();
        }
        drop(log);
        let engine = Engine::open(Settings {
            state: dir.0.clone(),
            rex: socket,
            placeholder: vec!["onod".into()],
            reporter: None,
            approvals: Approvals::at(dir.0.join("approval.json"), u32::MAX),
            decisions: Decisions::at(dir.0.join("settle.json"), u32::MAX),
            restarts: Restarts::at(dir.0.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(dir.0.join("etc"), u32::MAX),
        })
        .unwrap();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let state = Arc::clone(&seen);
        let listener = thread::spawn(move || {
            let mut clients = vec![];
            for (index, socket) in server.incoming().enumerate() {
                let socket = socket.unwrap();
                let mut seen = state.lock().unwrap();
                if seen.stop {
                    break;
                }
                if std::mem::take(&mut seen.reject_next) {
                    seen.rejected = true;
                    continue;
                }
                let peer = Arc::clone(&state);
                clients.push((
                    socket.try_clone().unwrap(),
                    thread::spawn(move || serve(socket, index, peer)),
                ));
            }
            for (socket, client) in clients {
                let _ = socket.shutdown(Shutdown::Both);
                client.join().unwrap();
            }
        });
        let mut peer = Self {
            dir,
            engine,
            seen,
            listener: Some(listener),
        };
        peer.until(|e| {
            e.status().rex_error.is_none()
                && TABS
                    .iter()
                    .all(|id| e.log().session(id).unwrap().gate_open())
        });
        peer
    }
    pub fn until(&mut self, condition: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !condition(&self.engine) {
            assert!(Instant::now() < deadline, "{}", self.log());
            let (queue, wait) = self.engine.step().unwrap();
            if let Some(queue) = queue {
                queue.wait(wait.min(Duration::from_millis(10)));
            } else {
                thread::yield_now();
            }
        }
    }
    pub fn log(&self) -> String {
        fs::read_to_string(self.dir.0.join("onod.log")).unwrap()
    }
    pub fn hold(&self, method: &'static str) -> Held {
        let (tell, arrived) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (done, pong) = mpsc::channel();
        self.seen.lock().unwrap().pause = Some(Pause {
            method,
            arrived: tell,
            release: released,
            pong: done,
        });
        Held {
            arrived,
            release,
            pong,
        }
    }
    pub fn counts(&self) -> (usize, usize) {
        let seen = self.seen.lock().unwrap();
        (
            seen.closes.len(),
            seen.closes.iter().collect::<BTreeSet<_>>().len(),
        )
    }
    pub fn start(&mut self) -> (Held, JoinHandle<Finished>) {
        let held = self.hold(CLOSE);
        let Next::Rex(work) = self.engine.begin(&delete("delete")).unwrap() else {
            panic!("no close")
        };
        let work = thread::spawn(move || work.run());
        held.arrived();
        (held, work)
    }
    pub fn again(&mut self, request: &str) -> Option<HostReport> {
        match self.engine.begin(&delete(request)).unwrap() {
            Next::Rex(work) => self.engine.complete(work.run()).unwrap(),
            Next::Done(result) => Some(result),
            _ => panic!("previous command still in progress"),
        }
    }
    pub fn type_in(&mut self, session: &str) -> BusyState {
        let delivery = Delivery {
            session: session.into(),
            ..mail(session)
        };
        let result = self.engine.deliver(&delivery).unwrap();
        let DeliveryResult::Busy { state } = result else {
            panic!("{result:?}")
        };
        state
    }
    pub fn other_tab(&mut self) {
        let input = self.hold(INPUT);
        assert_eq!(self.type_in("b"), BusyState::Typing, "{}", self.log());
        input.arrived();
        input.answer(Answer::Yes);
        assert_eq!(self.seen.lock().unwrap().pastes, ["block:b"]);
    }
    pub fn focus(&self) -> std::io::Result<()> {
        let (driver, tab) = self.engine.focusing("b").unwrap();
        driver.focus(&tab)
    }
}
fn delete(request: &str) -> HostCommand {
    HostCommand {
        request: request.into(),
        session: "a".into(),
        action: Action::Delete { erase: false },
    }
}
