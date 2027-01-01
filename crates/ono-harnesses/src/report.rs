//! The tool with which an agent reports how its turn went, from `ono mcp report`, and which agents have
//! it (RFD 0013, section 5).
//!
//! An agent that has to ask a person before it may use the tool is worse off than one without
//! it: it would wait at the moment when it is done. So the server and the permission go
//! together everywhere here, and an agent counts as having the tool only with both.
use crate::{
    event::Harness,
    install::{InstallError, parse, read, unexpected},
    trust::{self, object},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    fmt,
    path::{Path, PathBuf},
};

/// Each job has a small server of its own. `ono` is the worker's, which an orchestrator has.
pub const SERVER: &str = "ono_report";
/// How `ono` is told to be that server.
const ARGS: [&str; 2] = ["mcp", "report"];
const CLAUDE_TOOL: &str = "mcp__ono_report__report_status";
const AGY_TOOL: &str = "ono_report/report_status";
/// What `agy` has to allow for it.
const AGY_RULE: &str = "mcp(ono_report/report_status)";
const AGY_SERVERS: &str = ".gemini/config/mcp_config.json";
/// `ono mcp report` with this answers the hook of Claude Code, with `check_caller`.
pub const CHECK_CALLER: &str = "--check-caller";
/// It asks nobody, so only a very busy machine needs a second.
const CHECK_SECONDS: u32 = 10;

/// The exact name of the tool in this harness. An agent that has to guess it gives up.
/// None if `ono` does not give it to this harness.
pub fn tool(harness: Harness) -> Option<&'static str> {
    match harness {
        Harness::Claude => Some(CLAUDE_TOOL),
        Harness::Agy => Some(AGY_TOOL),
        Harness::Codex | Harness::Pi => None,
    }
}

/// Why an agent that is started now would not have the tool.
#[derive(Debug)]
pub enum Lacks {
    /// Codex and Pi, so far.
    NotForThisHarness,
    Server(PathBuf),
    /// Somebody has turned it off.
    ServerIsOff(PathBuf),
    /// It runs something else than this `ono`.
    OtherServer(PathBuf),
    Permission(PathBuf),
    /// `agy` asks about every tool then, whatever its rules allow.
    AsksAlways(PathBuf),
    Unreadable(InstallError),
}

impl fmt::Display for Lacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotForThisHarness => f.write_str("ono does not offer the tool there yet"),
            Self::Server(file) => write!(f, "{} has no server `{SERVER}`", file.display()),
            Self::ServerIsOff(file) => {
                write!(
                    f,
                    "the server `{SERVER}` is turned off in {}",
                    file.display()
                )
            }
            Self::OtherServer(file) => {
                let file = file.display();
                write!(f, "the server `{SERVER}` in {file} does not run this ono")
            }
            Self::Permission(file) => {
                write!(f, "`{AGY_RULE}` is not allowed in {}", file.display())
            }
            Self::AsksAlways(file) => {
                let file = file.display();
                write!(
                    f,
                    "`toolPermission` is `strict` in {file}, so agy would ask"
                )
            }
            Self::Unreadable(error) => error.fmt(f),
        }
    }
}

/// Whether an agent that is started now has the tool, and may use it without a question.
/// Claude Code gets both on its command line. `agy` has to have them in its files, since it
/// takes no server there, and `permissions` there replace the person's own.
pub fn is_ready(harness: Harness, config_dir: &Path, ono: &Path) -> Result<(), Lacks> {
    match harness {
        Harness::Claude => Ok(()),
        Harness::Agy => agy_is_ready(config_dir, ono),
        Harness::Codex | Harness::Pi => Err(Lacks::NotForThisHarness),
    }
}

