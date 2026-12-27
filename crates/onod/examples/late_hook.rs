//! The adapters for `drive/late-hook.spock`, and the process that stands in for `ono hook`.
//!
//! `late_hook`: a prompt whose hook onod hears in time or late, with the log and a simulated
//! Rex. `heard`: hooks of real processes over real connections. `caller::connected` sees who
//! they are, and `daemon::hear` gets to them with a real engine, which has no Rex here.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::Harness;
use ono_rex::{RecordId, Status};
use onod::{
    caller::{self, Caller},
    daemon,
    decision::{Decisions, Restarts},
    delivery::{Receipt, Session, Slot},
    engine::{Engine, Settings},
    ipc::{self, LastWord, Receiver, Request},
    process::ProcessIdentity,
    worker::link::Approvals,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};

fn is_taken(s: &Session) -> bool {
    let receipt = s.receipt(&key());
    receipt.is_some_and(|r| matches!(r, Receipt::Taken | Receipt::Confirmed { .. }))
}

// ─── late_hook ───────────────────────────────────────────────────────────────

/// `hook`: 1 in time, 2 late.
struct Rule {
    host: Host,
    hook: u8,
    ours: bool,
    over: bool,
    ran: bool,
}

#[derive(Serialize)]
struct RuleView {
    slot: u8,
    taken: bool,
    hook: u8,
    ours: bool,
    over: bool,
    works: bool,
    ran: bool,
    expects: bool,
}

impl Rule {
    fn new() -> Self {
        let mut host = Host::new(Harness::Claude);
        // At rest beside a job: only there does onod see that the agent went on by itself.
        host.report(Status::Idle);
        host.report(Status::Working);
        host.queue(RecordId::Named("shell".into()), Status::Working);
        host.flush();
        host.report(Status::Resting);
        host.tab.swallows = true;
        host.send("a");
        host.tab.blind = true;
        Self {
            host,
            hook: 0,
            ours: false,
            over: false,
            ran: false,
        }
    }
    fn view(&self) -> RuleView {
        let s = self.host.s();
        RuleView {
            slot: match s.slot() {
                Slot::Free => 0,
                Slot::Typing { .. } => 1,
                Slot::Submitted { .. } => 2,
                Slot::Unconfirmed(_) | Slot::Dirty(_) => 3,
            },
            taken: is_taken(s),
            hook: self.hook,
            ours: self.ours,
            over: self.over,
            works: s.records()[&RecordId::Main].status == Status::Working,
            ran: self.ran,
            expects: s.awaiting_link(),
        }
    }
    fn hear(&mut self) {
        let h = &mut self.host;
        let text = if self.ours {
            typed_text("a")
        } else {
            "a person's".into()
        };
        if self.hook == 1 {
            h.hook(&text);
        } else {
            h.log.late_prompt("s", &text, &mut h.tab, &h.time).unwrap();
        }
        self.ran &= !self.ours;
        (self.hook, self.ours, self.over) = (0, false, false);
    }
    /// Whether the action was possible.
    fn act(&mut self, action: &str) -> bool {
        let RuleView { slot, works, .. } = self.view();
        let (hook, ran) = (self.hook, self.ran);
        match action {
            "hook_comes" if matches!(slot, 1 | 3) && hook == 0 && !works => {
                (self.hook, self.ours) = (1, true)
            }
            "a_persons_hook_comes" if slot == 3 && hook == 0 && !works => self.hook = 1,
            "onod_gives_up" if slot == 1 && !ran => self.host.seconds(20),
            "hook_gives_up" if hook == 1 => self.hook = 2,
            "agent_works_by_itself" if slot == 1 && hook == 0 && !ran => {
                self.host.report(Status::Working);
                self.host.report(Status::Resting);
                self.ran = true;
            }
            "something_is_done" if slot == 3 && hook != 0 && !works => {
                self.host.report(Status::Done);
                self.over = true;
            }
            "turn_runs" if slot == 3 && hook == 2 && !self.over && !works => {
                self.host.report(Status::Working)
            }
            "onod_hears" if hook == 2 || hook == 1 && self.ours && !ran => self.hear(),
            "turn_starts" if slot == 2 && !works => self.host.report(Status::Working),
            _ => return false,
        }
        true
    }
}

