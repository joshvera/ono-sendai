//! Drive the real IPC dispatcher. The two external peers are the test Rex
//! tab and a WebSocket worker which can withhold hello and refuse a write.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/machine.rs"]
mod machine;
#[path = "../tests/common/records.rs"]
mod records;
#[path = "../tests/common/rex_server.rs"]
mod rex_server;
#[path = "../tests/common/served.rs"]
mod served;

use ono_handoff::{git::ref_of, names::ProjectId, record::Contents};
use ono_harnesses::{
    event::{Assignment, Harness, Role},
    handoff::{Sign, Tool, Write},
    inbox::{InboxAnswer, InboxQuery},
};
use onod::{
    caller::Caller,
    handoff::{adapter::Limits, records::Proposal},
    ipc::{OpenTab, Placement, Request, Response},
    process::ProcessIdentity,
};
use records::{PROJECT, offer, task, text};
use serde_json::{Value, json};
use served::Served;
use std::{
    io::{self, BufRead},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{Error, Message};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn parent() -> ProcessIdentity {
    ProcessIdentity::of(std::os::unix::process::parent_id()).unwrap()
}
fn id(project: &str) -> ProjectId {
    project.try_into().unwrap()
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
fn sign(tool: Tool) -> Write {
    Write {
        tool,
        sign: Sign::Claude {
            tool_use_id: format!("rain-{tool:?}"),
        },
    }
}
fn request(tool: Tool) -> Request {
    Request::Record {
        sign: sign(tool),
        proposal: Box::new(Proposal {
            task: task(&id(PROJECT)).scope,
            operation: "write-rain".try_into().unwrap(),
            expected: None,
            next: Contents {
                owner: "eng".to_string().try_into().unwrap(),
                decision: text("notes", offer(1)),
                acceptance: text("criteria", offer(2)),
                evidence: vec![],
                starts: vec![],
            },
        }),
    }
}

struct Connection {
    served: Served,
    pending: Option<mpsc::Receiver<Response>>,
    heads: u32,
    commits: u32,
    launch: bool,
}
impl Connection {
    fn new(features: Option<&[&str]>, limits: Limits) -> Result<Self> {
        let served = Served::connect(features, limits);
        served
            ._repository
            .git(&["update-ref", "-d", &ref_of(&task(&id(PROJECT)))]);
        served
            .socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(25)))?;
        Ok(Self {
            served,
            pending: None,
            heads: 0,
            commits: 0,
            launch: false,
        })
    }

    fn vouch(&self, tool: Tool) -> Result<()> {
        let name = if tool == Tool::Record {
            "record"
        } else {
            "offer"
        };
        let payload = json!({
            "hook_event_name":"PreToolUse",
            "tool_name":format!("mcp__ono_handoff__{name}"),
            "session_id":"pilot",
            "tool_use_id":format!("rain-{tool:?}")
        });
        let result = self
            .served
            .ask(Request::Hook {
                harness: Harness::Claude,
                event: "PreToolUse".into(),
                payload: payload.to_string(),
            })
            .join()
            .map_err(|_| "hook")?;
        if !matches!(result, Response::Hook { .. }) {
            return Err(format!("{result:?}").into());
        }
        Ok(())
    }

    fn call(&mut self, request: Request) -> Result<&'static str> {
        self.answer(request, false)
    }

    fn answer(&mut self, request: Request, lose_commit: bool) -> Result<&'static str> {
        let reply = self.served.ask(request);
        let deadline = Instant::now() + machine::LIMIT;
        while !reply.is_finished() {
            if Instant::now() >= deadline {
                return Err("daemon did not answer".into());
            }
            let message = match onod::worker::read_message(|| self.served.socket.read()) {
                Ok(Message::Text(value)) => value,
                Ok(_) => continue,
                Err(Error::Io(e))
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let wire: Value = serde_json::from_str(&message)?;
            if wire["type"] != "inbox" {
                continue;
            }
            if wire["session"] != "s" || wire["project"] != PROJECT {
                return Err("wrong caller".into());
            }
            let query: InboxQuery = serde_json::from_value(wire["query"].clone())?;
            let answer = match query {
                InboxQuery::Heads { .. } => {
                    self.heads += 1;
                    InboxAnswer::Heads {
                        session: "pilot".into(),
                        heads: vec![],
                    }
                }
                InboxQuery::Record { .. } => {
                    self.commits += 1;
                    if lose_commit {
                        // Longer than the whole call, shorter than a fresh 10s RPC.
                        let answer = receive(reply);
                        return match answer.recv_timeout(Duration::from_secs(7)) {
                            Ok(response) => Ok(seen(response)),
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                self.served.socket.close(None)?;
                                answer.recv_timeout(machine::LIMIT)?;
                                Ok("Waiting")
                            }
                            Err(e) => Err(e.into()),
                        };
                    }
                    InboxAnswer::Refused {
                        reason: "role transferred".into(),
                    }
                }
                _ => return Err("unexpected question".into()),
            };
            let answer = json!({"type":"inbox_result","request":wire["request"],"answer":answer});
            self.served.socket.send(Message::text(answer.to_string()))?;
        }
        Ok(seen(reply.join().map_err(|_| "call")?))
    }

    fn launch_codex(&self) -> Result<bool> {
        let machine = &self.served.machine;
        let open = OpenTab {
            harness: Harness::Codex,
            cwd: machine.dir.0.clone(),
            config_dir: machine.dir.0.clone(),
            placement: Placement::Group("cloud".into()),
            prompt: None,
            model: None,
            effort: None,
            resumed_from: None,
            label: None,
            role: Some(Role::Worker),
            program: None,
            env: Default::default(),
        };
        let (launch, _) = machine
            .daemon
            .as_ref()
            .ok_or("daemon")?
            .with(|e| e.opening_launch("next", &open))??;
        let args = launch
            .args
            .iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>();
        Ok(args.iter().any(|a| a == "--no-daemon")
            && args.iter().any(|a| {
                a.contains("mcp_servers.ono_handoff=")
                    && a.contains("ONO_SOCKET")
                    && a.contains("handoff")
                    && a.contains(machine.dir.0.join("ono").to_str().unwrap())
            })
            && !args.iter().any(|a| a.contains("mcp_servers.ono_report")))
    }
    fn step(&mut self, action: &str) -> Result<&'static str> {
        match action {
            "start_record" => {
                self.vouch(Tool::Record)?;
                let handle = self.served.ask(request(Tool::Record));
                let receive = receive(handle);
                match receive.recv_timeout(Duration::from_millis(250)) {
                    Ok(reply) => Ok(seen(reply)),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        self.pending = Some(receive);
                        Ok("Waiting")
                    }
                    Err(e) => Err(e.into()),
                }
            }
            "legacy_hello" => {
                let hello = json!({"type":"hello","features":["adopt","inbox"],"adopted":[]});
                self.served.socket.send(Message::text(hello.to_string()))?;
                Ok(seen(
                    self.pending
                        .take()
                        .ok_or("missing call")?
                        .recv_timeout(machine::LIMIT)?,
                ))
            }
            "take_unused" => {
                let me = Caller::of(ProcessIdentity::of(std::process::id()).ok_or("process")?);
                let writer = self
                    .served
                    .machine
                    .daemon
                    .as_ref()
                    .ok_or("daemon")?
                    .with(|e| e.writer(&me, sign(Tool::Record)))?;
                Ok(if writer.is_ok() { "Unused" } else { "NoSign" })
            }
            "look" => self.call(Request::HandoffStatus {
                task: task(&id(PROJECT)).scope,
                wakes: vec![],
            }),
            "list" => self.call(Request::HandoffPending { wakes: vec![] }),
            "upgrade" => {
                *self = Self::new(Some(&["adopt", "inbox", "records"]), Limits::USUAL)?;
                Ok("Quiet")
            }
            "remove_project" | "restore_project" => {
                let out = action == "remove_project";
                if out {
                    self.vouch(Tool::Record)?;
                }
                self.served
                    .machine
                    .daemon
                    .as_ref()
                    .ok_or("daemon")?
                    .with(|e| {
                        e.assign(
                            "s",
                            Assignment {
                                revision: if out { 2 } else { 3 },
                                ..assigned((!out).then_some(PROJECT))
                            },
                        )
                    })?;
                Ok("Quiet")
            }
            "submit" => self.call(request(Tool::Record)),
            "wrong_tool" => {
                self.vouch(Tool::Offer)?;
                self.call(request(Tool::Offer))
            }
            "launch_codex" => {
                self.launch = self.launch_codex()?;
                Ok("Quiet")
            }
            "lose_commit_reply" => {
                *self = Self::new(
                    Some(&["adopt", "inbox", "records"]),
                    Limits {
                        with_ono: Duration::from_secs(4),
                        ..Limits::USUAL
                    },
                )?;
                self.vouch(Tool::Record)?;
                self.answer(request(Tool::Record), true)
            }
            "expire" => {
                *self = Self::new(
                    None,
                    Limits {
                        with_ono: Duration::ZERO,
                        ..Limits::USUAL
                    },
                )?;
                self.vouch(Tool::Record)?;
                let reply = receive(self.served.ask(request(Tool::Record)));
                match reply.recv_timeout(Duration::from_secs(1)) {
                    Ok(answer) => Ok(seen(answer)),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        // Release a caller still waiting for hello, even on the broken build.
                        let hello =
                            json!({"type":"hello","features":["adopt","inbox"],"adopted":[]});
                        self.served.socket.send(Message::text(hello.to_string()))?;
                        reply.recv_timeout(machine::LIMIT)?;
                        Ok("Waiting")
                    }
                    Err(e) => Err(e.into()),
                }
            }
            _ => Err(action.to_string().into()),
        }
    }
}

