//! The adapters for `drive/late-hook.spock`, and the process that stands in for `ono hook`.
//!
//! `late_hook`: a prompt whose hook onod hears in time or late, with the log and a simulated
//! Rex. `heard`: hooks of real processes over real connections. `caller::connected` sees who
//! they are, and `daemon::hear` gets to them with a real engine, which has no Rex here.
//! `shared` and `shared_same`: the same for two tabs whose hooks come from the daemon that
//! Codex tabs share, a process named `codex` that is in no tab.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::{BusyState, Delivery, Harness, Unresolved};
use ono_rex::{RecordId, Status};
use onod::{
    caller::{self, Caller},
    daemon,
    decision::{Decisions, Restarts},
    delivery::{self, Receipt, Session, Slot},
    engine::{Engine, Settings},
    handoff::adapter::ProjectAdapters,
    ipc::{self, LastWord, Receiver, Request},
    names::Names,
    process::ProcessIdentity,
    worker::link::Approvals,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

fn is_taken(s: &Session) -> bool {
    has_taken(s, &key())
}

fn has_taken(s: &Session, key: &Unresolved) -> bool {
    let receipt = s.receipt(key);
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

/// What stands in for the daemon that Codex tabs share: a process named `codex`, in no tab,
/// that runs the hook. The hook is told by this driver itself.
fn shared_daemon(hook: &str, socket: &str, request: &str) -> io::Result<()> {
    let ended = Command::new(hook)
        .args(["client", socket, request])
        .status()?;
    if ended.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("the hook ended with {ended}")))
    }
}

