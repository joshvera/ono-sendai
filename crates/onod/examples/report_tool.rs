//! The adapter for `specs/report-tool.spock`: who gets the tool for reports, and who is told.
//!
//! Real are the files that the installer writes for `agy`, `Engine::opening_launch` with the
//! command line, the log over restarts, the engine's answer to a hook, and the text that the
//! log types. No tab is opened, so the driver puts what the engine says of the launch into the
//! log itself. `follow` does that in onod, which a test in `engine.rs` has with a real Rex.
//!
//! The hook on the command line of Claude Code is run as Claude Code would. The `ono` in it is
//! this program, which answers with the same function.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::{
    event::{Assignment, Harness, Role},
    install::Installer,
    report,
};
use ono_rex::Status;
use onod::{
    caller::Caller,
    decision::{Decisions, Restarts},
    delivery::Place,
    engine::{Engine, Settings},
    handoff::adapter::ProjectAdapters,
    ipc::{OpenTab, Placement},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    worker::link::Approvals,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

type Failure = Box<dyn std::error::Error>;
type Done<T> = Result<T, Failure>;

const SERVERS: &str = ".gemini/config/mcp_config.json";
const SETTINGS: &str = ".gemini/antigravity-cli/settings.json";
const CONVERSATION: &str = "0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Argument>,
    },
    Quit,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Argument {
    Is(bool),
    Kind(Kind),
    As(As),
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Kind {
    Claude,
    Agy,
    Codex,
    Pi,
}
impl Kind {
    fn harness(self) -> Harness {
        match self {
            Self::Claude => Harness::Claude,
            Self::Agy => Harness::Agy,
            Self::Codex => Harness::Codex,
            Self::Pi => Harness::Pi,
        }
    }
    /// The hook with which this harness gets its assignment.
    fn hook(self) -> (&'static str, Value) {
        let plain = |event: &str| {
            json!({
                "hook_event_name": event, "session_id": CONVERSATION, "cwd": "/nowhere",
                "transcript_path": "/nowhere/t.jsonl", "source": "startup",
                "prompt": "Go on.", "start": true,
            })
        };
        match self {
            Self::Claude | Self::Codex => ("SessionStart", plain("SessionStart")),
            Self::Pi => ("before_agent_start", plain("before_agent_start")),
            Self::Agy => (
                "PreInvocation",
                json!({
                    "hookEventName": "PreInvocation", "conversationId": CONVERSATION,
                    "rootConversationId": CONVERSATION, "transcriptPath": "/nowhere/t.jsonl",
                    "invocationNum": 0, "initialNumSteps": 1, "lastUserInput": "Go on.",
                }),
            ),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum As {
    Worker,
    Orchestrator,
}
#[derive(Clone, Copy, PartialEq, Serialize)]
enum Began {
    Nothing,
    Opened,
    ByHand,
    Before,
}
#[derive(Clone, Copy, PartialEq, Serialize)]
enum Heard {
    Silence,
    Untold,
    Told,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
enum Call {
    Never,
    AgentsTaken,
    AgentsRefused,
    SubagentsTaken,
    SubagentsRefused,
}

#[derive(Clone, Serialize)]
struct View {
    server: bool,
    rule: bool,
    strict: bool,
    kind: Kind,
    began: Began,
    role: As,
    offered: bool,
    allowed: bool,
    checked: bool,
    called: Call,
    known: bool,
    heard: Heard,
    heard_as: As,
}
#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

struct Driver {
    dir: Directory,
    ono: PathBuf,
    sessions: usize,
    revision: u32,
    /// The hooks before a call of the tool, as Claude Code got them at its start.
    checks: Vec<Value>,
    view: View,
}

/// Like every harness would: `--name value` pairs up to the prompt.
fn after<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

impl Driver {
    fn new() -> Done<Self> {
        let dir = Directory::create();
        fs::create_dir(dir.0.join("sessions"))?;
        // A link, as an installed `ono` can be one.
        let ono = dir.0.join("ono");
        std::os::unix::fs::symlink(std::env::current_exe()?, &ono)?;
        let driver = Self {
            ono,
            dir,
            sessions: 0,
            revision: 0,
            checks: vec![],
            view: View {
                server: false,
                rule: false,
                strict: false,
                kind: Kind::Claude,
                began: Began::Nothing,
                role: As::Worker,
                offered: false,
                allowed: false,
                checked: false,
                called: Call::Never,
                known: false,
                heard: Heard::Silence,
                heard_as: As::Worker,
            },
        };
        Ok(driver)
    }
    fn home(&self) -> &Path {
        &self.dir.0
    }
    fn session(&self) -> String {
        format!("s{}", self.sessions)
    }
    /// Each call is an onod that has just started.
    fn engine(&self) -> Done<Engine> {
        let state = self.home();
        Ok(Engine::open(Settings {
            state: state.to_owned(),
            rex: state.join("no-rex"),
            placeholder: vec!["onod".into()],
            reporter: Some(self.ono.clone()),
            approvals: Approvals::at(state.join("approval.json"), u32::MAX),
            decisions: Decisions::at(state.join("settle.json"), u32::MAX),
            restarts: Restarts::at(state.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(state.join("etc"), u32::MAX),
        })?)
    }

    fn agys_files_are(&mut self, server: bool, rule: bool, strict: bool) -> Done<()> {
        let installer = Installer::new(&self.ono, Path::new("/nowhere"))?;
        installer.install(Harness::Agy, self.home())?;
        let change = |file: &str, change: &dyn Fn(&mut Value)| -> Done<()> {
            let file = self.home().join(file);
            let mut all = serde_json::from_slice(&fs::read(&file)?)?;
            change(&mut all);
            Ok(fs::write(file, all.to_string())?)
        };
        change(SERVERS, &|all| {
            if !server {
                all["mcpServers"] = json!({"ono": {"serverUrl": "https://ono.test/mcp"}});
            }
        })?;
        change(SETTINGS, &|all| {
            if !rule {
                all["permissions"]["allow"] = json!(["command(ls)"]);
            }
            all["toolPermission"] = json!(if strict { "strict" } else { "request-review" });
        })?;
        (self.view.server, self.view.rule, self.view.strict) = (server, rule, strict);
        Ok(())
    }

    /// What the process has, by its command line or by the files of `agy`.
    fn has(&self, kind: Kind, args: &[String]) -> Done<(bool, bool)> {
        if kind == Kind::Agy {
            let View {
                server,
                rule,
                strict,
                ..
            } = self.view;
            return Ok((server, rule && !strict));
        }
        let read = |name: &str| -> Done<Value> {
            Ok(after(args, name).map_or(Ok(Value::Null), serde_json::from_str)?)
        };
        let server = &read("--mcp-config")?["mcpServers"]["ono_report"];
        let runs = json!({"command": self.ono, "args": ["mcp", "report"]});
        let rules = &read("--settings")?["permissions"]["allow"];
        Ok((
            *server == runs,
            *rules == json!(["mcp__ono_report__report_status"]),
        ))
    }

    fn starts(&mut self, kind: Kind, began: Began, role: As) -> Done<()> {
        // One agent at a time, since this process stands in for each.
        let before = (self.sessions > 0).then(|| self.session());
        if let Some(before) = &before {
            self.ends(before)?;
        }
        self.sessions += 1;
        let id = self.session();
        let mut args = vec![];
        let mut known = false;
        if began == Began::Opened {
            // A conversation of the same harness goes on in the new tab.
            let resumed_from = match before {
                Some(before) if self.view.kind == kind => Some(before),
                _ => None,
            };
            let open = OpenTab {
                harness: kind.harness(),
                cwd: self.home().to_owned(),
                config_dir: self.home().to_owned(),
                placement: Placement::Group("tests".into()),
                prompt: None,
                model: Some("m".into()),
                effort: None,
                resumed_from,
                label: None,
                role: None,
                program: None,
                env: BTreeMap::new(),
            };
            let (launch, has_tool) = self.engine()?.opening_launch(&id, &open)??;
            let texts = launch.args.into_iter().map(|arg| arg.into_string());
            args = texts
                .collect::<Result<_, _>>()
                .map_err(|_| "an argument that is no text")?;
            known = has_tool;
        }
        let (offered, allowed) = self.has(kind, &args)?;
        self.checks = checks(&args)?;
        let me = ProcessIdentity::of(std::process::id()).ok_or("no process")?;
        let place = Place {
            tab: format!("session:s/block:{}", self.sessions),
            cwd: self.home().to_owned(),
            config_dir: Some(self.home().to_owned()),
            resumed_from: None,
            // Without Rex this is how the engine knows the tab's agent, which is this process.
            by_hand: Some(me),
            effort_only: false,
            report_tool: known,
        };
        let mut log = Log::open(self.home().join("sessions"))?;
        log.place(&id, kind.harness(), "boot", place, Names::default(), None)?;
        log.adopt(&id, Names::adopted(None, None))?;
        drop(log);
        self.rewrite(&id, |all| {
            // It has taken a prompt from onod, so it gets its assignment.
            all["marked"] = json!(true);
            // An onod that did not know of the tool wrote no mark.
            if began == Began::Before
                && let Some(place) = all["place"].as_object_mut()
            {
                place.remove("report_tool");
            }
        })?;
        self.view = View {
            kind,
            began,
            role,
            offered,
            allowed,
            checked: !self.checks.is_empty(),
            called: Call::Never,
            known: self.known()?,
            heard: Heard::Silence,
            heard_as: role,
            ..self.view
        };
        Ok(())
    }

    /// The conversation has a name, and its tab is gone.
    fn ends(&self, id: &str) -> Done<()> {
        let mut log = Log::open(self.home().join("sessions"))?;
        let conversation = onod::delivery::Conversation {
            id: CONVERSATION.into(),
            transcript: Some(self.home().join("t.jsonl")),
        };
        log.converse(id, conversation, &ono_harnesses::Moment::Start, false)?;
        let exit = ono_rex::Change::ChildExited {
            exit_code: 0,
            error: None,
        };
        Ok(log.change(id, exit, &Time::default())?)
    }

    /// Changes the file of a session, which no onod has open.
    fn rewrite(&self, id: &str, change: impl Fn(&mut Value)) -> Done<()> {
        for entry in fs::read_dir(self.home().join("sessions"))? {
            let file = entry?.path();
            let Ok(mut all) = serde_json::from_slice::<Value>(&fs::read(&file)?) else {
                continue;
            };
            if all["id"] == id {
                change(&mut all);
                return Ok(fs::write(&file, all.to_string())?);
            }
        }
        Err("no file of the session".into())
    }

    fn known(&self) -> Done<bool> {
        let log = Log::open(self.home().join("sessions"))?;
        Ok(log.session(&self.session())?.report_tool().is_some())
    }

    fn assignment(&mut self) -> Assignment {
        self.revision += 1;
        Assignment {
            role: match self.view.role {
                As::Worker => Role::Worker,
                As::Orchestrator => Role::Orchestrator,
            },
            project_id: Some("p1".into()),
            project_name: Some("Ono".into()),
            instructions: "Be kind.".into(),
            revision: self.revision,
        }
    }

    fn a_hook_tells(&mut self) -> Done<()> {
        let assignment = self.assignment();
        let id = self.session();
        let mut engine = self.engine()?;
        engine.assign(&id, assignment)?;
        let me = ProcessIdentity::of(std::process::id()).ok_or("no process")?;
        let kind = self.view.kind;
        let (event, payload) = kind.hook();
        let payload = payload.to_string();
        let answer = engine.hook(&Caller::of(me), kind.harness(), event, payload.as_bytes())?;
        let journal = || fs::read_to_string(self.home().join("onod.log")).unwrap_or_default();
        let text = answer.output.ok_or_else(journal)?;
        self.hears(&text)
    }

    /// The same mark in a session whose tab takes a prompt. Rex is simulated.
    fn a_prompt_tells(&mut self) -> Done<()> {
        let assignment = self.assignment();
        let known = {
            let log = Log::open(self.home().join("sessions"))?;
            let session = log.session(&self.session())?;
            session.place().ok_or("no place")?.report_tool
        };
        let mut host = Host::with_tool(self.view.kind.harness(), known);
        host.log.assign("s", assignment)?;
        host.report(Status::Idle);
        host.send("a");
        let text = host.tab.pastes.first().cloned();
        self.hears(&text.ok_or("nothing was typed")?)
    }

    /// As the documentation of Claude Code has it: each hook gets the call, a `deny` refuses
    /// it, and a hook that fails does so only with `onFailure`.
    fn claude_calls(&mut self, is_subagent: bool, fails: bool) -> Done<()> {
        // A main agent can have a type too.
        let mut payload = json!({
            "hook_event_name": "PreToolUse", "session_id": CONVERSATION, "cwd": "/nowhere",
            "transcript_path": "/nowhere/t.jsonl", "tool_use_id": "t", "agent_type": "worker",
            "tool_name": "mcp__ono_report__report_status",
            "tool_input": {"state": "done", "summary": "All done."},
        });
        if is_subagent {
            payload["agent_id"] = json!("a1");
        }
        let mut payload = payload.to_string();
        if fails {
            payload.truncate(payload.len() / 2);
        }
        let mut is_refused = false;
        for check in &self.checks {
            let program = check["command"].as_str().ok_or("no command")?;
            let args = check["args"].as_array().into_iter().flatten();
            let mut hook = Command::new(program)
                .args(args.filter_map(Value::as_str))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let mut input = hook.stdin.take().ok_or("no input")?;
            input.write_all(payload.as_bytes())?;
            drop(input);
            let said = hook.wait_with_output()?;
            is_refused |= if said.status.success() {
                let answer: Value = serde_json::from_slice(&said.stdout).unwrap_or_default();
                answer["hookSpecificOutput"]["permissionDecision"] == "deny"
            } else {
                check["onFailure"] == "block"
            };
        }
        self.view.called = match (is_subagent, is_refused) {
            (false, false) => Call::AgentsTaken,
            (false, true) => Call::AgentsRefused,
            (true, false) => Call::SubagentsTaken,
            (true, true) => Call::SubagentsRefused,
        };
        Ok(())
    }

    fn hears(&mut self, text: &str) -> Done<()> {
        if !text.contains("Be kind.") {
            return Err(format!("no assignment: {text}").into());
        }
        let name = match self.view.kind {
            Kind::Claude => Some("mcp__ono_report__report_status"),
            Kind::Agy => Some("ono_report/report_status"),
            Kind::Codex | Kind::Pi => None,
        };
        // A wrong name is as bad as none.
        let is_told = name.is_some_and(|name| text.contains(&format!("`{name}` once")));
        self.view.heard = if is_told { Heard::Told } else { Heard::Untold };
        self.view.heard_as = self.view.role;
        Ok(())
    }

    /// Whether the action was possible.
    fn act(&mut self, action: &str, args: &[Argument]) -> Done<bool> {
        use Argument::{As as Role, Is, Kind};
        let name = action.strip_prefix("Machine::").unwrap_or(action);
        let is_there = self.view.began != Began::Nothing;
        match (name, args) {
            ("agys_files_are", [Is(server), Is(rule), Is(strict)]) => {
                self.agys_files_are(*server, *rule, *strict)?
            }
            ("onod_opens", [Kind(kind), Role(role)]) => self.starts(*kind, Began::Opened, *role)?,
            ("a_person_starts", [Kind(kind)]) => self.starts(*kind, Began::ByHand, As::Worker)?,
            ("an_old_onod_had_opened", [Kind(kind)]) => {
                self.starts(*kind, Began::Before, As::Worker)?
            }
            ("the_role_changes", []) if is_there => {
                self.view.role = match self.view.role {
                    As::Worker => As::Orchestrator,
                    As::Orchestrator => As::Worker,
                }
            }
            ("onod_restarts", []) => {
                drop(self.engine()?);
                self.view.known = is_there && self.known()?;
            }
            ("a_hook_tells", []) if is_there => self.a_hook_tells()?,
            ("a_prompt_tells", []) if is_there => self.a_prompt_tells()?,
            ("claude_calls", [Is(is_subagent), Is(fails)])
                if self.view.kind == self::Kind::Claude && self.view.offered =>
            {
                self.claude_calls(*is_subagent, *fails)?
            }
            ("the_role_changes" | "a_hook_tells" | "a_prompt_tells", [])
            | ("claude_calls", [Is(_), Is(_)]) => return Ok(false),
            _ => return Err(format!("unknown action {action}").into()),
        }
        Ok(true)
    }
}

/// Those that run before a call of the tool.
fn checks(args: &[String]) -> Done<Vec<Value>> {
    let Some(settings) = after(args, "--settings") else {
        return Ok(vec![]);
    };
    let settings: Value = serde_json::from_str(settings)?;
    let groups = settings["hooks"]["PreToolUse"].as_array();
    let ours = |group: &&Value| group["matcher"] == "mcp__ono_report__report_status";
    let hooks = groups.into_iter().flatten().filter(ours);
    let hooks = hooks.filter_map(|group| group["hooks"].as_array());
    Ok(hooks.flatten().cloned().collect())
}

/// `ono mcp report --check-caller`.
fn check_caller() -> Done<()> {
    let mut payload = vec![];
    io::stdin().read_to_end(&mut payload)?;
    if let Some(refusal) = report::check_caller(&payload)? {
        println!("{refusal}");
    }
    Ok(())
}

fn main() -> Done<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["mcp", "report", report::CHECK_CALLER] {
        return check_caller();
    }
    let mut driver = Driver::new()?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let outcome = match serde_json::from_str(&line)? {
            Request::Reset => {
                driver = Driver::new()?;
                "took"
            }
            Request::Step { action, args } => match driver.act(&action, &args)? {
                true => "took",
                false => "refused",
            },
            Request::Quit => break,
        };
        let state = driver.view.clone();
        println!("{}", serde_json::to_string(&Reply { outcome, state })?);
    }
    Ok(())
}