fn receive(handle: JoinHandle<Response>) -> mpsc::Receiver<Response> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        if let Ok(answer) = handle.join() {
            let _ = tx.send(answer);
        }
    });
    rx
}
fn seen(reply: Response) -> &'static str {
    match reply {
        Response::HandoffStatus { status } => {
            if status.verified {
                "Verified"
            } else {
                "Local"
            }
        }
        Response::HandoffPending { pending } => {
            if pending.verified {
                "Verified"
            } else {
                "Local"
            }
        }
        Response::Error { message } if message.contains("Commit uncertain") => "Uncertain",
        Response::Error { message } if message.contains("record support") => "Unsupported",
        Response::Error { message } if message.contains("no project") => "Outside",
        Response::Error { message } if message.contains("did not vouch") => "NoSign",
        Response::Error { message } if message.contains("sign does not match") => "Mismatch",
        Response::Error { message } if message.contains("finished connecting") => "Expired",
        Response::Error { message } if message == "role transferred" => "WorkerRefused",
        other => {
            eprintln!("unexpected response {other:?}");
            "Quiet"
        }
    }
}

fn main() -> Result<()> {
    let mut current = None;
    let mut phase = 0;
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        match input["op"].as_str() {
            Some("quit") => break,
            Some("reset") => {
                phase = 0;
                current = Some(Connection::new(None, Limits::USUAL)?);
            }
            _ => {}
        }
        let c = current.as_mut().ok_or("no connection")?;
        let result = match input["action"].as_str() {
            Some(name) => {
                phase += 1;
                c.step(name.rsplit("::").next().ok_or("action")?)?
            }
            None => "Quiet",
        };
        println!(
            "{}",
            json!({"outcome":"took","state":{"phase":phase,"heads":c.heads,"commits":c.commits,"codex":c.launch,"result":result}})
        );
    }
    Ok(())
}