// ─── heard ───────────────────────────────────────────────────────────────────

/// What stands in for `ono hook`: it says what happened and waits. On a line from this
/// driver it gives up as `ono hook` does. Otherwise something kills it.
fn client(socket: &str, request: &str) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(request.as_bytes())?;
    stream.write_all(b"\n")?;
    let mut told = String::new();
    io::stdin().read_line(&mut told)?;
    if told.trim() == "give up" {
        ipc::send(&stream, &LastWord::GaveUp)?;
    }
    Ok(())
}

/// `kind`: 0 the prompt that onod typed, 1 a person's, 2 a stop.
struct Hook {
    process: Child,
    stream: UnixStream,
    caller: Caller,
    request: Request,
    kind: u8,
    /// 1 waits, 2 gave up, 3 was killed.
    state: u8,
}
impl Hook {
    fn end(&mut self, gives_up: bool) -> io::Result<()> {
        match self.process.stdin.take() {
            Some(mut told) if gives_up => writeln!(told, "give up")?,
            _ => self.process.kill()?,
        }
        self.process.wait()?;
        self.state = if gives_up { 2 } else { 3 };
        Ok(())
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Place {
    listener: UnixListener,
    socket: PathBuf,
}
impl Place {
    fn new() -> io::Result<Self> {
        // A socket's path must be short.
        let socket = PathBuf::from(format!("/tmp/ono-heard-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        Ok(Self {
            listener: UnixListener::bind(&socket)?,
            socket,
        })
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// onod typed "a" into the tab of an agent that this process stands in for, and started
/// again. So its hooks come from this process's children.
struct Heard {
    engine: Engine,
    _state: Directory,
    ours: String,
    hook: Option<Hook>,
    answered: bool,
}

#[derive(Serialize)]
struct HeardView {
    taken: bool,
    submitted: bool,
    hook: u8,
    kind: u8,
    known: bool,
    answered: bool,
}

impl Heard {
    fn new() -> io::Result<Self> {
        let agent = ProcessIdentity::of(std::process::id()).ok_or(io::ErrorKind::NotFound)?;
        let mut host = Host::with_agent(Harness::Claude, Some(agent));
        host.tab.reporter = Some(agent.pid);
        host.report(Status::Idle);
        host.tab.swallows = true;
        host.send("a");
        let ours = host.tab.pastes.first().cloned().unwrap_or_default();
        let state = Directory::create();
        let sessions = state.0.join("sessions");
        std::fs::create_dir(&sessions)?;
        for file in std::fs::read_dir(&host.dir.0)? {
            let file = file?;
            std::fs::copy(file.path(), sessions.join(file.file_name()))?;
        }
        let engine = Engine::open(Settings {
            state: state.0.clone(),
            rex: state.0.join("no-rex"),
            placeholder: vec!["onod".into()],
            approvals: Approvals::at(state.0.join("approval.json"), u32::MAX),
            decisions: Decisions::at(state.0.join("settle.json"), u32::MAX),
            restarts: Restarts::at(state.0.join("restart.json"), u32::MAX),
        })?;
        Ok(Self {
            engine,
            _state: state,
            ours,
            hook: None,
            answered: false,
        })
    }
    fn view(&self) -> io::Result<HeardView> {
        let s = self.engine.log().session("s")?;
        let hook = self.hook.as_ref();
        Ok(HeardView {
            taken: is_taken(s),
            submitted: matches!(s.slot(), Slot::Submitted { .. }),
            hook: hook.map_or(0, |hook| hook.state),
            kind: hook.map_or(0, |hook| hook.kind),
            known: s.conversation().is_some(),
            answered: self.answered,
        })
    }
    fn comes(&mut self, place: &Place, kind: u8) -> io::Result<()> {
        let (event, prompt) = match kind {
            0 => ("UserPromptSubmit", self.ours.as_str()),
            1 => ("UserPromptSubmit", "a person's"),
            _ => ("Stop", ""),
        };
        let payload = serde_json::json!({
            "hook_event_name": event,
            "session_id": "0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11",
            "transcript_path": "/nowhere/projects/p/0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11.jsonl",
            "cwd": "/nowhere",
            "prompt": prompt,
        });
        let request = Request::Hook {
            harness: Harness::Claude,
            event: event.into(),
            payload: payload.to_string(),
        };
        let process = Command::new(std::env::current_exe()?)
            .arg("client")
            .arg(&place.socket)
            .arg(serde_json::to_string(&request)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        // As the daemon does: who it is at once, and what it says before the engine's lock.
        let (stream, _) = place.listener.accept()?;
        let caller = caller::connected(&stream)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let request = Receiver::new(&stream).receive()?;
        self.hook = Some(Hook {
            process,
            stream,
            caller,
            request: request.ok_or(io::ErrorKind::UnexpectedEof)?,
            kind,
            state: 1,
        });
        Ok(())
    }
    fn hear(&mut self, hook: Hook) -> io::Result<()> {
        let Request::Hook {
            harness,
            event,
            payload,
        } = &hook.request
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let mut said = Receiver::new(&hook.stream);
        let payload = payload.as_bytes();
        let answer = daemon::hear(
            &mut self.engine,
            &mut said,
            &hook.caller,
            *harness,
            event,
            payload,
        )?;
        self.answered = answer.is_some();
        Ok(())
    }
    /// Whether the action was possible.
    fn act(&mut self, place: &Place, action: &str) -> io::Result<bool> {
        match (action, &mut self.hook) {
            ("our_prompt_comes", None) => self.comes(place, 0)?,
            ("a_persons_prompt_comes", None) => self.comes(place, 1)?,
            ("a_stop_comes", None) => self.comes(place, 2)?,
            ("hook_gives_up", Some(hook)) if hook.state == 1 => hook.end(true)?,
            ("hook_is_killed", Some(hook)) if hook.state == 1 => hook.end(false)?,
            ("onod_hears", Some(_)) => {
                if let Some(hook) = self.hook.take() {
                    self.hear(hook)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

// ─── The driver ──────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Told {
    Reset,
    Step { action: String },
    Quit,
}
#[derive(Serialize)]
struct Reply<View> {
    outcome: &'static str,
    state: View,
}
fn reply(took: bool, state: impl Serialize) -> Result<(), Box<dyn std::error::Error>> {
    let outcome = if took { "took" } else { "refused" };
    println!("{}", serde_json::to_string(&Reply { outcome, state })?);
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["client", socket, request] => client(socket, request)?,
        ["heard"] => {
            let place = Place::new()?;
            let mut driver = Heard::new()?;
            for line in io::stdin().lock().lines() {
                let took = match serde_json::from_str(&line?)? {
                    Told::Quit => break,
                    Told::Reset => {
                        driver = Heard::new()?;
                        true
                    }
                    Told::Step { action } => {
                        driver.act(&place, action.strip_prefix("Heard::").unwrap_or(&action))?
                    }
                };
                reply(took, driver.view()?)?;
            }
        }
        _ => {
            let mut driver = Rule::new();
            for line in io::stdin().lock().lines() {
                let took = match serde_json::from_str(&line?)? {
                    Told::Quit => break,
                    Told::Reset => {
                        driver = Rule::new();
                        true
                    }
                    Told::Step { action } => {
                        driver.act(action.strip_prefix("Late::").unwrap_or(&action))
                    }
                };
                reply(took, driver.view())?;
            }
        }
    }
    Ok(())
}
