//! Claude Code, 2.1.358 and before.
use crate::history::{
    full::{About, Digest, Out, Source, What, all_said, filled, id, name, said, short, stacked},
    record::{blocks, is, is_text, text, unpasted},
};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Claude {
    /// The tool of each call, by the call's ID.
    tools: HashMap<u64, String>,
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

/// A transcript is in the directory of its project, and that of a subagent in the directory
/// of the session. Other files below a project are none. A project's directory is named
/// after its path, so its name begins with `-`.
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
    if !name(folder)?.starts_with('-') {
        return None;
    }
    Some(About::of(one_word(stem)?))
}

impl Claude {
    pub fn read(&mut self, line: &Value, about: &mut Option<About>, out: &mut Out) {
        out.at(line, "timestamp", about);
        if let Some(about) = about {
            let folder = || filled(line, "cwd").map(Into::into);
            about.folder = about.folder.take().or_else(folder);
            let branch = || filled(line, "gitBranch").map(str::to_owned);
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
        if !content.is_string() && !content.is_array() {
            return out.unknown(line);
        }
        let is_interruption = line
            .get("interruptedMessageId")
            .is_some_and(|id| !id.is_null());
        let is_meta = is(line, "isMeta");
        let is_asked =
            is_asked(&line["origin"], is_meta) && !is_interruption && !is(line, "isCompactSummary");
        let words = spoken(content, is_asked);
        // One without a text has a picture.
        let is_prompt = words.is_empty() || words.iter().any(|(who, _)| *who == Source::User);
        let has_results = blocks(content).iter().any(is_result);
        if is_asked && is_prompt && !is_meta && !has_results {
            self.rewind(line, out);
        }
        let mut beside = Beside::of(line);
        for block in blocks(content) {
            match text(block, "type") {
                Some("text" | "image" | "document") => {}
                _ if is_result(block) => self.result(block, &mut beside, out),
                _ => out.unknown(block),
            }
        }
        say_all(words, out);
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
        let mut beside = Beside::of(line);
        for block in blocks(content) {
            match text(block, "type") {
                Some("text") => out.say(speaker, text(block, "text").unwrap_or_default()),
                Some("thinking") => out.think(text(block, "thinking").unwrap_or_default()),
                Some("redacted_thinking") => {}
                Some("tool_use" | "server_tool_use" | "mcp_tool_use") => {
                    let tool = text(block, "name").unwrap_or("unknown");
                    let id = text(block, "id");
                    if let Some(id) = id {
                        self.tools.insert(self.digest.of(id), short(tool));
                    }
                    out.call(id, tool, &block["input"]);
                }
                _ if is_result(block) => self.result(block, &mut beside, out),
                _ => out.unknown(block),
            }
        }
    }

    fn result(&self, block: &Value, beside: &mut Beside, out: &mut Out) {
        let of = text(block, "tool_use_id");
        let mut words = returned(&block["content"], out);
        if words.is_empty()
            && let Some(block) = of.and_then(|of| beside.host.remove(of))
        {
            words = returned(&block["content"], out);
        }
        let mut long = long_results(&words);
        if let Some(name) = beside.long.take().filter(|name| !long.contains(name)) {
            long.insert(0, name);
        }
        let tool = of.and_then(|of| self.tools.get(&self.digest.of(of)));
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

fn is_result(block: &Value) -> bool {
    text(block, "type").is_some_and(|kind| kind.ends_with("tool_result"))
}

/// What a line has of its results outside of the message. It is looked up once for the
/// line, since that can have any number of results.
struct Beside<'a> {
    /// Of calls that a script made, by their IDs. The model does not see such a result, only
    /// the script does. Each belongs to one block.
    host: HashMap<&'a str, &'a Value>,
    /// The name of the long result, if the line has a single one that this can be about.
    long: Option<String>,
}
impl<'a> Beside<'a> {
    fn of(line: &'a Value) -> Self {
        let mut host = HashMap::new();
        for block in blocks(&line["hostContent"]) {
            if let Some(of) = text(block, "tool_use_id") {
                host.entry(of).or_insert(block);
            }
        }
        let results = blocks(&line["message"]["content"]).iter();
        let is_single = results.filter(|block| is_result(block)).count() == 1;
        let path = text(&line["toolUseResult"], "persistedOutputPath").filter(|_| is_single);
        let long = path.and_then(file_name);
        Self { host, long }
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

/// The names of the files that have the rest of a result. Claude Code says so on a line of
/// its own, and in what a script returns from other calls `<` is written `&lt;`. A tool can
/// write the same, so this proves nothing.
fn long_results(text: &str) -> Vec<String> {
    let mut before = "";
    let paths = text.lines().filter_map(|line| {
        let is_persisted = matches!(before, "<persisted-output>" | "&lt;persisted-output&gt;");
        before = line;
        if is_persisted {
            persisted(line)
        } else {
            cut(line)
        }
    });
    paths.filter_map(file_name).collect()
}

fn persisted(line: &str) -> Option<&str> {
    let size = line.strip_prefix("Output too large (")?;
    Some(size.split_once("). Full output saved to: ")?.1)
}

fn cut(line: &str) -> Option<&str> {
    let tags = [("<log>", "</log>"), ("&lt;log&gt;", "&lt;/log&gt;")];
    let mut inside = tags
        .iter()
        .filter_map(|(open, close)| line.strip_prefix(open)?.strip_suffix(close));
    inside
        .next()?
        .strip_prefix("Part of this output was cut. The uncut text is saved to: ")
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

/// Whether somebody asked it, and not Claude Code itself.
fn is_asked(origin: &Value, is_meta: bool) -> bool {
    match text(origin, "kind") {
        // The origin of a message from another agent is a notification, too.
        Some("human" | "peer" | "coordinator" | "unclassified" | "task-notification") => true,
        Some(_) => false,
        None => !is_meta,
    }
}

/// The texts of a prompt, or of what looks like one, each with the one who said it. Claude
/// Code puts its own into blocks beside the person's. A paste is the person's, whatever is
/// in it.
fn spoken(content: &Value, is_asked: bool) -> Vec<(Source, String)> {
    let texts = blocks(content).iter().filter(|block| is_text(block));
    let texts = texts.filter_map(|block| text(block, "text"));
    let texts = content.as_str().into_iter().chain(texts);
    let mut parts: Vec<(Source, Vec<&str>)> = vec![];
    for words in texts.filter(|words| !words.is_empty()) {
        let begins = words.trim_start();
        let is_notice = NOTICES.iter().any(|notice| begins.starts_with(notice));
        let who = if is_asked && !is_notice {
            Source::User
        } else {
            Source::System
        };
        let words = unpasted(words);
        match parts.last_mut() {
            Some((last, all)) if *last == who => all.push(words),
            _ => parts.push((who, vec![words])),
        }
    }
    let parts = parts.into_iter();
    parts.map(|(who, all)| (who, stacked(all))).collect()
}

fn say_all(parts: Vec<(Source, String)>, out: &mut Out) {
    for (who, words) in parts {
        if who == Source::User {
            out.ask(&words);
        } else {
            out.say(who, &words);
        }
    }
}

fn attachment(line: &Value, out: &mut Out) {
    let attachment = &line["attachment"];
    let kind = text(attachment, "type").unwrap_or_default();
    match kind {
        "queued_command" => {
            let is_asked = is_asked(&attachment["origin"], is(attachment, "isMeta"));
            return say_all(spoken(&attachment["prompt"], is_asked), out);
        }
        "poll_events" => {
            for event in blocks(&attachment["envelopes"]) {
                let event = event.as_str().unwrap_or_default();
                let head = event.split_once('>').map_or("", |(head, _)| head);
                if head.starts_with("<event ") && head.contains(" kind=\"repl-") {
                    // What a script returned after its call was over.
                    let what = What::Result {
                        of: None,
                        tool: Some("REPL".into()),
                        text: event.to_owned(),
                        is_error: None,
                        long: long_results(event),
                    };
                    out.push(Source::Agent, what);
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
