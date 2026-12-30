//! Codex 0.180.0 and before, also from the time when a line was the item itself.
//!
//! Codex writes most things twice: as the item that the model sees (`response_item`) and as
//! the one that a person sees (`item_completed`). Either can come first, and some things
//! are there only once.
use crate::history::{
    ToolStatus,
    full::{About, Digest, Out, Source, all_said, filled, id, said, short, stacked},
    record::{Status, blocks, codex_status, is, text},
};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Codex {
    has_meta: bool,
    twins: Twins,
    digest: Digest,
    /// By the call's ID.
    calls: HashMap<u64, Called>,
}

struct Called {
    tool: String,
    /// Its item had the result, which is more than the model was given.
    has_item: bool,
}

/// Which of the two a text came from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Model,
    Person,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    User,
    Agent,
    Reasoning,
    Search,
}

/// The texts that came from one side only so far.
#[derive(Default)]
struct Twins {
    digest: Digest,
    alone: HashMap<u64, (Side, u32)>,
}
impl Twins {
    /// Whether the other side has had it already. Each one there stands for one here, so
    /// a text that is really said twice comes out twice.
    fn is_second(&mut self, side: Side, kind: Kind, text: &str) -> bool {
        let digest = self.digest.of((kind, text));
        let (first, count) = self.alone.entry(digest).or_insert((side, 0));
        if *first == side {
            *count = count.saturating_add(1);
            return false;
        }
        *count -= 1;
        if *count == 0 {
            self.alone.remove(&digest);
        }
        true
    }
}

/// How texts begin that Codex writes itself in the name of the user. Newer versions say
/// for each text where it is from.
const NOTICES: [&str; 9] = [
    "# AGENTS.md instructions",
    "<codex_internal_context",
    "<environment_context>",
    "<external_codex_apps",
    "<hook_prompt",
    "<recommended_plugins>",
    "<skill>",
    "<subagent_notification>",
    "<turn_aborted>",
];

impl Codex {
    pub fn read(&mut self, line: &Value, about: &mut Option<About>, out: &mut Out) {
        out.at(line, "timestamp", about);
        let payload = &line["payload"];
        let Some(kind) = text(line, "type") else {
            // The first line of the old form, and one for each request.
            return match text(line, "id") {
                Some(_) if !self.has_meta => self.meta(line, about, out),
                _ if line.get("record_type").is_some() => {}
                _ => out.unknown(line),
            };
        };
        if !payload.is_object() {
            return self.response(line, line, out);
        }
        match kind {
            "session_meta" => self.meta(payload, about, out),
            "response_item" => self.response(payload, line, out),
            "event_msg" => self.event(payload, line, out),
            "compacted" => out.say(Source::System, text(payload, "message").unwrap_or_default()),
            "inter_agent_communication" => out.ask(&said(&payload["content"])),
            "realtime_item" => match (text(payload, "type"), text(payload, "role")) {
                (Some("transcript_segment"), Some(role)) => {
                    let speaker = if role == "user" {
                        Source::User
                    } else {
                        Source::Agent
                    };
                    out.say(speaker, text(payload, "text").unwrap_or_default());
                }
                (
                    Some(
                        "realtime_session_started"
                        | "realtime_session_closed"
                        | "bem_item_promoted",
                    ),
                    _,
                ) => {}
                _ => out.unknown(line),
            },
            "inter_agent_communication_metadata"
            | "token_usage_record"
            | "turn_context"
            | "world_state" => {}
            _ => out.unknown(line),
        }
    }

    /// Only the first one is about this session. A fork has its parent's behind it.
    fn meta(&mut self, meta: &Value, about: &mut Option<About>, out: &mut Out) {
        if !self.has_meta {
            self.has_meta = true;
            *about = text(meta, "id").and_then(id).map(About::of);
            if let Some(about) = about {
                let spawned = &meta["source"]["subagent"]["thread_spawn"];
                let parent = text(meta, "parent_thread_id");
                // Until 0.153 only the second place has it.
                let parent = parent.or_else(|| text(spawned, "parent_thread_id"));
                about.parent = parent.and_then(id);
                about.folder = filled(meta, "cwd").map(Into::into);
                about.branch = filled(&meta["git"], "branch").map(str::to_owned);
            }
            out.at(meta, "timestamp", about);
        }
        let base = text(&meta["base_instructions"], "text");
        out.say(Source::System, base.unwrap_or_default());
        out.say(
            Source::System,
            text(meta, "instructions").unwrap_or_default(),
        );
    }

