//! For specs/settle.spock: the real onod and the real "ono settle", without Rex, sudo or /etc.
//! drive/settle.mjs starts it, and has the worker and the wire between the two.
//!
//! "settle daemon" runs onod and does what it reads, a line each. "settle ono" is one "ono settle".
//! An administrator is played: whoever answers PASSWORD with "yes" on stdin. The command then runs as this
//! user, who owns the directory that stands for /etc/ono-sendai.
//!
//! Each call, of one "ono settle" or of one agent, has a listener of its own. So what onod says of a request is
//! known to be about that call, and about the connection to the worker that was there when the request came.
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
#[path = "../src/settle/prompt.rs"]
mod prompt;

use config::State;
use ono_harnesses::event::Settle;
use onod::{
    daemon::{
        Daemon, WorkerClock,
        looks::{Desk, Look},
    },
    decision::{Decisions, Restarts},
    engine::Settings,
    handoff::adapter::ProjectAdapters,
    ipc,
    worker::link::{Approval, Approvals, HostName, Link, Token, WorkerUrl},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, DirBuilder, Permissions},
    io::{self, BufRead, Write},
    net::{Shutdown, TcpListener, TcpStream},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Error, Message,
    handshake::server::{ErrorResponse, Request, Response},
    http::StatusCode,
};

pub type Outcome = Result<ExitCode, String>;

/// For the tests in those files, as in `main.rs`.
#[cfg(test)]
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
type Failure = Box<dyn std::error::Error>;

const TOKEN: &str = "token-of-the-drive-0123456789-0123456789";
/// How long onod may take to notice what has happened to its connection.
const NOTICES: Duration = Duration::from_secs(10);

fn main() -> Result<ExitCode, Failure> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["daemon"] => daemon(),
        ["ono", state, file, sudo, session, flag, ref rest @ ..] => {
            let machine = Played {
                file: file.into(),
                asks: sudo == "asks",
            };
            let action = prompt::ACTIONS
                .into_iter()
                .find(|action| prompt::flag(*action) == flag)
                .ok_or("no such answer")?;
            let no_sudo = rest == ["--no-sudo"];
            let state = State(state.into());
            let outcome = prompt::settle(&machine, &state, session, action, None, no_sudo);
            Ok(outcome.unwrap_or_else(|error| {
                eprintln!("{error}");
                ExitCode::FAILURE
            }))
        }
        _ => Err("usage: settle daemon".into()),
    }
}

struct Played {
    file: PathBuf,
    asks: bool,
}
impl prompt::Machine for Played {
    fn decision_file(&self) -> PathBuf {
        self.file.clone()
    }
    fn asks_for_a_password(&self) -> Result<bool, String> {
        Ok(self.asks)
    }
    fn as_administrator(&self, command: &[String]) -> Result<(), String> {
        eprintln!("PASSWORD");
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        let [program, args @ ..] = command else {
            return Err("no command".into());
        };
        let runs = || Command::new(program).args(args).status();
        if answer.trim() == "yes" && runs().map_err(|e| e.to_string())?.success() {
            return Ok(());
        }
        Err("no administrator approved it, so nothing was changed".into())
    }
}

// ─── onod ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Order {
    /// A new onod with files of its own.
    Reset,
    /// The next connection of onod goes through.
    Accept,
    Connected,
    /// The last millisecond for the worker's hello. If it is `held`, onod cannot look again before `Release`.
    Late {
        #[serde(default)]
        held: bool,
    },
    Release,
    Break,
    /// Listens for one more call.
    Call {
        call: u32,
    },
    /// Whoever made that call is gone.
    Retire {
        call: u32,
    },
    /// The worker's hello.
    Greet {
        text: String,
    },
    /// Anything else from the worker.
    Tell {
        text: String,
    },
    /// Asks for "drained", once all that onod had to send by now has been said here.
    Drain {
        mark: u32,
    },
    /// What an agent can send to onod's socket.
    Ask {
        call: u32,
        settle: Settle,
        /// Nobody hears what onod says to it.
        #[serde(default)]
        is_lost: bool,
    },
}

fn say(line: &Value) {
    // A drive that has failed no longer reads.
    let _ = writeln!(io::stdout(), "{line}");
}

