//! Pi 1.10.0. Its `docs/session-format.md` and `docs/message-types.md` have the format.
use crate::history::{
    full::{About, Digest, Out, Source, What, all_said, filled, id, said, stacked},
    record::{blocks, is, text},
};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Pi {
    digest: Digest,
    /// Where each entry of the tree is, by its ID.
    entries: HashMap<u64, u64>,
    first: Option<u64>,
    last: Option<u64>,
}

impl Pi {
    pub fn read(&mut self, line: &Value, about: &mut Option<About>, out: &mut Out) {
        if text(line, "type") == Some("session") {
            if about.is_none() {
                *about = text(line, "id").and_then(id).map(About::of);
                if let Some(about) = about {
                    about.folder = filled(line, "cwd").map(Into::into);
                }
                out.at(line, "timestamp", about);
            }
            return;
        }
        out.at(line, "timestamp", about);
        self.enter(line, out);
        match text(line, "type") {
            Some("message") if line["message"].is_object() => message(&line["message"], out),
            Some("custom_message") => out.say(Source::System, &said(&line["content"])),
            Some("compaction" | "branch_summary") => {
                out.say(Source::System, text(line, "summary").unwrap_or_default());
            }
            Some(
                "context_edit"
                | "custom"
                | "label"
                | "model_change"
                | "session_info"
                | "thinking_level_change"
                | "usage",
            ) => {}
            _ => out.unknown(line),
        }
    }

    /// Each entry goes on from the one before it, unless a person went elsewhere in the
    /// tree. If they went back to a branch that they had left, this gives up the other one,
    /// but nothing takes back that the first was given up.
    fn enter(&mut self, line: &Value, out: &mut Out) {
        let Some(entry) = text(line, "id").map(|id| self.digest.of(id)) else {
            return;
        };
        let from = match &line["parentId"] {
            Value::Null => self.first,
            Value::String(parent) => {
                let parent = self.entries.get(&self.digest.of(parent.as_str()));
                parent.map(|parent| parent + 1)
            }
            _ => None,
        };
        if let Some(from) = from
            && self.last.is_some_and(|last| last >= from)
        {
            out.rewind(from);
        }
        self.entries.insert(entry, out.line);
        self.first.get_or_insert(out.line);
        self.last = Some(out.line);
    }
}

fn message(message: &Value, out: &mut Out) {
    let content = &message["content"];
    match text(message, "role") {
        Some("user") => out.ask(&said(content)),
        Some("assistant") => {
            match content {
                Value::String(text) => out.say(Source::Agent, text),
                Value::Array(_) => {}
                _ => out.unknown(message),
            }
            for block in blocks(content) {
                match text(block, "type") {
                    Some("text") => {
                        out.say(Source::Agent, text(block, "text").unwrap_or_default());
                    }
                    Some("thinking") => out.think(text(block, "thinking").unwrap_or_default()),
                    Some("toolCall") => {
                        let tool = text(block, "name").unwrap_or("unknown");
                        out.call(text(block, "id"), tool, &block["arguments"]);
                    }
                    _ => out.unknown(block),
                }
            }
            // Such as one of the API. Often there is nothing else.
            let error = text(message, "errorMessage");
            out.say(Source::System, error.unwrap_or_default());
        }
        Some("toolResult") => {
            // The calls that a script made, whose results only the script has seen.
            for call in blocks(&message["nestedCalls"]["calls"]) {
                let tool = text(call, "name").unwrap_or("unknown");
                out.call(text(call, "id"), tool, &call["arguments"]);
            }
            let (of, tool) = (text(message, "toolCallId"), text(message, "toolName"));
            out.result(of, tool, said(content), Some(is(message, "isError")));
        }
        Some("system") => {
            let sections = all_said(&message["sections"]);
            out.say(
                Source::System,
                &stacked([said(content).as_str(), &sections]),
            );
        }
        Some("custom" | "hookMessage") => out.say(Source::System, &said(content)),
        Some("branchSummary" | "compactionSummary") => {
            out.say(Source::System, text(message, "summary").unwrap_or_default());
        }
        // A person ran it, and not the agent.
        Some("bashExecution") => {
            let input = json!({ "command": message["command"] }).to_string();
            let (id, tool) = (None, "bash".to_owned());
            out.push(Source::User, What::Call { id, tool, input });
            let output = text(message, "output").unwrap_or_default();
            let code = message.get("exitCode").and_then(Value::as_i64);
            let failed = code.map(|code| code != 0);
            out.result(None, Some("bash"), output.to_owned(), failed);
        }
        _ => out.unknown(message),
    }
}
