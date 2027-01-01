//! Spock drives one real log. The harness changes files, holds an answer or loses it.
//! The assignment owed to the next prompt is read from Session::context.
#[path = "../tests/common/mod.rs"]
mod common;
use common::{Directory, Host};
use ono_harnesses::{
    Agy, HarnessAdapter, Moment, assignment_text,
    event::{Assignment, Harness, Role},
};
use onod::delivery::{Conversation, Injection, Sighting};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{self, BufRead, Write},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}

struct Branch {
    host: Host,
    path: PathBuf,
    held: bool,
    pending: Option<Injection>,
    stale: bool,
}

fn assignment() -> Assignment {
    Assignment {
        role: Role::Worker,
        project_id: None,
        project_name: None,
        instructions: "Run the checks".into(),
        revision: 1,
    }
}

impl Branch {
    fn new() -> io::Result<Self> {
        let mut host = Host::new(Harness::Codex);
        host.log.assign("s", assignment())?;
        let path = host.dir.0.join("first.jsonl");
        fs::write(&path, "{}\n")?;
        let mut branch = Self {
            host,
            path,
            held: false,
            pending: None,
            stale: false,
        };
        branch.observe(Moment::Other)?;
        Ok(branch)
    }

    fn observe(&mut self, moment: Moment) -> io::Result<()> {
        let conversation = Conversation {
            id: "same".into(),
            transcript: Some(self.path.clone()),
        };
        let at = Sighting::new(Harness::Codex, &conversation, &moment, None);
        self.host.log.see("s", at.as_ref())?;
        self.host.log.converse("s", conversation, &moment, false)
    }

    fn append(&mut self) -> io::Result<()> {
        OpenOptions::new()
            .append(true)
            .open(&self.path)?
            .write_all(b"{}\n")?;
        self.observe(Moment::Other)
    }

    fn step(&mut self, action: &str) -> io::Result<bool> {
        match action {
            "Branch::prompt" if self.pending.is_none() => {
                self.observe(Moment::Prompt)?;
                let session = self.host.s();
                self.pending = session
                    .context(&Moment::Prompt, false)
                    .map(|a| session.injection(a));
                self.stale = false;
            }
            "Branch::answer" | "Branch::lose_answer" => {
                let Some(answer) = self.pending.take() else {
                    return Ok(false);
                };
                if action == "Branch::answer" {
                    self.host.log.injected(&answer)?;
                    self.held |= !self.stale;
                }
            }
            "Branch::append" => self.append()?,
            "Branch::new_file" | "Branch::replaced" | "Branch::shortened" => {
                match action {
                    "Branch::new_file" => {
                        let name = if self.path.ends_with("first.jsonl") {
                            "next.jsonl"
                        } else {
                            "first.jsonl"
                        };
                        self.path.set_file_name(name);
                        fs::write(&self.path, "{}\n")?;
                    }
                    "Branch::replaced" => {
                        let new = self.path.with_extension("new");
                        fs::copy(&self.path, &new)?;
                        fs::rename(new, &self.path)?;
                    }
                    _ => {
                        self.append()?;
                        fs::write(&self.path, "")?;
                    }
                }
                self.held = false;
                self.stale = true;
                self.observe(Moment::Other)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

// Replay the adapter model against a single growing agy transcript. A rewind
// reuses the steps from zero. An unanswered hook writes no system message.
fn agy_steps() -> io::Result<()> {
    let dir = Directory::create();
    let path = dir.0.join("transcript_full.jsonl");
    let agy = Agy::default();
    let mut steps = 0;
    let mut held = false;
    let mut asked = false;
    for line in io::stdin().lock().lines() {
        match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                fs::write(&path, "")?;
                steps = 0;
                held = false;
                asked = false;
            }
            Request::Step { action } if action == "Adapter::rewind" => {
                steps = 0;
                held = false;
            }
            Request::Step { action } => {
                let mut file = OpenOptions::new().append(true).open(&path)?;
                let user = json!({"step_index":steps, "type":"USER_INPUT", "content":"try again"});
                writeln!(file, "{user}")?;
                steps += 1;
                let payload = json!({
                    "hookEventName":"PreInvocation", "conversationId":"c", "rootConversationId":"c",
                    "transcriptPath":path, "invocationNum":0, "initialNumSteps":steps,
                    "lastUserInput":"try again",
                });
                let hook = agy
                    .parse_hook("PreInvocation", payload.to_string().as_bytes())
                    .map_err(io::Error::other)?;
                asked = agy.moment(&hook) == Moment::Start;
                if asked && action == "Adapter::prompt" {
                    let text = assignment_text(&assignment(), None);
                    let message = format!(
                        "<SYSTEM_MESSAGE>\nThe following system message was injected by a PreInvocation hook:\n{text}\n</SYSTEM_MESSAGE>"
                    );
                    let system =
                        json!({"step_index":steps, "type":"SYSTEM_MESSAGE", "content":message});
                    writeln!(file, "{system}")?;
                    steps += 1;
                    held = true;
                }
            }
        }
        let state = json!({"held":held, "needs":!held, "asked":asked});
        println!("{}", json!({"outcome":"took", "state":state}));
    }
    Ok(())
}

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("agy") {
        return agy_steps();
    }
    let mut branch = Branch::new()?;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                branch = Branch::new()?;
                true
            }
            Request::Step { action } if action == "Branch::restart" && branch.pending.is_none() => {
                branch.host = branch.host.reopen();
                true
            }
            Request::Step { action } => branch.step(&action)?,
        };
        let pending = match (&branch.pending, branch.stale) {
            (None, _) => 0,
            (Some(_), false) => 1,
            (Some(_), true) => 2,
        };
        let due = branch.host.s().context(&Moment::Prompt, false).is_some();
        let outcome = if took { "took" } else { "refused" };
        println!(
            "{}",
            json!({"outcome": outcome, "state": {"held": branch.held, "due": due, "pending": pending}})
        );
    }
    Ok(())
}