/// `kind`: what it tells of, as its part names that.
struct Hook<Kind> {
    process: Child,
    stream: UnixStream,
    caller: Caller,
    request: Request,
    kind: Kind,
    /// 1 waits, 2 gave up, 3 was killed.
    state: u8,
}
impl<Kind> Hook<Kind> {
    /// Starts it below this process, or below `codex`, a copy of this program that stands
    /// in for the daemon that Codex tabs share. Then as the daemon does: who it is at once,
    /// and what it says before the engine's lock.
    fn come(
        place: &Place,
        codex: Option<&Path>,
        request: &Request,
        kind: Kind,
    ) -> io::Result<Self> {
        let own = std::env::current_exe()?;
        let mut hook = match codex {
            Some(codex) => {
                let mut daemon = Command::new(codex);
                daemon.arg("daemon").arg(own);
                daemon
            }
            None => {
                let mut hook = Command::new(own);
                hook.arg("client");
                hook
            }
        };
        let process = hook
            .arg(&place.socket)
            .arg(serde_json::to_string(request)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        let (stream, _) = place.listener.accept()?;
        let caller = caller::connected(&stream)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let request = Receiver::new(&stream).receive()?;
        Ok(Self {
            process,
            stream,
            caller,
            request: request.ok_or(io::ErrorKind::UnexpectedEof)?,
            kind,
            state: 1,
        })
    }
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
impl<Kind> Drop for Hook<Kind> {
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

/// onod starts again with what this host's log has, and without Rex.
fn started(host: &Host) -> io::Result<(Engine, Directory)> {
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
        reporter: None,
        approvals: Approvals::at(state.0.join("approval.json"), u32::MAX),
        decisions: Decisions::at(state.0.join("settle.json"), u32::MAX),
        restarts: Restarts::at(state.0.join("restart.json"), u32::MAX),
        project_adapters: ProjectAdapters::at(state.0.join("etc"), u32::MAX),
    })?;
    Ok((engine, state))
}

/// onod typed "a" into the tab of an agent that this process stands in for, and started
/// again. So its hooks come from this process's children.
struct Heard {
    engine: Engine,
    _state: Directory,
    ours: String,
    /// Its kind: 0 the prompt that onod typed, 1 a person's, 2 a stop.
    hook: Option<Hook<u8>>,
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
        let (engine, state) = started(&host)?;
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
        self.hook = Some(Hook::come(place, None, &request, kind)?);
        Ok(())
    }
    fn hear(&mut self, hook: Hook<u8>) -> io::Result<()> {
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

// ─── shared ──────────────────────────────────────────────────────────────────

/// The agent of a tab as a process other than this one, so that a hook that this one starts
/// descends from no tab. It ends when this process does.
struct Agent(Child);
impl Agent {
    fn start() -> io::Result<Self> {
        let waits = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        Ok(Self(waits))
    }
    fn identity(&self) -> io::Result<ProcessIdentity> {
        ProcessIdentity::of(self.0.id()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}
impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A conversation of Codex, which its hooks name by an ID.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Conv {
    Red,
    Blue,
}
impl Conv {
    fn id(self) -> &'static str {
        match self {
            Self::Red => "0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11",
            Self::Blue => "7d1e4a52-0b93-4c1e-8f2a-5e6b7c8d9e22",
        }
    }
    fn of(s: &Session) -> Option<Self> {
        let id = &s.conversation()?.id;
        [Self::Red, Self::Blue].into_iter().find(|c| c.id() == id)
    }
}

/// What a hook tells of: the prompt that onod typed into "s" or into "t", a prompt of a
/// person's, or that its conversation is resumed.
#[derive(Clone, Copy, Serialize)]
enum Says {
    TextOfS,
    TextOfT,
    APersons,
    Resumed,
}

/// Two tabs with a Codex each that a person started, "s" and "t". onod typed a text into
/// each, with a marker of its own or with the same one, and started again. Their hooks come
/// from the daemon that the two share.
struct Shared {
    engine: Engine,
    state: Directory,
    _agents: [Agent; 2],
    /// What onod typed into "s" and into "t", and the attempts.
    texts: [String; 2],
    keys: [Unresolved; 2],
    hook: Option<Hook<(Says, Conv)>>,
    refused: bool,
}

#[derive(Serialize)]
struct SharedView {
    taken_s: bool,
    taken_t: bool,
    marked_s: bool,
    marked_t: bool,
    in_s: Option<Conv>,
    in_t: Option<Conv>,
    hook: u8,
    says: Option<Says>,
    of: Option<Conv>,
    refused: bool,
}

impl Shared {
    fn new(same: bool) -> io::Result<Self> {
        let agents = [Agent::start()?, Agent::start()?];
        let [first, second] = [agents[0].identity()?, agents[1].identity()?];
        let mut host = Host::with_agent(Harness::Codex, Some(first));
        host.tab.reporter = Some(first.pid);
        host.log.adopt("s", Names::adopted(None, None))?;
        host.report(Status::Idle);
        host.tab.swallows = true;
        let keys = [
            key(),
            Unresolved {
                session: "t".into(),
                ..key_of(if same { "a" } else { "b" })
            },
        ];
        let mut typed = vec![host.send("a")];
        // The simulated Rex has one tab, which is the other one from here on.
        let place = delivery::Place {
            tab: tab_in(1).0,
            by_hand: Some(second),
            ..host.s().place().cloned().ok_or(io::ErrorKind::NotFound)?
        };
        host.log
            .place("t", Harness::Codex, "boot", place, Names::default(), None)?;
        host.log.adopt("t", Names::adopted(None, None))?;
        host.tab.home = 1;
        host.tab.composer.clear();
        host.tab.reporter = Some(second.pid);
        host.queue(RecordId::Main, Status::Idle);
        while let Some(change) = host.tab.pending.pop_front() {
            host.log.change("t", change, &host.time)?;
        }
        typed.push(host.deliver(&Delivery {
            session: "t".into(),
            ..mail(&keys[1].attempt)
        }));
        let [s, t] = &host.tab.pastes[..] else {
            return Err(io::Error::other(format!("onod typed {typed:?}")));
        };
        if typed != [busy(BusyState::Typing), busy(BusyState::Typing)] || (s == t) != same {
            return Err(io::Error::other(format!("onod typed {typed:?}")));
        }
        let texts = [s.clone(), t.clone()];
        let (engine, state) = started(&host)?;
        Ok(Self {
            engine,
            state,
            _agents: agents,
            texts,
            keys,
            hook: None,
            refused: false,
        })
    }
    fn view(&self) -> io::Result<SharedView> {
        let log = self.engine.log();
        let (s, t) = (log.session("s")?, log.session("t")?);
        let hook = self.hook.as_ref();
        Ok(SharedView {
            taken_s: has_taken(s, &self.keys[0]),
            taken_t: has_taken(t, &self.keys[1]),
            marked_s: s.tied(),
            marked_t: t.tied(),
            in_s: Conv::of(s),
            in_t: Conv::of(t),
            hook: hook.map_or(0, |hook| hook.state),
            says: hook.map(|hook| hook.kind.0),
            of: hook.map(|hook| hook.kind.1),
            refused: self.refused,
        })
    }
    fn comes(&mut self, place: &Place, codex: &Path, says: Says, of: Conv) -> io::Result<()> {
        let (event, prompt) = match says {
            Says::TextOfS => ("UserPromptSubmit", Some(self.texts[0].as_str())),
            Says::TextOfT => ("UserPromptSubmit", Some(self.texts[1].as_str())),
            Says::APersons => ("UserPromptSubmit", Some("a person's")),
            Says::Resumed => ("SessionStart", None),
        };
        let mut payload = serde_json::json!({
            "hook_event_name": event,
            "session_id": of.id(),
            "transcript_path": format!("/nowhere/sessions/{}.jsonl", of.id()),
            "cwd": "/nowhere",
        });
        match prompt {
            Some(prompt) => payload["prompt"] = prompt.into(),
            None => payload["source"] = "resume".into(),
        }
        let request = Request::Hook {
            harness: Harness::Codex,
            event: event.into(),
            payload: payload.to_string(),
        };
        self.hook = Some(Hook::come(place, Some(codex), &request, (says, of))?);
        Ok(())
    }
    /// A refusal is a line in onod's own log.
    fn hear(&mut self, hook: Hook<(Says, Conv)>) -> io::Result<()> {
        let Request::Hook {
            harness,
            event,
            payload,
        } = &hook.request
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let journal = self.state.0.join("onod.log");
        let before = std::fs::read_to_string(&journal)?.len();
        let mut said = Receiver::new(&hook.stream);
        let payload = payload.as_bytes();
        daemon::hear(
            &mut self.engine,
            &mut said,
            &hook.caller,
            *harness,
            event,
            payload,
        )?;
        let noted = std::fs::read_to_string(&journal)?;
        let new = noted.get(before..).unwrap_or_default();
        self.refused = new.contains("refused a ");
        Ok(())
    }
    /// Whether the action was possible. An agent takes a text once.
    fn act(
        &mut self,
        place: &Place,
        codex: &Path,
        action: &str,
        of: Option<Conv>,
    ) -> io::Result<bool> {
        let SharedView {
            taken_s, taken_t, ..
        } = self.view()?;
        match (action, &mut self.hook, of) {
            ("text_of_s_comes", None, Some(of)) if !taken_s => {
                self.comes(place, codex, Says::TextOfS, of)?
            }
            ("text_of_t_comes", None, Some(of)) if !taken_t => {
                self.comes(place, codex, Says::TextOfT, of)?
            }
            ("a_persons_prompt_comes", None, Some(of)) => {
                self.comes(place, codex, Says::APersons, of)?
            }
            ("a_resume_comes", None, Some(of)) => self.comes(place, codex, Says::Resumed, of)?,
            ("hook_gives_up", Some(hook), _) if hook.state == 1 => hook.end(true)?,
            ("onod_hears", Some(_), _) => {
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
    /// `args`: the conversation, of an action that names one.
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Conv>,
    },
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
        ["daemon", hook, socket, request] => shared_daemon(hook, socket, request)?,
        ["shared" | "shared_same"] => {
            let same = args[..] == ["shared_same"];
            let place = Place::new()?;
            // It is in no tab, and Codex by its name alone.
            let dir = Directory::create();
            let codex = dir.0.join("codex");
            std::fs::copy(std::env::current_exe()?, &codex)?;
            let mut driver = Shared::new(same)?;
            for line in io::stdin().lock().lines() {
                let took = match serde_json::from_str(&line?)? {
                    Told::Quit => break,
                    Told::Reset => {
                        driver = Shared::new(same)?;
                        true
                    }
                    Told::Step { action, args } => {
                        let action = action.strip_prefix("Shared::").unwrap_or(&action);
                        driver.act(&place, &codex, action, args.first().copied())?
                    }
                };
                reply(took, driver.view()?)?;
            }
        }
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
                    Told::Step { action, .. } => {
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
                    Told::Step { action, .. } => {
                        driver.act(action.strip_prefix("Late::").unwrap_or(&action))
                    }
                };
                reply(took, driver.view())?;
            }
        }
    }
    Ok(())
}
