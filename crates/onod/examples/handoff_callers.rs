//! Real tab roots and descendants, harness messages, session checkpoints,
//! pending opens and writer guard for specs/handoff-callers.spock. Rex is
//! represented by completing the plan. Each step uses a new private log.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/family.rs"]
mod family;

use common::Directory;
use family::{Family, Terminal, hook_of, kin, run_as_kin};
use ono_harnesses::{
    Moment,
    event::Harness,
    handoff::{Call, Note, Tool},
};
use ono_rex::OpenedAs;
use onod::{
    caller::{Caller, Roots},
    delivery::{Conversation, Moved, Place},
    handoff::writer::{self, OpenedBy, Writer},
    log::Log,
    names::Names,
    process::ProcessIdentity,
    requests::{Plan, Requests},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String, args: Vec<String> },
    Quit,
}

#[derive(Serialize)]
struct Answer {
    outcome: &'static str,
    state: State,
}

#[derive(Serialize)]
struct State {
    reply: Reply,
}

#[derive(Serialize)]
enum Reply {
    Denied,
    Here,
    WrongIdentity,
}

struct People {
    root: ProcessIdentity,
    direct: Caller,
    indirect: Caller,
    next: ProcessIdentity,
    other: Caller,
}

impl People {
    fn new(family: &Family) -> io::Result<Self> {
        let process = |name| {
            ProcessIdentity::of(family.pid(name)).ok_or_else(|| io::Error::other("missing process"))
        };
        Ok(Self {
            root: process("tab")?,
            direct: Caller::of(process("server")?),
            indirect: Caller::of(process("tab's hook")?),
            next: process("replacement")?,
            other: Caller::of(process("second")?),
        })
    }
}

struct Case<'a> {
    log: Log,
    dir: Directory,
    people: &'a People,
    roots: Roots,
}

impl<'a> Case<'a> {
    fn new(people: &'a People, harness: Harness, change: &str) -> io::Result<Self> {
        let dir = Directory::create();
        fs::create_dir(dir.0.join("sessions"))?;
        let mut case = Self {
            log: Log::open(dir.0.join("sessions"))?,
            dir,
            people,
            roots: Roots::from([("a".into(), people.root)]),
        };
        case.place("a", harness, change)?;
        Ok(case)
    }

    fn place(&mut self, tab: &str, harness: Harness, change: &str) -> io::Result<()> {
        let place = Place {
            tab: format!("session:home/block:{tab}"),
            cwd: self.dir.0.clone(),
            config_dir: Some(self.dir.0.clone()),
            resumed_from: (change == "MissingFirst").then(|| "missing".into()),
            by_hand: (change == "Unmanaged").then_some(self.people.root),
            effort_only: false,
            report_tool: false,
        };
        self.log
            .place(tab, harness, "boot", place, Names::default(), None)
    }

    fn reopen(mut self) -> io::Result<Self> {
        drop(self.log);
        self.log = Log::open(self.dir.0.join("sessions"))?;
        Ok(self)
    }

    fn hear(
        &mut self,
        harness: Harness,
        event: &str,
        body: Value,
        indirect: bool,
    ) -> io::Result<()> {
        if let Some(note) = Note::parse(harness, event, &serde_json::to_vec(&body)?) {
            let caller = if indirect {
                &self.people.indirect
            } else {
                &self.people.direct
            };
            writer::hear(&mut self.log, &self.roots, caller, note, 10)?;
        }
        Ok(())
    }

    fn call(&mut self, params: Value, who: &Caller, now: u64) -> io::Result<Option<Writer>> {
        let call: Call = serde_json::from_value(params)?;
        let Some(write) = call.write() else {
            return Ok(None);
        };
        Ok(writer::check(&mut self.log, &self.roots, who, write, now)?.ok())
    }

    fn word(&mut self, kind: &str) -> io::Result<()> {
        let mut body = json!({
            "hook_event_name":"PreToolUse", "tool_name":"mcp__ono_handoff__deliver",
            "tool_use_id":"one", "session_id":"blue",
        });
        match kind {
            "Silent" => return Ok(()),
            "Subagent" => body["agent_id"] = json!("child"),
            "Unnamed" => body["session_id"] = Value::Null,
            "Main" | "Indirect" => {}
            _ => return Err(io::Error::other(kind.to_owned())),
        }
        self.hear(Harness::Claude, "PreToolUse", body, kind == "Indirect")
    }

