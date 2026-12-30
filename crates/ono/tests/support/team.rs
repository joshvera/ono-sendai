//! A rig, the worker that it is linked to, and a project there.
use super::{Rig, cloud::Cloud, until};
use ono_harnesses::event::{Harness, Role};
use serde_json::{Value, json};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

pub const PATIENCE: Duration = Duration::from_secs(40);
/// ono-worker lets a plain completion wait for others for a minute before it wakes anyone (RFD 0004).
pub const SIGNAL_PATIENCE: Duration = Duration::from_secs(60).saturating_add(PATIENCE);

pub struct Team {
    // The daemon ends first, then the worker.
    pub rig: Rig,
    pub cloud: Cloud,
    pub project: String,
}

/// An agent's name in Rex and onod is the second half of the one in MCP.
pub fn session(agent: &str) -> &str {
    agent.strip_prefix("mac:").unwrap()
}

pub fn wire_name(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "claude-code",
        other => super::name(other),
    }
}

impl Team {
    pub fn new() -> Self {
        Self::of(Rig::scripted())
    }
    pub fn of(rig: Rig) -> Self {
        let cloud = Cloud::linked_to(&rig);
        let project = json!({"name": "Ono", "instructions": "Keep builds green."});
        let made = cloud.tool("projects_create", &project);
        let project = made["project"]["id"].as_str().unwrap().to_owned();
        Self {
            rig,
            cloud,
            project,
        }
    }

    pub fn plan(&self, name: &str) -> Value {
        let work = self.rig.file("");
        json!({
            "idempotencyKey": format!("create-{name}"), "harness": wire_name(self.rig.harness()), "name": name,
            "workspace": format!("file://mac{}", work.display()), "projectId": self.project,
        })
    }
    /// The agent's ID, once it can take a prompt.
    pub fn open(&self, name: &str) -> String {
        let made = self.cloud.tool("agents_create", &self.plan(name));
        let agent = made["agent"]["id"].as_str().unwrap().to_owned();
        self.until_status(&agent, "idle");
        agent
    }
    pub fn orchestrator(&self) -> String {
        let agent = self.open("boss");
        let role = json!({"projectId": self.project, "session": agent});
        self.cloud.tool("projects_orchestrate", &role);
        // onod hears of the role after the worker has given it.
        until("onod to have the role", PATIENCE, || {
            let has_role = self.rig.session(session(&agent), |s| {
                s.assignment().is_some_and(|a| a.role == Role::Orchestrator)
            });
            has_role.then_some(())
        });
        agent
    }

    pub fn until_status(&self, agent: &str, status: &str) {
        until(&format!("{agent} to be {status}"), PATIENCE, || {
            let found = self.cloud.tool("agents_get", &json!({"agentId": agent}));
            (found["agent"]["status"] == status).then_some(())
        });
    }
    pub fn prompt(&self, agent: &str, request: &str, text: &str) {
        let args =
            json!({"agentId": agent, "requestId": format!("prompt-{request}"), "text": text});
        self.cloud.tool("agents_prompt", &args);
    }
    pub fn submission(&self, agent: &str, request: &str) -> Value {
        let args = json!({"agentId": agent, "submissionId": format!("prompt-{request}")});
        self.cloud.tool("agents_submission", &args)["submission"].clone()
    }
    pub fn until_state(&self, agent: &str, request: &str, state: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let found = self.submission(agent, request);
            if found["state"] == state {
                return;
            }
            let is_over = matches!(found["state"].as_str(), Some("completed" | "failed"));
            assert!(
                !is_over && Instant::now() < deadline,
                "{request} is not {state}: {found}\n{}",
                self.rig.explain(session(agent))
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The prompts that agents were given with this in them.
    pub fn given(&self, text: &str) -> usize {
        let log = fs::read_to_string(self.rig.file("agent.jsonl")).unwrap_or_default();
        log.lines().filter(|line| line.contains(text)).count()
    }
    pub fn until_given(&self, text: &str) {
        until(text, PATIENCE, || (self.given(text) > 0).then_some(()));
    }
    /// The turns that signals have called completed, each as often as it was told. One signal can name several.
    pub fn told_turns(&self) -> Vec<String> {
        let log = fs::read_to_string(self.rig.file("agent.jsonl")).unwrap_or_default();
        let entries = log
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        let prompts = entries.filter_map(|entry| entry["prompt"].as_str().map(str::to_owned));
        prompts
            .filter(|prompt| prompt.contains("[Supervision: completed]"))
            .flat_map(|prompt| {
                let named = prompt.lines().filter_map(|line| {
                    let turns = line.strip_prefix("turn ").or(line.strip_prefix("turns "))?;
                    Some(turns.split_once(" completed")?.0)
                });
                let turns = named.flat_map(|turns| turns.split(", "));
                turns.map(str::to_owned).collect::<Vec<_>>()
            })
            .collect()
    }
    pub fn until_told(&self, turns: usize) {
        until(
            &format!("{turns} turns to be told"),
            SIGNAL_PATIENCE,
            || (self.told_turns().len() >= turns).then_some(()),
        );
    }
    /// No signal is on its way to the role. A completion that gathers would be, for up to a minute.
    pub fn until_nothing_waits(&self) {
        until(
            "nothing to wait for the role",
            Duration::from_secs(10),
            || {
                let view = self.cloud.view();
                let projects = view["projects"].as_array().unwrap();
                let project = projects.iter().find(|p| p["id"] == *self.project).unwrap();
                (project["waiting"] == 0).then_some(())
            },
        );
    }
    /// The worker has acknowledged everything, so onod's log has nothing left.
    pub fn until_acknowledged(&self) {
        until("every event to be acknowledged", PATIENCE, || {
            let left = |e: &mut onod::engine::Engine| {
                let sent = e.log().sessions().filter(|s| s.is_managed());
                Ok(sent.map(|s| s.events().len()).sum::<usize>())
            };
            (self.rig.with(left) == 0).then_some(())
        });
    }
    pub fn finish(&self) {
        fs::write(self.rig.file("finish"), "").unwrap();
    }
}
