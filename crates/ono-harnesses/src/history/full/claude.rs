//! Claude Code, 2.1.358 and before.
use crate::history::{
    full::{About, Digest, Out, Source, What, all_said, id, name, said, stacked},
    record::{blocks, is, text, unpasted},
};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Claude {
    /// The tool of each call, by the call's ID.
    tools: HashMap<String, String>,
    digest: Digest,
    /// Where each entry of the conversation is, by its `uuid`.
    entries: HashMap<u64, u64>,
    /// The first entry, and the last one that is a prompt or an answer.
    first: Option<u64>,
    last_said: Option<u64>,
}

/// Lines about the session, and copies of what other lines have.
const QUIET: [&str; 31] = [
    "agent-name",
    "ai-title",
    // What went to the model: the other lines, once more.
    "api-request",
    "api-request-blob",
    "api-request-route",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "bridge-session",
    // The call itself follows.
    "call-started",
    "continued-in",
    "cost-state",
    "custom-title",
    "data-flow-incomplete",
    "data-flow-records",
    "declined-call",
    "denial-counts",
    "derived-from",
    "file-history-delta",
    "file-history-snapshot",
    "frame-link",
    "last-prompt",
    "mode",
    "permission-mode",
    "pr-link",
    // What was queued comes as a prompt or an attachment when it is taken.
    "queue-operation",
    "relocated",
    "repl-mode",
    "session-owner",
    "tools-used",
];

/// Attachments without a text for the model.
const QUIET_ATTACHMENTS: [&str; 11] = [
    "async_hook_response",
    "auto_mode",
    "command_permissions",
    "credential_org",
    "deferred_tools_record",
    "goal_status",
    "hook_cancelled",
    "hook_success",
    "session_context",
    "session_cron_carry",
    "thinking_drop",
];

/// How texts begin that Claude Code writes itself, whoever they seem to come from.
const NOTICES: [&str; 6] = [
    "<task-notification",
    "<system-reminder",
    "<event ",
    "<local-command-",
    "<bash-std",
    "[SYSTEM NOTIFICATION",
];

/// A subagent's file is in the directory of the session. Other files there are none.
pub(super) fn about(path: &Path) -> Option<About> {
    let one_word = |text: &str| id(text).filter(|id| !id.contains('.'));
    let stem = name(Some(path))?.strip_suffix(".jsonl")?;
    let folder = path.parent();
    let above = folder.and_then(Path::parent);
    if name(folder) == Some("subagents") {
        let session = one_word(name(above)?)?;
        let agent = one_word(stem.strip_prefix("agent-")?)?;
        return Some(About {
            parent: Some(session.clone()),
            ..About::of(format!("{session}.{agent}"))
        });
    }
    if name(above) == Some("subagents") {
        return None;
    }
    Some(About::of(one_word(stem)?))
}

impl Claude {
    pub fn read(&mut self, line: &Value, about: &mut Option<About>, out: &mut Out) {
        out.at(line, "timestamp", about);
        if let Some(about) = about {
            let some = |name| text(line, name).filter(|text| !text.is_empty());
            about.folder = about.folder.take().or_else(|| some("cwd").map(Into::into));
            let branch = || some("gitBranch").map(str::to_owned);
            about.branch = about.branch.take().or_else(branch);
        }
        match text(line, "type") {
            Some("user") if line["message"].is_object() => self.user(line, out),
            Some("assistant") if line["message"].is_object() => self.assistant(line, out),
            Some("attachment") if line["attachment"].is_object() => attachment(line, out),
            Some("system") => match text(line, "content") {
                Some(content) => out.say(Source::System, content),
                None if is_quiet_system(line) => {}
                None => out.unknown(line),
            },
            Some(kind) if QUIET.contains(&kind) => {}
            _ => out.unknown(line),
        }
        self.enter(line, out.line);
    }

    /// Remembers where the entry is.
    fn enter(&mut self, line: &Value, at: u64) {
        let Some(uuid) = text(line, "uuid") else {
            return;
        };
        // If there are two, the first one counts.
        self.entries.entry(self.digest.of(uuid)).or_insert(at);
        self.first.get_or_insert(at);
        let is_answer = text(line, "type") == Some("assistant") && !is(line, "isVirtual");
        if is_answer && !is(line, "isSidechain") {
            self.last_said = Some(at);
        }
    }

