//! Select lines by their original offsets within one frozen part. Keep no
//! message text and put no branch decisions in the caller's cursor.
use crate::event::Harness;
use crate::history::{
    Transcript,
    lines::{Forward, LINE},
    record::{self, Record, is, text},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io,
};

const BYTES: u64 = 16 * 1024 * 1024;
const LINES: usize = 65_536;

#[derive(Default)]
pub(super) struct Branch {
    active: Option<HashSet<u64>>,
    pub partial: bool,
    pub rewound: bool,
}

impl Branch {
    pub fn contains(&self, at: u64) -> bool {
        self.active.as_ref().is_none_or(|lines| lines.contains(&at))
    }

    pub fn of(source: &Transcript<'_>) -> io::Result<Self> {
        if source.harness == Harness::Codex {
            // A rewind starts a new file. Its ordinal continues where the
            // old suffix started. The shared prefix isn't in this file.
            let mut lines = Forward::new(source.file, 0, source.end.min(LINE as u64 + 1));
            let head = lines
                .next()?
                .and_then(|line| serde_json::from_slice::<Value>(line.text?).ok());
            let continued = head.is_some_and(|head| {
                head["ordinal"].as_u64().is_some_and(|n| n > 0)
                    || !head["payload"]["history_base"].is_null()
                    || !head["history_base"].is_null()
            });
            return Ok(Self {
                active: None,
                partial: continued,
                rewound: continued,
            });
        }

        // Do not scan a suffix and assume it has all the evidence. An
        // unresolved link anywhere leaves every page in physical order.
        let unknown = Self {
            partial: true,
            ..Self::default()
        };
        if source.end - source.begin > BYTES {
            return Ok(unknown);
        }
        let mut lines = Forward::new(source.file, source.begin, source.end);
        let mut tree = Tree {
            at_adoption: source.begin != 0,
            ..Tree::default()
        };
        let mut count = 0;
        while let Some(line) = lines.next()? {
            count += 1;
            if count > LINES {
                return Ok(unknown);
            }
            let Some(entry) = line
                .text
                .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            else {
                return Ok(unknown);
            };
            if tree.enter(source.harness, line.at, &entry).is_none() {
                return Ok(unknown);
            }
        }
        Ok(tree.finish())
    }
}

// Each link names a strictly earlier entry, so a walk cannot cycle. Retain
// the other paths until the last entry is known. Pi can return to one.
#[derive(Default)]
struct Tree {
    entries: Vec<(u64, Option<usize>)>,
    ids: HashMap<String, usize>,
    steps: Vec<(u64, usize)>,
    at_adoption: bool,
    external: Option<String>,
    last_said: Option<usize>,
}

impl Tree {
    fn enter(&mut self, harness: Harness, at: u64, line: &Value) -> Option<()> {
        let kind = text(line, "type")?;
        let index = self.entries.len();
        let previous = index.checked_sub(1);
        let parent = match harness {
            Harness::Pi if kind == "session" && at == 0 => return Some(()),
            Harness::Pi => {
                let parent = self.parent(line.get("parentId")?)?;
                self.remember(text(line, "id")?, index)?;
                parent
            }
            Harness::Claude => {
                if is(line, "isSidechain") {
                    return Some(());
                }
                // Ignore side records like last-prompt and api-request-blob.
                // A system entry with a UUID can itself be a branch point.
                if line.get("uuid").is_none()
                    && !matches!(kind, "user" | "assistant" | "attachment")
                {
                    return Some(());
                }
                // A compact boundary has a null parent. Parallel tools and
                // their results can be siblings. Only a new human prompt
                // selects a different prefix of this conversation.
                let prompt = kind == "user"
                    && matches!(record::claude(line), Record::Prompt(p) if p.is_persons);
                // Adoption can catch a turn in progress. Its first link
                // names the boundary even when it belongs to a reply.
                let link = line.get("parentUuid");
                let parent = if prompt || self.at_adoption && link.is_some() {
                    let linked = self.parent(link?)?;
                    // A link past only housekeeping or parallel results
                    // doesn't give up anything that was said.
                    if prompt && self.last_said > linked {
                        linked
                    } else {
                        previous
                    }
                } else {
                    previous
                };
                let reply = kind == "assistant"
                    && !is(line, "isVirtual")
                    && !is(line, "isMeta")
                    && !is(line, "isCompactSummary");
                let aside =
                    kind == "attachment" && matches!(record::claude(line), Record::Aside(_));
                if prompt || reply || aside {
                    self.last_said = Some(index);
                }
                self.remember(text(line, "uuid")?, index)?;
                parent
            }
            Harness::Agy => {
                let step = line["step_index"].as_u64()?;
                while self.steps.pop_if(|(n, _)| *n >= step).is_some() {}
                let parent = self.steps.last().map(|&(_, i)| i);
                self.steps.push((step, index));
                parent
            }
            Harness::Codex => return None,
        };
        self.entries.push((at, parent));
        Some(())
    }

    fn remember(&mut self, id: &str, index: usize) -> Option<()> {
        if id.is_empty()
            || self.external.as_deref() == Some(id)
            || self.ids.insert(id.to_owned(), index).is_some()
        {
            return None;
        }
        Some(())
    }

    // Only an explicit null is a root. At adoption the first link may
    // name the entry immediately outside our part. Never read across it.
    fn parent(&mut self, parent: &Value) -> Option<Option<usize>> {
        let first = std::mem::take(&mut self.at_adoption);
        if parent.is_null() {
            return Some(None);
        }
        let id = parent.as_str().filter(|id| !id.is_empty())?;
        if first && !self.ids.contains_key(id) {
            self.external = Some(id.to_owned());
        }
        if self.external.as_deref() == Some(id) {
            return Some(None);
        }
        self.ids.get(id).copied().map(Some)
    }

    fn finish(self) -> Branch {
        let mut active = HashSet::new();
        let mut cursor = self.entries.last();
        while let Some(&(at, parent)) = cursor {
            active.insert(at);
            cursor = parent.and_then(|i| self.entries.get(i));
        }
        let rewound = active.len() != self.entries.len();
        Branch {
            active: rewound.then_some(active),
            rewound,
            partial: false,
        }
    }
}
