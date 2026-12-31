//! Spock stdio adapter for `specs/orchestrator-autocompact.spock` (`launch_policy`).
//! Drives the real `Engine::opening_launch` and all four harness adapters.
use ono_harnesses::{
    Moment,
    event::{Assignment, Harness, Role},
};
use ono_rex::Change;
use onod::{
    decision::{Decisions, Restarts},
    delivery::{Clock, Conversation, Place},
    engine::{Engine, Settings},
    handoff::adapter::ProjectAdapters,
    ipc::{OpenTab, Placement},
    log::Log,
    names::Names,
    worker::link::Approvals,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<serde_json::Value>,
    },
    Quit,
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

#[derive(Serialize)]
struct View {
    emitted: &'static str,
    env_stripped: bool,
    stale_resumed_leak: bool,
    opened: bool,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct FixedClock;

impl Clock for FixedClock {
    fn awake_ms(&self) -> u64 {
        0
    }
    fn unix_ms(&self) -> u64 {
        0
    }
}

fn seed_ended_session(
    state: &Path,
    id: &str,
    harness: Harness,
    role: Role,
    cwd: &Path,
) -> io::Result<()> {
    let logs = state.join("sessions");
    std::fs::create_dir_all(&logs)?;
    let mut log = Log::open(&logs)?;
    let place = Place {
        tab: format!("tab-{id}"),
        cwd: cwd.to_owned(),
        config_dir: Some(cwd.to_owned()),
        resumed_from: None,
        by_hand: None,
        effort_only: false,
        report_tool: false,
    };
    log.place(id, harness, "boot", place, Names::default(), None)?;
    log.assign(id, assignment(role))?;
    log.converse(
        id,
        Conversation {
            id: format!("conv-{id}"),
            transcript: None,
        },
        &Moment::Start,
        false,
    )?;
    log.change(
        id,
        Change::ChildExited {
            exit_code: 0,
            error: None,
        },
        &FixedClock,
    )?;
    Ok(())
}

struct Rig {
    dir: PathBuf,
    next_id: u64,
    view: View,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn harness_of(name: &str) -> Harness {
    match name {
        "Claude" => Harness::Claude,
        "Codex" => Harness::Codex,
        "Agy" => Harness::Agy,
        "Pi" => Harness::Pi,
        other => panic!("unknown harness {other}"),
    }
}

fn role_of(v: &serde_json::Value) -> Option<Role> {
    match v {
        serde_json::Value::String(s) if s == "None" => None,
        serde_json::Value::Object(map) => match map.get("Some").and_then(|s| s.as_str()) {
            Some("Orchestrator") => Some(Role::Orchestrator),
            Some("Worker") => Some(Role::Worker),
            other => panic!("unknown Some role {other:?}"),
        },
        other => panic!("unknown role {other}"),
    }
}

fn assignment(role: Role) -> Assignment {
    Assignment {
        role,
        project_id: None,
        project_name: None,
        instructions: "rules".into(),
        revision: 1,
    }
}

impl Rig {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("onod-drive-autocompact-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            dir,
            next_id: 0,
            view: View {
                emitted: "EmittedNone",
                env_stripped: true,
                stale_resumed_leak: false,
                opened: false,
            },
        }
    }

    fn settings(&self) -> Settings {
        let test = std::env::current_exe().unwrap();
        Settings {
            state: self.dir.clone(),
            rex: self.dir.join("no-rex.sock"),
            placeholder: vec![test.into()],
            reporter: None,
            approvals: Approvals::at(self.dir.join("approval.json"), u32::MAX),
            decisions: Decisions::at(self.dir.join("settle.json"), u32::MAX),
            restarts: Restarts::at(self.dir.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(self.dir.join("etc"), u32::MAX),
        }
    }

    fn fresh_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }

