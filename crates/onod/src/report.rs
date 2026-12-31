//! What an agent says of its own turn (RFD 0013): whose report it is, and what may be in it.
//! Which turn it is of, `Log::report` decides.
use crate::{
    caller::{self, Caller, Refusal, Roots},
    delivery::Unread,
    log::Log,
};
use ono_harnesses::event::Harness;
use serde::{Deserialize, Serialize};
use std::fmt;

/// How long a summary may be, in Unicode scalar values.
const LONGEST: usize = 300;
/// How many reports of one turn are taken. A guard against loops. No number was measured.
pub const MOST: u8 = 20;

/// What a harness has put beside a call, in `_meta`. `ono mcp` passes on which of these there
/// were. That comes from the caller's side, so it can only refuse a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// In `agy`: the conversation that calls.
    Conversation,
    /// In `agy`: that of its main agent.
    RootConversation,
    /// In `agy`: the one that has started it. Only a subagent has one.
    ParentConversation,
}
impl Mark {
    /// `agy` writes `antigravity.google/` before them.
    pub fn of(key: &str) -> Option<Self> {
        match key.rsplit('/').next()? {
            "conversation_id" => Some(Self::Conversation),
            "root_conversation_id" => Some(Self::RootConversation),
            "parent_conversation_id" => Some(Self::ParentConversation),
            _ => None,
        }
    }
}

/// Why a report was not taken. The model reads it.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Caller(Refusal),
    /// onod is still getting to know the tabs.
    TooEarly,
    Subagent,
    Harness(Harness),
    NotAdopted,
    InBackground,
    OldWorker,
    Unread(Unread),
    NoTurn,
    /// The agent went on after a rest, and why is not known yet.
    Unclear,
    TooMany,
    /// Nobody waits for the answer. The turn may have been stopped, and this be the next.
    HungUp,
}
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            Self::Caller(Refusal::Unidentified) => "onod cannot tell which process runs this",
            Self::Caller(Refusal::NoTab | Refusal::OtherCodex) => {
                "this does not run in the tab of an agent that ono knows"
            }
            Self::Caller(Refusal::Nested) => {
                "the agent of this tab has not started this itself, and only that agent reports"
            }
            Self::TooEarly => "onod does not know this tab yet: try again in a few seconds",
            Self::Subagent => "a subagent called this, and only the main agent reports",
            Self::Harness(harness) => {
                return write!(f, "this version of ono has no reports for {harness:?}");
            }
            Self::NotAdopted => "nobody has adopted this agent in ono, so nobody would hear of it",
            Self::InBackground => {
                "this conversation goes on in the background, and from there it cannot report"
            }
            Self::OldWorker => "the ono-worker that onod is connected to is too old for reports",
            Self::Unread(why) => {
                return write!(f, "onod cannot see what the agent does ({why}): try again");
            }
            Self::NoTurn => "no turn of yours is open",
            Self::Unclear => {
                "it is not clear yet which prompt this work is for: try again in a few seconds"
            }
            Self::TooMany => return write!(f, "{MOST} reports of this turn were taken already"),
            Self::HungUp => "nobody waits for the answer",
        };
        f.write_str(why)
    }
}

/// The session that a report is for. Any process can reach the socket and say anything, and
/// nested agents and scripts run in the same tab. So it has to be the tab's root process
/// itself that has started the caller, and nothing the caller says makes it anybody's.
///
/// That tells the tab and not who in it wanted the report: a command that takes the place of
/// the agent's shell (`exec`) is the agent's own child too, and can leave out any mark.
pub fn whose<'a>(
    log: &Log,
    roots: &'a Roots,
    caller: &Caller,
    marks: &[Mark],
) -> Result<&'a str, Refused> {
    let id = caller::started_by(caller, roots).map_err(Refused::Caller)?;
    let session = log.session(id).ok().filter(|s| !s.ended());
    let session = session.ok_or(Refused::Caller(Refusal::NoTab))?;
    match session.harness() {
        Harness::Claude | Harness::Agy => {}
        other @ (Harness::Codex | Harness::Pi) => return Err(Refused::Harness(other)),
    }
    if marks.contains(&Mark::ParentConversation) {
        return Err(Refused::Subagent);
    }
    if !session.is_managed() {
        return Err(Refused::NotAdopted);
    }
    if session.goes_on_elsewhere() || session.copy().is_some() {
        return Err(Refused::InBackground);
    }
    Ok(id)
}