fn daemon() -> Result<ExitCode, Failure> {
    let mut rig = None;
    let mut runs = 0;
    let mut lines = io::stdin().lock().lines();
    while let Some(line) = lines.next() {
        let order = serde_json::from_str(&line?)?;
        if matches!(order, Order::Reset) {
            // The old one ends first.
            drop(rig.take());
            runs += 1;
            rig = Some(Rig::start(runs)?);
            continue;
        }
        let rig = rig.as_mut().ok_or("there is no onod")?;
        match order {
            Order::Reset => {}
            Order::Accept => rig.gate.open(),
            Order::Connected => {
                // The server can finish the handshake before onod has begun
                // waiting for hello. Only then can the drive advance its clock.
                rig.notices(is_connected)?;
                // Leave one millisecond for a request waiting on the greeting.
                rig.daemon.with(|_| {
                    rig.clock.advance_ms(1_999);
                    Ok(())
                })?;
                say(&json!({"run": runs, "type": "ready"}));
            }
            // With the engine's lock held. Those who wait are woken after it, and look again.
            Order::Late { held } => {
                let next = rig.daemon.with(|_| {
                    rig.clock.advance_ms(1);
                    say(&json!({"run": runs, "type": "ticked"}));
                    Ok(if held { lines.next() } else { None })
                })?;
                if let Some(line) = next
                    && !matches!(serde_json::from_str(&line?)?, Order::Release)
                {
                    return Err("onod is held, so it can only be released".into());
                }
            }
            Order::Release => return Err("nothing is held".into()),
            Order::Break => {
                rig.gate.break_off();
                rig.notices(|daemon| Ok(!is_connected(daemon)?))?;
                say(&json!({"run": runs, "type": "disconnected"}));
            }
            Order::Call { call } => rig.listen(call)?,
            Order::Retire { call } => drop(rig.calls.remove(&call)),
            Order::Greet { text } => {
                rig.gate.tell(text);
                rig.notices(Daemon::is_greeted)?;
                say(&json!({"run": runs, "type": "greeted"}));
            }
            Order::Tell { text } => rig.gate.tell(text),
            Order::Drain { mark } => rig.gate.orders(ToOnod::Drain { mark }),
            Order::Ask {
                call,
                settle,
                is_lost,
            } => rig.ask(call, settle, is_lost)?,
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn is_connected(daemon: &Daemon) -> io::Result<bool> {
    daemon.with(|engine| {
        let worker = engine.status().worker;
        Ok(matches!(
            worker,
            onod::worker::WorkerStatus::Connected { .. }
        ))
    })
}

struct Rig {
    // First, so that onod ends before its files do.
    daemon: Daemon,
    clock: WorkerClock,
    gate: Arc<Gate>,
    calls: BTreeMap<u32, Call>,
    directory: Directory,
}

/// Where one call arrives, with each of its connections.
struct Call {
    socket: PathBuf,
    is_over: Arc<AtomicBool>,
}
impl Drop for Call {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for connections.
        let _ = UnixStream::connect(&self.socket);
    }
}

/// A socket's path must be short, so not in the usual temporary directory.
struct Directory(PathBuf);
impl Directory {
    fn create() -> io::Result<Self> {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let id = std::process::id();
        let path = format!("/tmp/ono-settle-{id}-{}", now.as_nanos());
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path.into()))
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Rig {
    fn start(run: u32) -> Result<Self, Failure> {
        let directory = Directory::create()?;
        let root = &directory.0;
        let state = root.join("state");
        let etc = root.join("etc");
        fs::create_dir(&state)?;
        fs::create_dir(&etc)?;
        fs::set_permissions(&etc, Permissions::from_mode(0o755))?;
        let owner = fs::metadata(&etc)?.uid();

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let link = Link {
            worker: WorkerUrl::try_from(format!("http://127.0.0.1:{port}"))?,
            host: HostName::try_from("mac".to_owned())?,
            token: Token::try_from(TOKEN.to_owned())?,
        };
        let approval = etc.join("link.json");
        fs::write(&approval, serde_json::to_vec(&Approval::from(&link))?)?;
        fs::set_permissions(&approval, Permissions::from_mode(0o644))?;
        link.save(&state)?;

        let gate = Arc::new(Gate {
            run,
            line: Mutex::default(),
            changed: Condvar::new(),
        });
        thread::spawn({
            let gate = Arc::clone(&gate);
            move || {
                for stream in listener.incoming().flatten() {
                    let gate = Arc::clone(&gate);
                    thread::spawn(move || gate.serve(stream));
                }
            }
        });
        let file = etc.join("settle.json");
        let clock = WorkerClock::paused();
        // Start away from zero so an absolute deadline fails.
        clock.advance_ms(10_000);
        let daemon = Daemon::start_with_clock(
            Settings {
                state: state.clone(),
                rex: root.join("no-rex.sock"),
                placeholder: vec!["unused".into()],
                reporter: None,
                approvals: Approvals::at(approval, owner),
                decisions: Decisions::at(file.clone(), owner),
                restarts: Restarts::at(etc.join("restart.json"), owner),
                project_adapters: ProjectAdapters::at(etc.clone(), owner),
            },
            clock.clone(),
        )?;
        let program = std::env::current_exe()?;
        say(
            &json!({"run": run, "type": "started", "program": program, "state": state, "file": file}),
        );
        Ok(Self {
            daemon,
            clock,
            gate,
            calls: BTreeMap::new(),
            directory,
        })
    }

    /// Returns once onod has noticed it.
    fn notices(&self, what: impl Fn(&Daemon) -> io::Result<bool>) -> Result<(), Failure> {
        let until = Instant::now() + NOTICES;
        while !what(&self.daemon)? {
            if Instant::now() >= until {
                return Err("onod did not notice what happened to its connection".into());
            }
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    fn listen(&mut self, call: u32) -> Result<(), Failure> {
        let state = self.directory.0.join(format!("call-{call}"));
        fs::create_dir(&state)?;
        let socket = ipc::socket(&state);
        let listener = UnixListener::bind(&socket)?;
        let is_over = Arc::new(AtomicBool::new(false));
        thread::spawn({
            let (desk, gate) = (self.daemon.desk(), Arc::clone(&self.gate));
            let is_over = Arc::clone(&is_over);
            move || {
                for (connection, stream) in (1_u32..).zip(listener.incoming().flatten()) {
                    if is_over.load(Ordering::SeqCst) {
                        return;
                    }
                    let token = CallToken {
                        run: gate.run,
                        call,
                        connection,
                        generation: gate.with(|line| line.generation),
                    };
                    let desk = desk.clone();
                    thread::spawn(move || token.serve(&desk, &stream));
                }
            }
        });
        self.calls.insert(call, Call { socket, is_over });
        say(&json!({"run": self.gate.run, "type": "listening", "call": call, "state": state}));
        Ok(())
    }

    fn ask(&self, call: u32, settle: Settle, is_lost: bool) -> Result<(), Failure> {
        let socket = self.calls.get(&call).ok_or("no such call")?.socket.clone();
        let run = self.gate.run;
        thread::spawn(move || {
            // None if onod hung up. One that has ended does.
            let response = ask(&socket, settle).ok().flatten();
            if !is_lost {
                say(&json!({"run": run, "type": "answered", "call": call, "response": response}));
            }
        });
        Ok(())
    }
}

/// Which request it is that onod looks at. Nobody infers that from who waits at the time.
#[derive(Clone, Copy)]
struct CallToken {
    run: u32,
    call: u32,
    /// "ono settle" opens one for each of its requests.
    connection: u32,
    /// Of the connection to the worker, when this one was accepted.
    generation: u32,
}
impl CallToken {
    fn serve(self, desk: &Desk, stream: &UnixStream) {
        let Self {
            run,
            call,
            connection,
            generation,
        } = self;
        let (looks, seen) = mpsc::channel::<Look>();
        thread::scope(|scope| {
            // The engine's lock is held during a look, so somebody else writes it down.
            scope.spawn(move || {
                for look in seen {
                    say(
                        &json!({"run": run, "type": "looked", "call": call, "connection": connection,
                        "generation": generation, "look": look}),
                    );
                }
            });
            // If it fails, the caller is hung up on, and says so.
            let _ = desk.serve(stream, &looks);
            drop(looks);
        });
        say(&json!({"run": run, "type": "served", "call": call, "connection": connection}));
    }
}

fn ask(socket: &Path, settle: Settle) -> io::Result<Option<ipc::Response>> {
    let stream = UnixStream::connect(socket)?;
    ipc::send(&stream, &ipc::Request::Settle { settle })?;
    ipc::Receiver::new(&stream).receive()
}

/// Where onod's connection arrives. It goes through once, each time that it is opened.
struct Gate {
    /// Tells what an ended onod still says from what the next one says.
    run: u32,
    line: Mutex<Line>,
    changed: Condvar,
}
#[derive(Default)]
struct Line {
    is_open: bool,
    /// How many connections there have been.
    generation: u32,
    current: Option<(TcpStream, Sender<ToOnod>)>,
}

/// What goes out on the connection to onod.
enum ToOnod {
    Text(String),
    Drain { mark: u32 },
}

/// onod takes the questions that it has, sends them, reads, and begins again. So whatever it took together with a question that was seen
/// here is sent before it answers one ping. A question that came up alone, after onod last took them, needs another turn, and so the
/// second ping. Should onod read both in one turn, such a question is seen at the next step.
const ROUNDS: u8 = 2;

impl Gate {
    fn with<T>(&self, f: impl FnOnce(&mut Line) -> T) -> T {
        let mut line = self
            .line
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = f(&mut line);
        self.changed.notify_all();
        result
    }
    fn open(&self) {
        self.with(|line| line.is_open = true);
    }
    fn break_off(&self) {
        if let Some((stream, _)) = self.with(|line| line.current.take()) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
    fn tell(&self, text: String) {
        self.orders(ToOnod::Text(text));
    }
    fn orders(&self, order: ToOnod) {
        self.with(|line| {
            if let Some((_, orders)) = &line.current {
                let _ = orders.send(order);
            }
        });
    }
    fn pass(&self) {
        let mut line = self
            .line
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !line.is_open {
            line = self
                .changed
                .wait(line)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        line.is_open = false;
    }

    fn serve(&self, stream: TcpStream) {
        let mut features = String::new();
        #[allow(clippy::result_large_err)]
        let check = |request: &Request, response: Response| {
            // Transcripts have a connection of their own, which is not part of this.
            if !request.uri().path().ends_with("/ws") {
                let mut no = ErrorResponse::new(None);
                *no.status_mut() = StatusCode::NOT_FOUND;
                return Err(no);
            }
            let given = request.headers().get("ono-features");
            features = given
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            self.pass();
            Ok(response)
        };
        let Ok(copy) = stream.try_clone() else { return };
        let Ok(socket) = tungstenite::accept_hdr(stream, check) else {
            return;
        };
        let (orders, told) = mpsc::channel();
        let generation = self.with(|line| {
            line.current = Some((copy, orders));
            line.generation += 1;
            line.generation
        });
        say(
            &json!({"run": self.run, "type": "connected", "generation": generation, "features": features}),
        );
        let _ = carry(socket, self.run, generation, &told);
    }
}

fn carry(
    mut socket: tungstenite::WebSocket<TcpStream>,
    run: u32,
    generation: u32,
    told: &Receiver<ToOnod>,
) -> Result<(), Error> {
    // Not as text: to onod, any text that is no hello comes from an older worker.
    let ping = |mark: u32, round: u8| {
        let [a, b, c, d] = mark.to_be_bytes();
        Message::Ping(vec![a, b, c, d, round].into())
    };
    socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(1)))?;
    loop {
        while let Ok(order) = told.try_recv() {
            socket.send(match order {
                ToOnod::Text(text) => Message::text(text),
                ToOnod::Drain { mark } => ping(mark, 1),
            })?;
        }
        match socket.read() {
            Ok(Message::Text(text)) if text.as_str() == "ping" => {
                socket.send(Message::text("pong"))?;
            }
            Ok(Message::Text(text)) => {
                let message: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                say(
                    &json!({"run": run, "type": "said", "generation": generation, "message": message}),
                );
            }
            Ok(Message::Pong(answer)) => {
                if let &[a, b, c, d, round] = &answer[..] {
                    let mark = u32::from_be_bytes([a, b, c, d]);
                    if round < ROUNDS {
                        socket.send(ping(mark, round + 1))?;
                    } else {
                        say(&json!({"run": run, "type": "drained", "mark": mark}));
                    }
                }
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error),
        }
    }
}