    /// A person went back if the prompt goes on from an entry that already has a prompt or
    /// an answer behind it. Other lines may have any parent: results of tools that ran at
    /// the same time branch off from each other, and nobody gave them up.
    fn rewind(&mut self, line: &Value, out: &mut Out) {
        let Some(uuid) = text(line, "uuid") else {
            return;
        };
        // A prompt can be written a second time, in other words but with the same ID.
        let is_again = self.entries.contains_key(&self.digest.of(uuid));
        if is(line, "isSidechain") || is_again {
            return;
        }
        let from = match &line["parentUuid"] {
            Value::Null => self.first,
            Value::String(parent) => {
                let parent = self.entries.get(&self.digest.of(parent.as_str()));
                parent.map(|parent| parent + 1)
            }
            _ => None,
        };
        if let Some(from) = from
            && self.last_said.is_some_and(|said| said >= from)
        {
            out.rewind(from);
        }
        self.last_said = Some(out.line);
    }

    fn user(&mut self, line: &Value, out: &mut Out) {
        let content = &line["message"]["content"];
        let is_result =
            |block: &Value| text(block, "type").is_some_and(|kind| kind.ends_with("tool_result"));
        let has_results = blocks(content).iter().any(is_result);
        let is_summary = is(line, "isCompactSummary");
        if !has_results && !is_summary && !is(line, "isMeta") {
            self.rewind(line, out);
        }
        for block in blocks(content) {
            match text(block, "type") {
                Some("text" | "image" | "document") => {}
                _ if is_result(block) => self.result(block, line, out),
                _ => out.unknown(block),
            }
        }
        if !content.is_string() && !content.is_array() {
            return out.unknown(line);
        }
        let words = said(content);
        let is_interruption = line
            .get("interruptedMessageId")
            .is_some_and(|id| !id.is_null());
        if is_summary || is_interruption {
            out.say(Source::System, &words);
        } else {
            asked(&words, &line["origin"], is(line, "isMeta"), out);
        }
    }

    fn assistant(&mut self, line: &Value, out: &mut Out) {
        let message = &line["message"];
        let content = &message["content"];
        // Such as an error of the API, as if the agent had said it.
        let is_made_up = text(message, "model") == Some("<synthetic>");
        let speaker = if is_made_up {
            Source::System
        } else {
            Source::Agent
        };
        if let Some(text) = content.as_str() {
            return out.say(speaker, text);
        }
        if !content.is_array() {
            return out.unknown(line);
        }
        for block in blocks(content) {
            match text(block, "type") {
                Some("text") => out.say(speaker, text(block, "text").unwrap_or_default()),
                Some("thinking") => out.think(text(block, "thinking").unwrap_or_default()),
                Some("redacted_thinking") => {}
                Some("tool_use" | "server_tool_use" | "mcp_tool_use") => {
                    let tool = text(block, "name").unwrap_or("unknown");
                    let id = text(block, "id");
                    if let Some(id) = id {
                        self.tools.insert(id.to_owned(), tool.to_owned());
                    }
                    out.call(id, tool, &block["input"]);
                }
                Some(kind) if kind.ends_with("tool_result") => self.result(block, line, out),
                _ => out.unknown(block),
            }
        }
    }

    fn result(&self, block: &Value, line: &Value, out: &mut Out) {
        let of = text(block, "tool_use_id");
        let mut words = returned(&block["content"], out);
        if words.is_empty() {
            // A call that a script made. The model does not see its result, only the script
            // does, and so it stands beside the message.
            let same = |block: &&Value| of.is_some() && text(block, "tool_use_id") == of;
            let beside = blocks(&line["hostContent"]).iter().find(same);
            words = beside.map_or(words, |block| returned(&block["content"], out));
        }
        let path = text(&line["toolUseResult"], "persistedOutputPath");
        // The lines of subagents have no `toolUseResult`, only the text for the model.
        let long = path.or_else(|| persisted(&words)).and_then(file_name);
        let tool = of.and_then(|of| self.tools.get(of));
        // A tool that ran at Anthropic says it in another way.
        let kind = text(&block["content"], "type");
        let is_server_error = kind.is_some_and(|kind| kind.ends_with("_error"));
        out.push(
            Source::Agent,
            What::Result {
                of: of.map(str::to_owned),
                tool: tool.cloned(),
                text: words,
                is_error: Some(is(block, "is_error") || is_server_error),
                long,
            },
        );
    }
}