/// The two arguments of Claude Code: `--mcp-config` and `--settings`. Both add to what the
/// person has.
///
/// Its server cannot tell whether a subagent calls, and `done` of a subagent would count as
/// the worker's. Only a hook is told, so one looks at each call first. If that hook fails,
/// the call is blocked (`onFailure`, since 2.1.295). A subagent that writes the call by hand in
/// a shell gets around this.
pub(crate) fn claude_arguments(ono: &str) -> [(&'static str, String); 2] {
    let servers = json!({"mcpServers": {
        SERVER: server(ono),
        "ono_handoff": {"command": ono, "args": ["mcp", "handoff"]},
    }});
    // One direct child. A shell wrapper loses started_by and cannot vouch.
    let vouch = json!({
        "matcher": "^mcp__ono_handoff__(record|offer|accept|decline|result|close|challenge|answer|deliver)$",
        "hooks": [{
            "type": "command", "command": ono,
            "args": ["hook", "--harness", "claude", "--event", "PreToolUse"],
            "timeout": CHECK_SECONDS, "onFailure": "block",
        }],
    });
    let check = json!({
        "type": "command",
        "command": ono,
        "args": [ARGS[0], ARGS[1], CHECK_CALLER],
        "timeout": CHECK_SECONDS,
        "onFailure": "block",
    });
    let settings = json!({
        "permissions": {"allow": [CLAUDE_TOOL]},
        "hooks": {"PreToolUse": [{"matcher": CLAUDE_TOOL, "hooks": [check]}, vouch]},
    });
    [
        ("--mcp-config", servers.to_string()),
        ("--settings", settings.to_string()),
    ]
}

/// What Claude Code tells a hook before a call of the tool. The rest of it does not matter.
#[derive(Deserialize)]
struct PreToolUse {
    tool_name: String,
    /// Only in a subagent. `agent_type` is there for a main agent too that was started as one.
    agent_id: Option<String>,
}

/// The answer to the hook that `claude_arguments` sets up: a refusal, or None if the main
/// agent calls. An error has to block the call, since nobody knows then who does.
pub fn check_caller(payload: &[u8]) -> Result<Option<String>, String> {
    let call: PreToolUse = serde_json::from_slice(payload).map_err(|e| e.to_string())?;
    if call.tool_name != CLAUDE_TOOL {
        return Err(format!("{} is not the tool for reports", call.tool_name));
    }
    let refusal = json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": "Only the main agent reports. Do not try again: say it in \
            your answer to the agent that started you.",
    }});
    Ok(call.agent_id.map(|_| refusal.to_string()))
}

fn server(ono: &str) -> Value {
    json!({"command": ono, "args": ARGS})
}

/// The files of `agy` with the permission and the server, relative to its `HOME`. In this
/// order for an install: a server without the permission would make `agy` ask.
pub(crate) const AGY_FILES: [&str; 2] = [trust::AGY_SETTINGS, AGY_SERVERS];

fn agy_is_ready(home: &Path, ono: &Path) -> Result<(), Lacks> {
    let load = |file: &Path| {
        read(file)
            .and_then(|text| parse(file, text.as_deref()))
            .map_err(Lacks::Unreadable)
    };
    let file = home.join(AGY_SERVERS);
    let servers = load(&file)?;
    let Some(entry) = servers.get("mcpServers").and_then(|s| s.get(SERVER)) else {
        return Err(Lacks::Server(file));
    };
    if entry.get("disabled") == Some(&Value::Bool(true))
        || entry.get("enabled") == Some(&Value::Bool(false))
    {
        return Err(Lacks::ServerIsOff(file));
    }
    let command = entry.get("command").and_then(Value::as_str);
    if !is_ours(entry) || !command.is_some_and(|command| is_same(Path::new(command), ono)) {
        return Err(Lacks::OtherServer(file));
    }
    let file = home.join(trust::AGY_SETTINGS);
    let settings = load(&file)?;
    if settings.get("toolPermission").and_then(Value::as_str) == Some("strict") {
        return Err(Lacks::AsksAlways(file));
    }
    let permissions = settings.get("permissions");
    let has = |list: &str, is_it: fn(&str) -> bool| {
        let rules = permissions
            .and_then(|p| p.get(list))
            .and_then(Value::as_array);
        let mut rules = rules.into_iter().flatten().filter_map(Value::as_str);
        rules.any(is_it)
    };
    let is_allowed = has("allow", |rule| rule == AGY_RULE);
    if !is_allowed || has("deny", may_be_meant) || has("ask", may_be_meant) {
        return Err(Lacks::Permission(file));
    }
    Ok(())
}

/// Whether a rule against tools can be about this one. In doubt it is.
fn may_be_meant(rule: &str) -> bool {
    let Some(tools) = rule.strip_prefix("mcp") else {
        return rule == "*";
    };
    let tools = tools.trim_start_matches('(');
    // `ono_*` can be meant for it too.
    let is_pattern = |(before, _): (&str, &str)| SERVER.starts_with(before);
    tools.is_empty() || tools.starts_with(SERVER) || tools.split_once('*').is_some_and(is_pattern)
}

