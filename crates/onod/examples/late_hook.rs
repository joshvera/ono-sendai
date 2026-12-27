//! One hook for `drive/late-hook.spock`. Its process, its connection and the log are real, and
//! the driver does with them what the daemon and `Engine::late_hook` do.
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use ono_harnesses::event::Harness;
use ono_rex::{RecordId, Status};
use onod::{
    caller::{self, Caller, Roots},
    delivery::{Receipt, Slot},
    ipc::{self, LastWord, Patience, Receiver},
    process::ProcessIdentity,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader},
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
};

/// A shell stands in for the root of the tab, and what it runs for `ono hook`.
struct Hook {
    tab: Child,
    root: ProcessIdentity,
    caller: Caller,
    /// None once it has ended.
    client: Option<UnixStream>,
    server: UnixStream,
    ours: bool,
    over: u8,
    gave_up: bool,
}
impl Hook {
    fn start(ours: bool) -> io::Result<Self> {
        let mut tab = Command::new("/bin/sh")
            .args(["-c", "/bin/sleep 60 & echo $!; wait"])
            .stdout(Stdio::piped())
            // It would report that the hook was killed.
            .stderr(Stdio::null())
            .spawn()?;
        let mut pid = String::new();
        BufReader::new(tab.stdout.take().expect("its output")).read_line(&mut pid)?;
        let own = ProcessIdentity::of(pid.trim().parse().expect("a pid")).expect("the hook");
        let (client, server) = UnixStream::pair()?;
        Ok(Self {
            root: ProcessIdentity::of(tab.id()).expect("the tab"),
            caller: Caller::of(own),
            tab,
            client: Some(client),
            server,
            ours,
            over: 0,
            gave_up: false,
        })
    }
    fn end(&mut self) {
        self.client = None;
        if let Some(pid) = self.caller.pid().and_then(|pid| i32::try_from(pid).ok()) {
            // SAFETY: signals the process this driver started. The shell reaps it only once.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        // The shell has nothing more to wait for.
        self.tab.wait().expect("the tab ends");
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        if self.client.is_some() {
            self.end();
        }
    }
}

struct Driver {
    host: Host,
    hook: Option<Hook>,
}

#[derive(Serialize)]
struct View {
    slot: u8,
    taken: bool,
    hook: u8,
    ours: bool,
    over: u8,
}

impl Driver {
    fn new() -> Self {
        let mut host = Host::new(Harness::Claude);
        host.report(Status::Idle);
        host.tab.swallows = true;
        host.send("a");
        host.tab.blind = true;
        Self { host, hook: None }
    }
    fn view(&self) -> View {
        let s = self.host.s();
        let hook = self.hook.as_ref();
        View {
            slot: match s.slot() {
                Slot::Free => 0,
                Slot::Typing { .. } => 1,
                Slot::Submitted { .. } => 2,
                Slot::Unconfirmed(_) | Slot::Dirty(_) => 3,
            },
            taken: s
                .receipt(&key())
                .is_some_and(|r| matches!(r, Receipt::Taken | Receipt::Confirmed { .. })),
            hook: hook.map_or(0, |hook| match (&hook.client, hook.gave_up) {
                (Some(_), _) => 1,
                (None, true) => 2,
                (None, false) => 3,
            }),
            ours: hook.is_some_and(|hook| hook.ours),
            over: hook.map_or(0, |hook| hook.over),
        }
    }
    fn hear(&mut self, hook: &Hook) {
        let h = &mut self.host;
        let roots = Roots::from([("s".to_owned(), hook.root)]);
        let Ok(id) = caller::session_of(&hook.caller, &roots) else {
            return;
        };
        let text = if hook.ours {
            typed_text("a")
        } else {
            "a person's".into()
        };
        match Receiver::new(&hook.server).patience() {
            Patience::Waits => {
                h.hook(&text);
            }
            Patience::GaveUp { at } => {
                let log = &mut h.log;
                log.late_prompt(id, &text, at, &mut h.tab, &h.time).unwrap();
            }
            Patience::Gone => {}
        }
    }
    /// Whether the action was possible.
    fn act(&mut self, action: &str) -> io::Result<bool> {
        let View { slot, hook, .. } = self.view();
        match (action, &mut self.hook) {
            ("hook_comes", None) if matches!(slot, 1 | 3) => self.hook = Some(Hook::start(true)?),
            ("a_persons_hook_comes", None) if slot == 3 => self.hook = Some(Hook::start(false)?),
            ("onod_gives_up", _) if slot == 1 => self.host.seconds(20),
            ("hook_gives_up", Some(client)) if hook == 1 => {
                let at = self.host.s().records()[&RecordId::Main].updated_at;
                if let Some(stream) = &client.client {
                    ipc::send(stream, &LastWord::GaveUp { at })?;
                }
                client.gave_up = true;
                client.end();
            }
            ("hook_is_killed", Some(client)) if hook == 1 => client.end(),
            ("something_is_done", Some(client)) if slot == 3 => {
                client.over = if hook == 1 { 1 } else { 2 };
                self.host.report(Status::Done);
            }
            ("onod_hears", Some(client)) if client.ours || hook != 1 => {
                if let Some(hook) = self.hook.take() {
                    self.hear(&hook);
                }
            }
            ("turn_starts", _) if slot == 2 => self.host.report(Status::Working),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}
#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut driver = Driver::new();
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                driver = Driver::new();
                true
            }
            Request::Step { action } => {
                driver.act(action.strip_prefix("Late::").unwrap_or(&action))?
            }
        };
        let reply = Reply {
            outcome: if took { "took" } else { "refused" },
            state: driver.view(),
        };
        println!("{}", serde_json::to_string(&reply)?);
    }
    Ok(())
}