    // An ordinary conversation update must neither vouch nor supply the
    // identity for a call. It also forces a checkpoint before restarting.
    fn ordinary(&mut self) -> io::Result<()> {
        self.log.converse(
            "a",
            Conversation {
                id: "green".into(),
                transcript: None,
            },
            &Moment::Prompt,
            false,
        )
    }

    fn claude(mut self, change: &str) -> io::Result<Option<Writer>> {
        let mut who = &self.people.direct;
        let mut now = 11;
        let mut params = json!({"name":"deliver", "_meta":{"claudecode/toolUseId":"one"}});
        match change {
            "Nothing" => {}
            "Again" => {
                self.call(params.clone(), who, now)?;
                self.word("Main")?;
            }
            "DifferentId" => params["_meta"]["claudecode/toolUseId"] = json!("two"),
            "DifferentTool" => params["name"] = json!("accept"),
            "DifferentTab" => {
                self.place("b", Harness::Claude, "")?;
                self.roots = Roots::from([("b".into(), self.people.root)]);
            }
            "Expires" => now = 30_010,
            "Onod" => {
                self.ordinary()?;
                self = self.reopen()?;
            }
            "Replacement" => {
                self.roots.insert("a".into(), self.people.next);
                who = &self.people.other;
            }
            "End" => self.log.leave("a")?,
            "Unmanaged" | "MissingFirst" | "Pi" => {}
            "Elsewhere" => self.log.goes_on_in("a", self.people.next)?,
            "Copied" => {
                self.ordinary()?;
                self.log.note_move(
                    "a",
                    Moved {
                        from: "green".into(),
                        copy: "red".into(),
                    },
                )?;
            }
            "Below" => who = &self.people.indirect,
            _ => return Err(io::Error::other(change.to_owned())),
        }
        self.call(params, who, now)
    }

    fn start(&mut self, birth: &str) -> io::Result<()> {
        if birth == "Missed" {
            return Ok(());
        }
        let source = if birth == "Forked" { "fork" } else { "startup" };
        let mut body =
            json!({"hook_event_name":"SessionStart","session_id":"blue","source":source});
        if birth == "Child" {
            body["agent_id"] = json!("child");
        }
        self.hear(Harness::Codex, "SessionStart", body, birth == "Grandchild")
    }

    fn prompt(&mut self, thread: &str) -> io::Result<()> {
        let body = json!({"hook_event_name":"UserPromptSubmit","session_id":thread,"prompt":"go"});
        self.hear(Harness::Codex, "UserPromptSubmit", body, false)
    }

    fn successor(mut self, by: OpenedBy, thread: &str) -> io::Result<Self> {
        self.log.leave("a")?;
        let plan = Plan {
            harness: Harness::Codex,
            cwd: self.dir.0.clone(),
            config_dir: self.dir.0.clone(),
            resumed_from: Some("a".into()),
            inherited: writer::inherit(&self.log, by, "a", thread),
            label: None,
            key: "open-b".into(),
            opened_as: OpenedAs::Tab,
            sent_ms: 1,
            instance: "rex".into(),
            effort_only: false,
            start: None,
            report_tool: false,
        };
        Requests::open(&self.dir.0, &self.log)?.start("open", "b", plan)?;
        self = self.reopen()?;
        let requests = Requests::open(&self.dir.0, &self.log)?;
        let plan = requests.plan("open").ok_or(io::ErrorKind::NotFound)?;
        self.log
            .place_planned("b", "boot", "session:home/block:b".into(), plan.clone())?;
        self.roots = Roots::from([("b".into(), self.people.root)]);
        let resume =
            json!({"hook_event_name":"SessionStart","session_id":thread,"source":"resume"});
        self.hear(Harness::Codex, "SessionStart", resume, false)?;
        Ok(self)
    }