/// The text of a result, without pictures.
fn returned(content: &Value, out: &mut Out) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let single = std::slice::from_ref(content);
    let parts = match content {
        Value::Null => &[],
        Value::Array(parts) => parts.as_slice(),
        _ => single,
    };
    let mut words = vec![];
    for part in parts {
        let fields = ["text", "title", "url", "tool_name", "error_code"];
        let before = words.len();
        words.extend(fields.iter().filter_map(|name| text(part, name)));
        let has_none = text(part, "type")
            .is_some_and(|kind| matches!(kind, "image" | "document") || kind.contains("redacted"));
        if words.len() == before && !has_none {
            out.unknown(part);
        }
    }
    stacked(words)
}

/// The path in the text that Claude Code puts in place of a long result. A tool can write
/// the same, so this proves nothing.
fn persisted(text: &str) -> Option<&str> {
    let line = text.strip_prefix("<persisted-output>\n")?.lines().next()?;
    let size = line.strip_prefix("Output too large (")?;
    Some(size.split_once("). Full output saved to: ")?.1)
}

/// The last part of a path, if it is the name of a long result.
fn file_name(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let stem = name.strip_suffix(".txt")?;
    let is_name = !stem.is_empty()
        && name.len() <= 255
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    is_name.then(|| name.to_owned())
}

/// A prompt, or what looks like one.
fn asked(words: &str, origin: &Value, is_meta: bool, out: &mut Out) {
    let words = unpasted(words);
    let is_notice = NOTICES
        .iter()
        .any(|notice| words.trim_start().starts_with(notice));
    let is_asked = match text(origin, "kind") {
        // The origin of a message from another agent is a notification, too.
        Some("human" | "peer" | "coordinator" | "unclassified" | "task-notification") => true,
        Some(_) => false,
        None => !is_meta,
    };
    if is_asked && !is_notice {
        out.ask(words);
    } else {
        out.say(Source::System, words);
    }
}

fn attachment(line: &Value, out: &mut Out) {
    let attachment = &line["attachment"];
    let kind = text(attachment, "type").unwrap_or_default();
    match kind {
        "queued_command" => {
            let words = said(&attachment["prompt"]);
            let is_meta = is(attachment, "isMeta");
            return asked(&words, &attachment["origin"], is_meta, out);
        }
        "poll_events" => {
            for event in blocks(&attachment["envelopes"]) {
                let event = event.as_str().unwrap_or_default();
                let head = event.split_once('>').map_or("", |(head, _)| head);
                if head.starts_with("<event ") && head.contains(" kind=\"repl-") {
                    // What a script returned after its call was over.
                    out.result(None, Some("REPL"), event.to_owned(), None);
                } else {
                    out.say(Source::System, event);
                }
            }
            return;
        }
        _ => {}
    }
    // What the model was given. Without it, the text that it was made of.
    let rendered = blocks(&line["rendered"]).iter();
    let rendered: Vec<_> = rendered.map(|part| said(&part["content"])).collect();
    let mut words = stacked(rendered.iter().map(String::as_str));
    for name in ["content", "text", "systemPrompt"] {
        if words.is_empty() {
            words = all_said(&attachment[name]);
        }
    }
    if !words.is_empty() {
        out.say(Source::System, &words);
    } else if !QUIET_ATTACHMENTS.contains(&kind) {
        out.unknown(attachment);
    }
}

fn is_quiet_system(line: &Value) -> bool {
    let kind = text(line, "subtype");
    kind.is_some_and(|kind| matches!(kind, "stop_hook_summary" | "turn_duration" | "api_error"))
}