    fn open(
        &mut self,
        harness: Harness,
        early: Option<Role>,
        wire: Option<Role>,
        resumed_role: Option<Role>,
    ) {
        let resumed_from = resumed_role.map(|role| {
            let old = self.fresh_id("old");
            seed_ended_session(&self.dir, &old, harness, role, &self.dir).unwrap();
            old
        });

        let mut engine = Engine::open(self.settings()).unwrap();
        let id = self.fresh_id("s");
        if let Some(role) = early {
            engine.assign(&id, assignment(role)).unwrap();
        }
        let open = OpenTab {
            harness,
            cwd: self.dir.clone(),
            config_dir: self.dir.clone(),
            placement: Placement::Group("tests".into()),
            prompt: None,
            model: Some("m".into()),
            effort: None,
            resumed_from,
            label: None,
            role: wire,
            program: None,
            env: BTreeMap::new(),
        };
        let (launch, _) = engine.opening_launch(&id, &open).unwrap().unwrap();
        let args: Vec<&str> = launch
            .args
            .iter()
            .map(|a: &OsString| a.to_str().unwrap())
            .collect();
        let emitted = if args.windows(2).any(|w| w == ["--autocompact", "150000"]) {
            "ClaudeFlag150k"
        } else if args
            .windows(2)
            .any(|w| w == ["-c", "model_auto_compact_token_limit=150000"])
        {
            "CodexConfig150k"
        } else if launch
            .env
            .get(OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE"))
            .and_then(|v| v.to_str())
            == Some("150000")
        {
            "AgyEnv150k"
        } else if launch
            .env
            .get(OsStr::new("ONO_AUTO_COMPACT_TOKENS"))
            .and_then(|v| v.to_str())
            == Some("150000")
        {
            "PiEnv150k"
        } else {
            "EmittedNone"
        };
        let env_stripped = match harness {
            Harness::Agy if emitted == "EmittedNone" => launch
                .env_remove
                .contains(OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE")),
            Harness::Pi if emitted == "EmittedNone" => launch
                .env_remove
                .contains(OsStr::new("ONO_AUTO_COMPACT_TOKENS")),
            _ => true,
        };
        let ideal = early.or(wire);
        let stale_resumed_leak = resumed_role == Some(Role::Orchestrator)
            && ideal != Some(Role::Orchestrator)
            && emitted != "EmittedNone";
        self.view = View {
            emitted,
            env_stripped,
            stale_resumed_leak,
            opened: true,
        };
    }

    fn step(&mut self, action: &str, args: &[serde_json::Value]) -> &'static str {
        match action {
            "Launch::restart_promote" => {
                let h = harness_of(args[0].as_str().unwrap());
                self.open(
                    h,
                    Some(Role::Orchestrator),
                    Some(Role::Worker),
                    Some(Role::Orchestrator),
                );
            }
            "Launch::demote_before_open" => {
                let h = harness_of(args[0].as_str().unwrap());
                self.open(h, Some(Role::Worker), Some(Role::Orchestrator), None);
            }
            "Launch::wake_ended_orchestrator" => {
                let h = harness_of(args[0].as_str().unwrap());
                let wire = role_of(&args[1]);
                self.open(h, None, wire, Some(Role::Orchestrator));
            }
            "Launch::open_fresh" => {
                let h = harness_of(args[0].as_str().unwrap());
                let early = role_of(&args[1]);
                let wire = role_of(&args[2]);
                self.open(h, early, wire, None);
            }
            other => {
                return {
                    eprintln!("unknown action {other}");
                    "refused"
                };
            }
        }
        "took"
    }
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut rig: Option<Rig> = None;
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = serde_json::from_str(&line).expect("valid request");
        match req {
            Request::Reset => {
                let next = Rig::new();
                let reply = Reply {
                    outcome: "took",
                    state: View {
                        emitted: next.view.emitted,
                        env_stripped: next.view.env_stripped,
                        stale_resumed_leak: next.view.stale_resumed_leak,
                        opened: next.view.opened,
                    },
                };
                rig = Some(next);
                writeln!(stdout, "{}", serde_json::to_string(&reply).unwrap())?;
                stdout.flush()?;
            }
            Request::Step { action, args } => {
                let rig = rig.as_mut().expect("reset before step");
                let outcome = rig.step(&action, &args);
                let reply = Reply {
                    outcome,
                    state: View {
                        emitted: rig.view.emitted,
                        env_stripped: rig.view.env_stripped,
                        stale_resumed_leak: rig.view.stale_resumed_leak,
                        opened: rig.view.opened,
                    },
                };
                writeln!(stdout, "{}", serde_json::to_string(&reply).unwrap())?;
                stdout.flush()?;
            }
            Request::Quit => break,
        }
    }
    Ok(())
}