    fn codex(mut self, birth: &str, route: &str, mark: &str) -> io::Result<Option<Writer>> {
        self.start(birth)?;
        self.prompt("blue")?;
        match route {
            "Stay" => {}
            "Switch" => self.prompt("green")?,
            "Return" | "Reopen" => {
                self.prompt("green")?;
                if route == "Reopen" {
                    self = self.reopen()?;
                }
                self.prompt("blue")?;
            }
            "Successor" => self = self.successor(OpenedBy::Worker, "blue")?,
            "ByHand" => self = self.successor(OpenedBy::Person, "blue")?,
            "Unrelated" => {
                self.place("b", Harness::Codex, "")?;
                self.roots = Roots::from([("b".into(), self.people.root)]);
                self.prompt("blue")?;
            }
            "OtherOrigin" => {
                self.prompt("green")?;
                self = self.successor(OpenedBy::Worker, "green")?;
                self.prompt("blue")?;
            }
            _ => return Err(io::Error::other(route.to_owned())),
        }
        let mut turn = json!({"thread_id":"blue","thread_source":"user","session_id":"blue"});
        match mark {
            "User" | "Absent" => {}
            "AnotherThread" => turn["thread_id"] = json!("red"),
            "Assistant" => turn["thread_source"] = json!("subagent"),
            "NoSource" => turn = json!({"thread_id":"blue"}),
            "NoThread" => turn = json!({"thread_source":"user","session_id":"blue"}),
            "NotObject" => turn = json!("blue"),
            _ => return Err(io::Error::other(mark.to_owned())),
        }
        let mut params = json!({"name":"deliver"});
        if mark == "Absent" {
            // The arguments are the model's. They cannot supply a missing mark.
            params["arguments"] = json!({"x-codex-turn-metadata":turn});
        } else {
            params["_meta"] = json!({"x-codex-turn-metadata":turn});
        }
        self.call(params, &self.people.direct, 11)
    }
}

fn step(people: &People, action: &str, args: &[String]) -> io::Result<Reply> {
    let mut session = "a";
    let found = match (action.rsplit("::").next(), args) {
        (Some("words"), [before, after]) => {
            let mut case = Case::new(people, Harness::Claude, "")?;
            case.ordinary()?;
            case.word(before)?;
            case.word(after)?;
            case.claude("Nothing")?
        }
        (Some("use_word"), [change]) => {
            let harness = if change == "Pi" {
                Harness::Pi
            } else {
                Harness::Claude
            };
            let mut case = Case::new(people, harness, change)?;
            case.word("Main")?;
            case.claude(change)?
        }
        (Some("codex"), [birth, route]) => {
            if route == "Successor" {
                session = "b";
            }
            Case::new(people, Harness::Codex, "")?.codex(birth, route, "User")?
        }
        (Some("caller"), [mark]) => {
            Case::new(people, Harness::Codex, "")?.codex("Startup", "Stay", mark)?
        }
        _ => return Err(io::Error::other(format!("{action} {args:?}"))),
    };
    if let Some(found) = found {
        Ok(
            if found
                == (Writer {
                    session: session.into(),
                    first: "a".into(),
                    conversation: "blue".into(),
                    tool: Tool::Deliver,
                })
            {
                Reply::Here
            } else {
                Reply::WrongIdentity
            },
        )
    } else {
        Ok(Reply::Denied)
    }
}

fn main() -> io::Result<()> {
    if run_as_kin() {
        return Ok(());
    }
    let dir = Directory::create();
    let server = |name| kin(name, "ono", Terminal::Inherited, vec![]);
    let family = Family::start(
        &dir.0,
        vec![
            kin(
                "tab",
                "claude",
                Terminal::None,
                vec![server("server"), hook_of("tab")],
            ),
            kin(
                "replacement",
                "claude",
                Terminal::None,
                vec![server("second")],
            ),
        ],
        &[],
    );
    let people = People::new(&family)?;
    for line in io::stdin().lock().lines() {
        let reply = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => Reply::Denied,
            Request::Step { action, args } => step(&people, &action, &args)?,
        };
        let answer = Answer {
            outcome: "took",
            state: State { reply },
        };
        println!("{}", serde_json::to_string(&answer)?);
    }
    Ok(())
}
