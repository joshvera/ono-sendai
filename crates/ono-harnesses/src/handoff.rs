//! The two signs on a handoff write (RFD 0017 §3). These are harness
//! inputs. Nothing in the model's tool arguments can supply either sign.
use crate::event::Harness;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Record,
    Offer,
    Accept,
    Decline,
    Result,
    Close,
    Challenge,
    Answer,
    Deliver,
}

impl Tool {
    fn named(name: &str) -> Option<Self> {
        Self::deserialize(Value::String(name.into())).ok()
    }
}

/// The params of tools/call. Reports still use only the names of the marks.
#[derive(Deserialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
    #[serde(rename = "_meta")]
    pub meta: Option<BTreeMap<String, Value>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub tool: Tool,
    pub sign: Sign,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sign {
    Claude { tool_use_id: String },
    Codex { thread_id: String },
}

fn id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

impl Call {
    pub fn write(&self) -> Option<Write> {
        let tool = Tool::named(&self.name)?;
        let meta = self.meta.as_ref()?;
        let sign = match (
            meta.get("claudecode/toolUseId"),
            meta.get("x-codex-turn-metadata"),
        ) {
            (Some(value), None) => Sign::Claude {
                tool_use_id: id(value)?,
            },
            (None, Some(turn)) if turn.get("thread_source")?.as_str()? == "user" => Sign::Codex {
                thread_id: id(turn.get("thread_id")?)?,
            },
            _ => return None,
        };
        Some(Write { tool, sign })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Note {
    Claude {
        tool: Tool,
        tool_use_id: String,
        conversation: String,
        subagent: bool,
    },
    Codex {
        thread: String,
        event: ThreadEvent,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadEvent {
    Startup,
    Fork,
    Resume,
    Prompt,
}

impl Note {
    /// Read only the relevant hooks. In particular there is no lookup of
    /// Claude tool IDs in transcripts, which a fork can copy.
    pub fn parse(harness: Harness, event: &str, payload: &[u8]) -> Option<Self> {
        match (harness, event) {
            (Harness::Claude, "PreToolUse")
            | (Harness::Codex, "UserPromptSubmit" | "SessionStart") => {}
            _ => return None,
        }
        let input: Value = serde_json::from_slice(payload).ok()?;
        if input.get("hook_event_name")? != event {
            return None;
        }
        let conversation = id(input.get("session_id")?)?;
        let subagent = input.get("agent_id").is_some();
        match harness {
            Harness::Claude => {
                let name = input
                    .get("tool_name")?
                    .as_str()?
                    .strip_prefix("mcp__ono_handoff__")?;
                Some(Self::Claude {
                    tool: Tool::named(name)?,
                    tool_use_id: id(input.get("tool_use_id")?)?,
                    conversation,
                    subagent,
                })
            }
            Harness::Codex if !subagent => {
                let event = match event {
                    "UserPromptSubmit" => ThreadEvent::Prompt,
                    _ => match input.get("source")?.as_str()? {
                        "startup" => ThreadEvent::Startup,
                        "fork" => ThreadEvent::Fork,
                        "resume" => ThreadEvent::Resume,
                        _ => return None,
                    },
                };
                Some(Self::Codex {
                    thread: conversation,
                    event,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_sign_is_beside_a_write_and_unambiguous() {
        let claude = json!({"claudecode/toolUseId":"use"});
        for name in [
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
            let call: Call = serde_json::from_value(json!({"name":name,"_meta":claude})).unwrap();
            let write = call.write().unwrap();
            assert_eq!(
                write.sign,
                Sign::Claude {
                    tool_use_id: "use".into()
                }
            );
            assert_eq!(serde_json::to_value(write.tool).unwrap(), name);
        }
        for params in [
            json!({"name":"record","arguments":{"_meta":claude}}),
            json!({"name":"read","_meta":claude}),
            json!({"name":"change_role","_meta":claude}),
            json!({"name":"change_role","_meta":{"x-codex-turn-metadata":{"thread_source":"user","thread_id":"a"}}}),
            json!({"name":"record","_meta":{"claudecode/toolUseId":""}}),
            json!({"name":"offer","_meta":{"claudecode/toolUseId":"use","x-codex-turn-metadata":{"thread_source":"user","thread_id":"a"}}}),
            json!({"name":"offer","_meta":{"x-codex-turn-metadata":{"thread_source":"user","thread_id":null}}}),
        ] {
            assert_eq!(
                serde_json::from_value::<Call>(params).unwrap().write(),
                None
            );
        }
    }

    #[test]
    fn only_the_handoff_write_hook_can_vouch() {
        for name in [
            "mcp__other__record",
            "mcp__ono_handoff__pending",
            "mcp__ono_handoff__change_role",
            "offer",
        ] {
            let body = json!({"hook_event_name":"PreToolUse","session_id":"a","tool_use_id":"use","tool_name":name});
            assert_eq!(
                Note::parse(
                    Harness::Claude,
                    "PreToolUse",
                    &serde_json::to_vec(&body).unwrap()
                ),
                None
            );
        }
    }
}