    /// What the model sees.
    fn response(&mut self, item: &Value, line: &Value, out: &mut Out) {
        match text(item, "type") {
            // The model wrote it, but for Codex, which goes on with it after `/compact`.
            Some("message") if is(&line["metadata"], "compaction_output") => {
                out.say(Source::System, &said(&item["content"]));
            }
            Some("message") => self.message(item, out),
            Some("reasoning") => {
                for part in ["summary", "content"] {
                    self.think(Side::Model, &said_of_any(&item[part]), out);
                }
            }
            Some("function_call") => self.call(item, &item["arguments"], out),
            Some("custom_tool_call") => self.call(item, &item["input"], out),
            Some("tool_search_call") => {
                let id = text(item, "call_id");
                self.begin(id, "tool_search", &item["arguments"], out);
            }
            Some("tool_search_output") => {
                let tools = &item["tools"];
                self.output(item, all_said(tools), None, out);
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                let (words, failed) = returned(&item["output"]);
                self.output(item, words, failed, out);
            }
            Some("web_search_call") => {
                let action = &item["action"];
                if !self.searched(Side::Model, action) {
                    out.call(text(item, "id"), "web_search", action);
                }
            }
            // From another agent. What only the model can read is left out.
            Some("agent_message") => out.ask(&said(&item["content"])),
            Some("additional_tools" | "compaction" | "configuration_update") => {}
            _ => out.unknown(line),
        }
    }

    fn message(&mut self, item: &Value, out: &mut Out) {
        let content = &item["content"];
        match text(item, "role") {
            Some("assistant") => self.say(Side::Model, Kind::Agent, &said(content), out),
            Some("user") => {
                let origins = &item["internal_chat_message_metadata_passthrough"];
                let origins = blocks(&origins["content_item_metadata"]);
                let mut asked = vec![];
                let single = content.as_str().map(|text| (0, text));
                let parts = blocks(content).iter().enumerate();
                let parts = parts.filter_map(|(nth, part)| Some((nth, text(part, "text")?)));
                for (nth, words) in single.into_iter().chain(parts) {
                    let origin = origins.get(nth);
                    let origin = origin.and_then(|origin| text(&origin["provenance"], "type"));
                    let is_asked = match origin {
                        Some(origin) => origin == "user",
                        None => !NOTICES.iter().any(|notice| words.starts_with(notice)),
                    };
                    // Around a picture.
                    let is_label = words.starts_with("<image name=") || words == "</image>";
                    if !is_asked {
                        out.say(Source::System, words);
                    } else if !is_label {
                        asked.push(words);
                    }
                }
                self.say(Side::Model, Kind::User, &stacked(asked), out);
            }
            Some("developer" | "system") => out.say(Source::System, &said(content)),
            _ => out.unknown(item),
        }
    }

    /// What a person sees.
    fn event(&mut self, event: &Value, line: &Value, out: &mut Out) {
        match text(event, "type") {
            Some("item_completed") if event["item"].is_object() => {
                self.item(&event["item"], line, out);
            }
            Some(
                "raw_response_completed"
                | "task_complete"
                | "task_started"
                | "thread_goal_updated"
                | "thread_settings_applied"
                | "token_count"
                | "turn_aborted",
            ) => {}
            _ => out.unknown(line),
        }
    }

    fn item(&mut self, item: &Value, line: &Value, out: &mut Out) {
        let id = text(item, "id");
        let name = |of| text(item, of).unwrap_or("unknown");
        match text(item, "type") {
            Some("UserMessage") => {
                self.say(Side::Person, Kind::User, &said(&item["content"]), out);
            }
            Some("AgentMessage") => {
                self.say(Side::Person, Kind::Agent, &said(&item["content"]), out);
            }
            Some("Reasoning") => {
                for part in ["summary_text", "raw_content"] {
                    self.think(Side::Person, &said_of_any(&item[part]), out);
                }
            }
            Some("CommandExecution") => {
                let input = json!({ "command": item["command"], "cwd": item["cwd"] });
                let words = match text(item, "aggregated_output") {
                    Some(all) => all.to_owned(),
                    None => printed(item),
                };
                // If the call was over before the command, this has the rest.
                self.done(id, "shell", &input, words, item, out);
            }
            Some("FileChange") => {
                self.done(
                    id,
                    "apply_patch",
                    &item["changes"],
                    printed(item),
                    item,
                    out,
                );
            }
            Some("McpToolCall") => {
                let tool = format!("mcp__{}__{}", name("server"), name("tool"));
                let mut words = said(&item["result"]["content"]);
                let whole = &item["result"]["structuredContent"];
                if words.is_empty() && !whole.is_null() {
                    words = whole.to_string();
                }
                if words.is_empty() {
                    words = all_said(&item["error"]);
                }
                self.done(id, &tool, &item["arguments"], words, item, out);
            }
            Some("WebSearch") => self.search(item, out),
            Some("Extension") if text(item, "kind") == Some("web.search") => {
                self.search(item, out);
            }
            Some("Extension") => {
                if self.called(id).is_none() {
                    self.begin(id, name("kind"), item, out);
                }
            }
            // The call or the message that did it is in the file, too.
            Some(
                "CollabAgentToolCall"
                | "ContextCompaction"
                | "FunctionCallOutput"
                | "HookPrompt"
                | "ImageView"
                | "Plan"
                | "SubAgentActivity",
            ) => {}
            _ => out.unknown(line),
        }
    }

