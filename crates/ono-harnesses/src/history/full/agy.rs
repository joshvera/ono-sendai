//! `agy` 1.6.6 and before.
use crate::{
    agy::split_request,
    history::{
        full::{About, Out, Source, id, name},
        record::{blocks, text},
    },
};
use serde_json::Value;
use std::{collections::VecDeque, path::Path};

pub(super) struct Agy {
    /// Until it is known whether another conversation began this one. Its message comes
    /// first, but behind what start hooks have put in.
    ahead: Option<About>,
    /// The tools of the last answer that have no result yet. Only the order tells which
    /// result is whose.
    waiting: VecDeque<String>,
    /// The number and the line of each step that nobody gave up.
    steps: Vec<(u64, u64)>,
}

/// Only the directory has the conversation's ID.
pub(super) fn about(path: &Path) -> Option<About> {
    let file = name(Some(path))?;
    if !matches!(file, "transcript_full.jsonl" | "transcript.jsonl") {
        return None;
    }
    let logs = path.parent();
    let system = logs.and_then(Path::parent);
    if (name(logs), name(system)) != (Some("logs"), Some(".system_generated")) {
        return None;
    }
    Some(About::of(id(name(system?.parent())?)?))
}

impl Agy {
    pub fn of(about: About) -> Self {
        Self {
            ahead: Some(about),
            waiting: VecDeque::new(),
            steps: vec![],
        }
    }

    pub fn read(&mut self, line: &Value, about: &mut Option<About>, out: &mut Out) {
        let content = text(line, "content").unwrap_or_default();
        let kind = text(line, "type");
        let sent = message(content).filter(|_| kind == Some("SYSTEM_MESSAGE"));
        if let Some(ahead) = &mut self.ahead {
            // Whoever writes later is no parent, but a subagent with its report.
            ahead.parent = sent.and_then(|(sender, _)| id(sender));
        }
        if kind != Some("SYSTEM_MESSAGE") || sent.is_some() {
            *about = about.take().or_else(|| self.ahead.take());
        }
        let known = if self.ahead.is_some() {
            &mut self.ahead
        } else {
            about
        };
        out.at(line, "created_at", known);
        self.step(line, out);
        match kind {
            Some("USER_INPUT") => match split_request(content) {
                Some((request, added)) => {
                    out.ask(request);
                    out.say(Source::System, added.trim_start());
                }
                None => out.ask(content),
            },
            Some("PLANNER_RESPONSE") => {
                out.think(text(line, "thinking").unwrap_or_default());
                out.say(Source::Agent, content);
                self.waiting.clear();
                for call in blocks(&line["tool_calls"]) {
                    let (tool, input) = called(call);
                    out.call(None, &tool, input);
                    self.waiting.push_back(tool);
                }
            }
            Some("GENERIC") => {
                let tool = self.waiting.pop_front();
                let mut words = without_times(content);
                if words.is_empty() {
                    words = text(line, "error").unwrap_or_default();
                }
                out.result(None, tool.as_deref(), words.to_owned(), failed(line));
            }
            Some("SYSTEM_MESSAGE") => match sent {
                Some((_, words)) => out.ask(words),
                None => out.say(Source::System, content),
            },
            Some("CHECKPOINT") => out.say(Source::System, content),
            Some("ERROR_MESSAGE") => {
                out.say(Source::System, content);
                out.say(Source::System, text(line, "error").unwrap_or_default());
            }
            _ => out.unknown(line),
        }
    }

    /// The numbers of the steps only grow, but after a rewind they begin again at the step
    /// that was given up.
    fn step(&mut self, line: &Value, out: &mut Out) {
        let Some(step) = line.get("step_index").and_then(Value::as_u64) else {
            return;
        };
        let mut from = None;
        while let Some((_, at)) = self.steps.pop_if(|(last, _)| *last >= step) {
            from = Some(at);
        }
        self.steps.push((step, out.line));
        if let Some(from) = from {
            self.waiting.clear();
            out.rewind(from);
        }
    }
}

/// The tool and its arguments, without the one tool that calls all servers.
fn called(call: &Value) -> (String, &Value) {
    let tool = text(call, "name").unwrap_or("unknown");
    let args = &call["args"];
    if tool == "call_mcp_tool"
        && let (Some(server), Some(tool)) = (text(args, "ServerName"), text(args, "ToolName"))
    {
        return (format!("mcp__{server}__{tool}"), &args["Arguments"]);
    }
    (tool.to_owned(), args)
}

/// Without the two lines that `agy` puts ahead of each result.
fn without_times(content: &str) -> &str {
    let without = |text: &'_ str, name: &str| -> Option<usize> {
        let line = text.split_inclusive('\n').next()?;
        line.starts_with(name).then_some(line.len())
    };
    let mut rest = content;
    for name in ["Created At: ", "Completed At: "] {
        rest = &rest[without(rest, name).unwrap_or(0)..];
    }
    rest
}

fn failed(line: &Value) -> Option<bool> {
    match text(line, "status")? {
        "DONE" => {
            let code = line.get("exit_code").and_then(Value::as_i64);
            Some(code.is_some_and(|code| code != 0))
        }
        "ERROR" | "INVALID" => Some(true),
        // It still runs, or somebody stopped it.
        _ => None,
    }
}

/// What another conversation sent, and its ID. The same form is used for `agy`'s own
/// tasks, whose sender is `<conversation>/task-<n>`, and for `system`.
fn message(content: &str) -> Option<(&str, &str)> {
    let (_, message) = content.split_once("<SYSTEM_MESSAGE>\n")?;
    let message = message.trim_end();
    let message = message.strip_suffix("</SYSTEM_MESSAGE>").unwrap_or(message);
    let (head, words) = message
        .strip_prefix("[Message] ")?
        .split_once(" content=")?;
    let mut fields = head.split(' ');
    let sender = fields.find_map(|field| field.strip_prefix("sender="))?;
    let is_conversation = sender != "system" && id(sender).is_some();
    is_conversation.then_some((sender, words.trim_end()))
}