/// One of them can be a link to the other.
fn is_same(one: &Path, other: &Path) -> bool {
    one == other
        || matches!((one.canonicalize(), other.canonicalize()), (Ok(one), Ok(other)) if one == other)
}

/// An entry that an `ono` wrote, of any version and in any place.
fn is_ours(entry: &Value) -> bool {
    let command = entry.get("command").and_then(Value::as_str);
    let name = command.and_then(|command| Path::new(command).file_name());
    name.is_some_and(|name| name == "ono") && entry.get("args") == Some(&json!(ARGS))
}

/// Adds or removes ono's own entry in one of `AGY_FILES`, and nothing else.
pub(crate) fn edit_agy(
    relative: &str,
    path: &Path,
    root: &mut Map<String, Value>,
    ono: &str,
    enabled: bool,
) -> Result<(), InstallError> {
    if relative == AGY_SERVERS {
        edit_servers(path, root, ono, enabled)
    } else {
        edit_rules(path, root, enabled)
    }
}

fn edit_servers(
    path: &Path,
    root: &mut Map<String, Value>,
    ono: &str,
    enabled: bool,
) -> Result<(), InstallError> {
    if !enabled && !root.contains_key("mcpServers") {
        return Ok(());
    }
    let servers = object(path, root, "mcpServers")?;
    let existing = servers.get_mut(SERVER);
    if existing.as_ref().is_some_and(|entry| !is_ours(entry)) {
        return Err(InstallError::NotOurs(path.to_owned()));
    }
    if !enabled {
        servers.shift_remove(SERVER);
    } else if let Some(existing) = existing {
        // The rest is the person's, who may have turned it off.
        existing["command"] = ono.into();
    } else {
        servers.insert(SERVER.into(), server(ono));
    }
    Ok(())
}

fn edit_rules(
    path: &Path,
    root: &mut Map<String, Value>,
    enabled: bool,
) -> Result<(), InstallError> {
    if !enabled
        && root
            .get("permissions")
            .is_none_or(|p| p.get("allow").is_none())
    {
        return Ok(());
    }
    let allow = object(path, root, "permissions")?
        .entry("allow")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| unexpected(path, "`permissions.allow` is not a list"))?;
    if !enabled {
        allow.retain(|rule| rule != AGY_RULE);
    } else if !allow.iter().any(|rule| rule == AGY_RULE) {
        allow.push(AGY_RULE.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_vouch_hook_covers_handoff_writes_and_excludes_change_role() {
        let [(_, mcp_config), (_, settings)] = claude_arguments("/usr/local/bin/ono");
        let mcp_config: Value = serde_json::from_str(&mcp_config).unwrap();
        assert_eq!(
            mcp_config["mcpServers"]["ono_handoff"],
            json!({"command": "/usr/local/bin/ono", "args": ["mcp", "handoff"]})
        );

        let settings: Value = serde_json::from_str(&settings).unwrap();
        let hooks = settings["hooks"]["PreToolUse"].as_array().unwrap();
        let vouch = hooks
            .iter()
            .find(|entry| entry["matcher"].as_str() != Some(CLAUDE_TOOL))
            .expect("vouch PreToolUse hook entry");
        let matcher = vouch["matcher"].as_str().unwrap();
        let listed = matcher
            .strip_prefix("^mcp__ono_handoff__(")
            .and_then(|s| s.strip_suffix(")$"))
            .expect("anchored ono_handoff write matcher");
        let tools: Vec<_> = listed.split('|').collect();
        for write in [
            "record",
            "offer",
            "accept",
            "decline",
            "result",
            "close",
            "challenge",
            "answer",
            "deliver",
        ] {
            assert!(tools.contains(&write), "missing vouch tool {write}");
        }
        assert!(
            !tools.contains(&"change_role"),
            "vouch hook must leave change_role out: {matcher}"
        );
        assert_eq!(
            vouch["hooks"][0]["args"],
            json!(["hook", "--harness", "claude", "--event", "PreToolUse"])
        );
        assert_eq!(vouch["hooks"][0]["onFailure"], "block");
    }
}