    fn say(&mut self, side: Side, kind: Kind, words: &str, out: &mut Out) {
        if words.trim().is_empty() || self.twins.is_second(side, kind, words) {
            return;
        }
        match kind {
            Kind::User => out.ask(words),
            _ => out.say(Source::Agent, words),
        }
    }

    fn think(&mut self, side: Side, words: &str, out: &mut Out) {
        if !words.trim().is_empty() && !self.twins.is_second(side, Kind::Reasoning, words) {
            out.think(words);
        }
    }

    fn call(&mut self, item: &Value, input: &Value, out: &mut Out) {
        let name = text(item, "name").unwrap_or("unknown");
        let tool = tool(text(item, "namespace"), name);
        self.begin(text(item, "call_id"), &tool, input, out);
    }

    fn begin(&mut self, id: Option<&str>, tool: &str, input: &Value, out: &mut Out) {
        if let Some(id) = id {
            let called = Called {
                tool: short(tool),
                has_item: false,
            };
            self.calls.insert(self.digest.of(id), called);
        }
        out.call(id, tool, input);
    }

    fn called(&mut self, id: Option<&str>) -> Option<&mut Called> {
        self.calls.get_mut(&self.digest.of(id?))
    }

    /// What the model was given for a call. A script can give it something more than once.
    fn output(&mut self, item: &Value, words: String, failed: Option<bool>, out: &mut Out) {
        let id = text(item, "call_id");
        let call = self.called(id);
        if call.as_ref().is_some_and(|call| call.has_item) {
            return;
        }
        // Codex itself can put in a result without a call.
        let named = || Some(tool(text(item, "namespace"), text(item, "name")?));
        let tool = call.map(|call| call.tool.clone()).or_else(named);
        out.result(id, tool.as_deref(), words, failed);
    }

    /// The item of a call, with its result. The model made the call itself, and then it is
    /// there already, or a script did.
    fn done(
        &mut self,
        id: Option<&str>,
        tool: &str,
        input: &Value,
        words: String,
        item: &Value,
        out: &mut Out,
    ) {
        if self.called(id).is_none() {
            self.begin(id, tool, input, out);
        }
        let tool = self.called(id).map_or(tool, |call| {
            call.has_item = true;
            call.tool.as_str()
        });
        let failed = match codex_status(item) {
            Status::Known(ToolStatus::Ok) => Some(false),
            Status::Known(ToolStatus::Error) => Some(true),
            _ => None,
        };
        out.result(id, Some(tool), words, failed);
    }

    fn searched(&mut self, side: Side, action: &Value) -> bool {
        // One side leaves out what is null.
        let words = all_said(action);
        !words.is_empty() && self.twins.is_second(side, Kind::Search, &words)
    }

    fn search(&mut self, item: &Value, out: &mut Out) {
        let id = text(item, "id");
        let action = &item["action"];
        if !self.searched(Side::Person, action) {
            let input = if action.is_null() {
                &item["query"]
            } else {
                action
            };
            out.call(id, "web_search", input);
        }
        let results = blocks(&item["results"]).iter();
        let results = results.flat_map(|found| {
            let fields = ["title", "url", "snippet"];
            fields.into_iter().filter_map(|name| text(found, name))
        });
        let words = stacked(results);
        if !words.is_empty() {
            out.result(id, Some("web_search"), words, None);
        }
    }
}

/// The name of a tool as the other harnesses would write it.
fn tool(namespace: Option<&str>, name: &str) -> String {
    match namespace.filter(|namespace| namespace.starts_with("mcp__")) {
        Some(server) => format!("{}__{name}", server.trim_end_matches('_')),
        None => name.to_owned(),
    }
}

/// A list of texts, or of objects with one.
fn said_of_any(parts: &Value) -> String {
    let parts = blocks(parts).iter();
    stacked(parts.filter_map(|part| part.as_str().or_else(|| text(part, "text"))))
}

fn printed(item: &Value) -> String {
    let parts = ["stdout", "stderr"].map(|name| text(item, name).unwrap_or_default());
    stacked(parts.into_iter().filter(|part| !part.is_empty()))
}

/// The text of a result, and whether the call failed, if that is said ahead of it.
fn returned(output: &Value) -> (String, Option<bool>) {
    let words = said(output);
    // Older versions put JSON into the string.
    if words.starts_with("{\"output\"")
        && let Ok(inner) = serde_json::from_str::<Value>(&words)
        && let Some(words) = text(&inner, "output")
    {
        let code = inner["metadata"]["exit_code"].as_i64();
        return (words.to_owned(), code.map(|code| code != 0));
    }
    let head = words.lines().take(6).take_while(|line| *line != "Output:");
    let failed = head.into_iter().find_map(|line| {
        let codes = ["Exit code: ", "Process exited with code "];
        let code = codes.iter().find_map(|code| line.strip_prefix(code));
        match line {
            "Script completed" => Some(false),
            "Script failed" => Some(true),
            _ => Some(code?.parse::<i64>().ok()? != 0),
        }
    });
    (words, failed)
}