/// A summary that can stand in the prompt of an agent. ono-worker checks the same, and both
/// have to agree on specs/report-summaries.json.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary(String);

/// Which rule a summary broke, so that the model can write another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadSummary {
    Blank,
    TooLong(usize),
    Control(char),
    Direction(char),
}
impl fmt::Display for BadSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blank => write!(f, "the summary is blank"),
            Self::TooLong(length) => write!(
                f,
                "the summary has {length} characters, and at most {LONGEST} are allowed"
            ),
            Self::Control(c) => write!(
                f,
                "the summary has the control character U+{:04X}",
                u32::from(*c)
            ),
            Self::Direction(c) => write!(
                f,
                "the summary has U+{:04X}, which changes the direction of text",
                u32::from(*c)
            ),
        }
    }
}

impl Summary {
    /// Breaks in a row become one space. That comes first, so the rest is about what is kept.
    pub fn new(given: &str) -> Result<Self, BadSummary> {
        let mut kept = String::with_capacity(given.len());
        let mut after_break = false;
        for c in given.chars() {
            let is_break = matches!(c, '\t' | '\n' | '\r' | '\u{2028}' | '\u{2029}');
            if !is_break {
                kept.push(c);
            } else if !after_break {
                kept.push(' ');
            }
            after_break = is_break;
        }
        if let Some(c) = kept.chars().find(|c| c.is_control()) {
            return Err(BadSummary::Control(c));
        }
        if let Some(c) = kept.chars().find(|c| changes_direction(*c)) {
            return Err(BadSummary::Direction(c));
        }
        if kept.chars().all(char::is_whitespace) {
            return Err(BadSummary::Blank);
        }
        match kept.chars().count() {
            length if length > LONGEST => Err(BadSummary::TooLong(length)),
            _ => Ok(Self(kept)),
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn changes_direction(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `given` and `kept` are repeated so many times.
    #[derive(Deserialize)]
    struct Case {
        why: String,
        given: String,
        kept: Option<String>,
        #[serde(default = "once")]
        times: usize,
    }
    fn once() -> usize {
        1
    }

    #[test]
    fn a_summary_is_kept_or_refused_as_ono_worker_does_it() {
        let cases = include_str!("../../../specs/report-summaries.json");
        let cases: Vec<Case> = serde_json::from_str(cases).unwrap();
        assert!(cases.iter().any(|c| c.kept.is_none()));
        for case in cases {
            let summary = Summary::new(&case.given.repeat(case.times)).ok();
            let expected = case.kept.map(|kept| kept.repeat(case.times));
            let kept = summary.as_ref().map(Summary::as_str);
            assert_eq!(kept, expected.as_deref(), "{}", case.why);
            // What is kept stays as it is if somebody checks it again.
            if let Some(summary) = summary {
                assert_eq!(Summary::new(summary.as_str()), Ok(summary), "{}", case.why);
            }
        }
    }

    #[test]
    fn a_refusal_names_the_rule_and_repeats_none_of_the_text() {
        let why = |given: &str| Summary::new(given).unwrap_err().to_string();
        assert_eq!(why("\n"), "the summary is blank");
        assert_eq!(
            why(&"🔥".repeat(301)),
            "the summary has 301 characters, and at most 300 are allowed"
        );
        assert_eq!(
            why("secret\u{1b}[31m"),
            "the summary has the control character U+001B"
        );
        assert_eq!(
            why("secret\u{202e}"),
            "the summary has U+202E, which changes the direction of text"
        );
    }

    #[test]
    fn only_a_parent_marks_a_subagent_of_agy() {
        for (key, mark) in [
            (
                "antigravity.google/conversation_id",
                Some(Mark::Conversation),
            ),
            (
                "antigravity.google/root_conversation_id",
                Some(Mark::RootConversation),
            ),
            (
                "antigravity.google/parent_conversation_id",
                Some(Mark::ParentConversation),
            ),
            ("parent_conversation_id", Some(Mark::ParentConversation)),
            ("claudecode/toolUseId", None),
            ("progressToken", None),
        ] {
            assert_eq!(Mark::of(key), mark, "{key}");
        }
    }
}
