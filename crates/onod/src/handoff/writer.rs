//! A write needs both the process that started the caller and a sign from
//! the harness (RFD 0017 §3). This is independent of reports, ordinary hook
//! attribution and the conversation used for assignment injection.
use crate::{
    caller::{self, Caller, Roots},
    delivery::Session,
    log::Log,
    process::ProcessIdentity,
};
use ono_harnesses::{
    event::Harness,
    handoff::{Note, Sign, ThreadEvent, Tool, Write},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

/// Time from the first observation, including sleep. Neither a duplicate nor
/// a conflicting hook extends it.
const VALID_MS: u64 = 30_000;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct Words(BTreeMap<String, Word>);

#[derive(Clone, Deserialize, Serialize)]
struct Word {
    root: ProcessIdentity,
    until: u64,
    // None for a refusal or a spent ID. Keep both until the deadline.
    grant: Option<(Tool, String)>,
}

impl Words {
    fn fresh(&mut self, root: ProcessIdentity, now: u64) -> &mut BTreeMap<String, Word> {
        self.0
            .retain(|_, word| word.root == root && now < word.until);
        &mut self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
enum Origin {
    Startup,
    Fork,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct Threads {
    latest: Option<String>,
    origins: BTreeMap<String, Origin>,
}

impl Threads {
    pub(crate) fn empty(&self) -> bool {
        self.latest.is_none() && self.origins.is_empty()
    }

    fn observe(&mut self, thread: String, event: ThreadEvent) {
        match event {
            ThreadEvent::Startup => {
                // A fork stays a fork, even in the face of conflicting evidence.
                self.origins
                    .entry(thread.clone())
                    .or_insert(Origin::Startup);
            }
            ThreadEvent::Fork => {
                self.origins.insert(thread.clone(), Origin::Fork);
            }
            ThreadEvent::Resume | ThreadEvent::Prompt => {}
        }
        self.latest = Some(thread);
    }

    fn allows(&self, thread: &str) -> bool {
        self.latest.as_deref() == Some(thread) && self.origins.get(thread) == Some(&Origin::Startup)
    }

    pub(crate) fn inherit(&mut self, inherited: Inherited) {
        // The successor still has to send its own hook.
        self.origins.insert(inherited.thread, inherited.origin);
    }
}

/// Only what the previous tab knew about the thread actually launched.
/// Kept in the pending open in case the predecessor is forgotten meanwhile.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Inherited {
    thread: String,
    origin: Origin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenedBy {
    Worker,
    Person,
}

pub fn inherit(log: &Log, by: OpenedBy, previous: &str, thread: &str) -> Option<Inherited> {
    let session = log.session(previous).ok()?;
    if by == OpenedBy::Person || session.harness() != Harness::Codex || !session.ended() {
        return None;
    }
    Some(Inherited {
        thread: thread.to_owned(),
        origin: *session.threads.origins.get(thread)?,
    })
}

fn eligible(session: &Session) -> bool {
    !session.ended()
        && session.is_managed()
        && !session.goes_on_elsewhere()
        && session.copy().is_none()
}

/// An unrecognized or indirect hook says nothing about the writer. This
/// does not prevent the event from serving other purposes in the engine.
pub fn hear(log: &mut Log, roots: &Roots, caller: &Caller, note: Note, now: u64) -> io::Result<()> {
    let Ok(tab) = caller::started_by(caller, roots) else {
        return Ok(());
    };
    let session = log.session(tab)?;
    if !eligible(session) {
        return Ok(());
    }
    match (session.harness(), note) {
        (
            Harness::Claude,
            Note::Claude {
                tool,
                tool_use_id,
                conversation,
                subagent,
            },
        ) => {
            let Some(&root) = roots.get(tab) else {
                return Ok(());
            };
            log.remember(tab, |s| {
                let words = s.words.fresh(root, now);
                let grant = (!subagent).then_some((tool, conversation));
                words
                    .entry(tool_use_id)
                    .and_modify(|word| {
                        if word.grant != grant {
                            word.grant = None;
                        }
                    })
                    .or_insert(Word {
                        root,
                        until: now.saturating_add(VALID_MS),
                        grant,
                    });
            })
        }
        (Harness::Codex, Note::Codex { thread, event }) => {
            if matches!(event, ThreadEvent::Prompt | ThreadEvent::Resume)
                && session.threads.latest.as_ref() == Some(&thread)
            {
                return Ok(());
            }
            log.update(tab, |s| {
                s.threads.observe(thread, event);
                Ok(())
            })
        }
        _ => Ok(()),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Writer {
    pub session: String,
    pub first: String,
    pub conversation: String,
    pub tool: Tool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NoTab,
    Ineligible,
    UnknownFirst,
    NoSign,
}

/// Under the engine lock, before examining the arguments. Even an operation
/// that is about to be refused or recognized as a repeat needs a fresh sign.
pub fn check(
    log: &mut Log,
    roots: &Roots,
    caller: &Caller,
    write: Write,
    now: u64,
) -> io::Result<Result<Writer, Refused>> {
    let Ok(tab) = caller::started_by(caller, roots) else {
        return Ok(Err(Refused::NoTab));
    };
    let session = log.session(tab)?;
    if !eligible(session) {
        return Ok(Err(Refused::Ineligible));
    }
    let conversation = match (session.harness(), write.sign) {
        (Harness::Claude, Sign::Claude { tool_use_id }) => {
            let Some(&root) = roots.get(tab) else {
                return Ok(Err(Refused::NoTab));
            };
            let mut found = None;
            log.remember(tab, |s| {
                let words = s.words.fresh(root, now);
                if let Some(word) = words.get_mut(&tool_use_id)
                    && let Some((tool, conversation)) = word.grant.take()
                    && tool == write.tool
                {
                    found = Some(conversation);
                }
            })?;
            found
        }
        (Harness::Codex, Sign::Codex { thread_id }) => {
            session.threads.allows(&thread_id).then_some(thread_id)
        }
        _ => None,
    };
    let Some(conversation) = conversation else {
        return Ok(Err(Refused::NoSign));
    };
    let Some(first) = log.first_session(tab)? else {
        return Ok(Err(Refused::UnknownFirst));
    };
    Ok(Ok(Writer {
        session: tab.into(),
        first,
        conversation,
        tool: write.tool,
    }))
}
