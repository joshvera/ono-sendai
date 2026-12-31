//! A pass keeps only the current session's new lines in memory. Discovery
//! groups by the reader's identity, never by a file name supplied in text.
use crate::{
    Record, Result,
    files::{self, Input, Stamp},
    parts,
    read::{self, Cursor, Position, Scan},
};
use ono_harnesses::{
    event::Harness,
    history::{full::About, redact::Secrets},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
};

#[derive(Default)]
pub(crate) struct Memory {
    pub secrets: Secrets,
    cursors: HashMap<PathBuf, Cursor>,
}

pub(crate) struct Skipped {
    stamp: Stamp,
    waiting: bool,
}

/// The writer may stop between jobs without keeping uncommitted inputs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Point {
    Reading,
    Gathered,
    Cleaned,
    Stored,
}

type Poll<'a> = dyn FnMut(&Record, Point) -> Result<()> + 'a;

struct Group {
    parent: Option<String>,
    inputs: Vec<Input>,
    changed: bool,
}

// A partially committed source has no settled file identity. This also
// distinguishes a result that still needs to be resumed from a finished one.
const INCOMPLETE: Stamp = Stamp {
    size: 0,
    mtime: i64::MIN,
};

struct Source {
    id: i64,
    name: String,
    position: Position,
    path: PathBuf,
    stamp: Stamp,
}

struct Pending {
    input: Input,
    scan: Scan,
    about: About,
}

impl Record {
    pub fn pass(&mut self) -> Result<()> {
        self.pass_with(&mut |_, _| Ok(()))
    }

    pub fn pass_with(&mut self, poll: &mut Poll<'_>) -> Result<()> {
        self.progress.folder_lookup_errors = 0;
        self.progress.waiting_for_parent = 0;
        self.progress.last_error = None;
        let result = self.copy_files(poll);
        if let Err(e) = &result {
            self.progress.last_error = Some(e.to_string());
        } else {
            self.progress.passes += 1;
        }
        result
    }

    fn copy_files(&mut self, poll: &mut Poll<'_>) -> Result<()> {
        if self.pending_delete {
            self.recover()?;
        }
        if self.progress.waiting_for_readers {
            self.checkpoint()?;
        }
        let inputs = self.roots.list()?;
        let present: HashSet<_> = inputs.iter().map(|i| &i.path).collect();
        self.skipped.retain(|path, _| present.contains(path));
        for memory in self.sessions.values_mut() {
            memory.cursors.retain(|path, _| present.contains(path));
        }
        let mut groups: HashMap<String, Group> = HashMap::new();
        let mut newest = Vec::new();
        self.progress.behind = inputs.len();
        for input in inputs {
            poll(self, Point::Reading)?;
            self.progress.behind -= 1;
            if let Some(skip) = self
                .skipped
                .get(&input.path)
                .filter(|s| s.stamp == input.stamp)
            {
                self.progress.waiting_for_parent += usize::from(skip.waiting);
                continue;
            }
            self.skipped.remove(&input.path);
            let stored: Option<(String, Option<String>)> = self
                .db
                .query_row(
                    "SELECT s.name,s.parent FROM source f JOIN session s ON f.session=s.id
                 WHERE f.path=? AND f.size=? AND f.mtime=? ORDER BY f.id DESC LIMIT 1",
                    params![
                        input.path.as_os_str().as_bytes(),
                        input.stamp.size,
                        input.stamp.mtime
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let changed = stored.is_none();
            let (name, parent) = if let Some(known) = stored {
                known
            } else {
                let about = if let Some(a) = input.result_about() {
                    Some(a)
                } else {
                    read::scan(&input, None, true, &mut || poll(self, Point::Reading))?
                        .about(&input)
                };
                let Some(about) = about else {
                    self.progress.waiting_for_parent += 1;
                    self.skip(&input, true);
                    continue;
                };
                let prefix = files::prefix(input.harness);
                (
                    format!("{prefix}-{}", about.session),
                    about.parent.map(|id| format!("{prefix}-{id}")),
                )
            };
            let group = groups.entry(name.clone()).or_insert_with(|| {
                newest.push(name);
                Group {
                    parent: parent.clone(),
                    inputs: vec![],
                    changed: false,
                }
            });
            if group.parent != parent {
                return Err("inconsistent session parent".into());
            }
            group.changed |= changed;
            group.inputs.push(input);
        }
        self.progress.behind = groups.values().filter(|g| g.changed).count();
        // A child cannot be copied before a present parent has had its turn.
        // Walk up explicitly, so even a cyclic input cannot exhaust the stack.
        for name in newest {
            let mut stack = Vec::new();
            let mut next = Some(name);
            while let Some(name) = next {
                let Some(group) = groups.remove(&name) else {
                    break;
                };
                next = group.parent.clone();
                stack.push((name, group));
            }
            while let Some((name, group)) = stack.pop() {
                if !group.changed {
                    continue;
                }
                if self.forgotten(&name)? {
                    for input in &group.inputs {
                        self.skip(input, false);
                    }
                } else if group
                    .parent
                    .as_deref()
                    .map(|p| self.forgotten(p))
                    .transpose()?
                    .unwrap_or(false)
                {
                    self.inherit_forget(&name)?;
                    for input in &group.inputs {
                        self.skip(input, false);
                    }
                } else {
                    self.copy_session(&name, group, poll)?;
                }
                self.progress.behind -= 1;
            }
        }
        Ok(())
    }

    fn skip(&mut self, input: &Input, waiting: bool) {
        self.skipped.insert(
            input.path.clone(),
            Skipped {
                stamp: input.stamp,
                waiting,
            },
        );
    }

    fn copy_session(&mut self, name: &str, group: Group, poll: &mut Poll<'_>) -> Result<()> {
        // Taking, rather than borrowing, makes every early exit discard staged
        // secrets and cursors, including an interruption while gathering.
        let mut memory = self.sessions.remove(name).unwrap_or_default();
        let mut sources = load_sources(&self.db, name)?;
        let present: HashMap<_, _> = group
            .inputs
            .iter()
            .map(|i| (i.path.clone(), i.stamp))
            .collect();
        let mut batch = Vec::new();
        let mut found = false;
        let mut fresh = false;
        let mut additions = Vec::new();
        // If two copies diverge, the first can claim their shared cursor.
        // Retain both prefixes until we can tell which needs a new source.
        let multiple = group.inputs.iter().filter(|i| i.result.is_none()).count() > 1;
        for input in group.inputs {
            // Results are immutable once complete. A different length is
            // conclusive. A change of path or time alone is not.
            if let Some(file) = &input.result
                && sources.iter().any(|s| {
                    s.name == *file && s.stamp != INCOMPLETE && s.position.bytes != input.stamp.size
                })
            {
                self.skip(&input, false);
                continue;
            }
            let previous = memory.cursors.remove(&input.path).filter(|c| {
                (!multiple || c.stamp == input.stamp)
                    && sources
                        .iter()
                        .any(|s| s.path == input.path && s.position == c.position)
            });
            let mut scan = read::scan(&input, previous, false, &mut || poll(self, Point::Reading))?;
            let Some(about) = scan.about(&input) else {
                return Err("session identity disappeared".into());
            };
            let prefix = files::prefix(input.harness);
            if format!("{prefix}-{}", about.session) != name
                || about.parent.as_ref().map(|p| format!("{prefix}-{p}")) != group.parent
            {
                return Err("session changed during copy".into());
            }
            // First gather previously stored prefixes, then the new material
            // from every source. A result is always read as a whole.
            let old = matching(&sources, &input, &scan);
            if let Some(stored) = old {
                if input.result.is_some() && !scan.contains(stored.position) {
                    if stored.stamp == INCOMPLETE {
                        return Err("incomplete long result was rewritten".into());
                    }
                    // Equal length, different bytes. A replacement cannot
                    // change either the record or the names we gather.
                    self.skip(&input, false);
                    continue;
                }
                scan.resume(stored.position)?;
            }
            let lines = old
                .map_or(0, |s| s.position.lines)
                .saturating_sub(scan.start.lines);
            let split = if input.result.is_some() && lines != scan.cursor.position.lines {
                0
            } else {
                scan.offset(lines)?
            };
            gather(
                &mut memory.secrets,
                input.result.is_some(),
                &scan.text[..split],
                &mut || poll(self, Point::Reading),
            )?;
            fresh |= split < scan.text.len();
            additions.push(split);
            batch.push(Pending { input, scan, about });
        }
        for (pending, split) in batch.iter().zip(additions) {
            found |= gather(
                &mut memory.secrets,
                pending.input.result.is_some(),
                &pending.scan.text[split..],
                &mut || poll(self, Point::Reading),
            )?;
        }
        poll(self, Point::Gathered)?;
        if fresh && !sources.is_empty() && (found || self.older(name)?) {
            parts::clean(&mut self.db, name, &mut memory.secrets)?;
            self.checkpoint()?;
            poll(self, Point::Cleaned)?;
        }
        // Prefer the longest copy. At equal length keep the recorded path.
        batch.sort_by_key(|p| {
            let current = sources
                .iter()
                .any(|s| s.path == p.input.path && s.position == p.scan.cursor.position);
            (std::cmp::Reverse(p.scan.cursor.position.lines), !current)
        });
        let mut chosen = HashSet::new();
        let mut duplicates = HashSet::new();
        for (index, p) in batch.iter().enumerate() {
            if p.input.result.is_none()
                && batch[..index]
                    .iter()
                    .any(|q| q.scan.cursor.begins_with(p.scan.cursor.position))
            {
                duplicates.insert(p.input.path.clone());
            }
        }
        for p in batch {
            let original = matching(&sources, &p.input, &p.scan);
            if duplicates.contains(&p.input.path) || original.is_some_and(|s| !chosen.insert(s.id))
            {
                self.skip(&p.input, false);
                continue;
            }
            if let Some(source) = original
                && source.position == p.scan.cursor.position
                && source.path != p.input.path
                && present.get(&source.path) == Some(&source.stamp)
            {
                self.skip(&p.input, false);
                continue;
            }
            let serial = sources.iter().filter(|s| !s.name.ends_with(".txt")).count();
            let source = self.store(name, &p, original, serial, &memory.secrets, poll)?;
            if let Some(source) = source {
                sources.retain(|s| s.id != source.id);
                chosen.insert(source.id);
                sources.push(source);
            }
            memory.cursors.insert(p.input.path, p.scan.cursor);
        }
        self.sessions.insert(name.to_owned(), memory);
        Ok(())
    }

    fn metadata(
        &mut self,
        p: &Pending,
        name: &str,
        parent: Option<&str>,
    ) -> Result<(Option<String>, Option<String>)> {
        let inherited = |id: &str| -> Result<Option<(Option<String>, Option<String>)>> {
            Ok(self
                .db
                .query_row(
                    "SELECT folder,repository FROM session WHERE name=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        };
        if let Some((Some(folder), repo)) = inherited(name)? {
            return Ok((Some(folder), repo));
        }
        let mut folder = p.about.folder.clone();
        if folder.is_none() && p.input.harness == Harness::Agy {
            match self.roots.agy_folder(&p.about.session) {
                Ok(value) => folder = value,
                Err(_) => self.progress.folder_lookup_errors += 1,
            }
        }
        if let Some(folder) = folder {
            return Ok((
                folder.to_str().map(String::from),
                files::repository(&folder),
            ));
        }
        if let Some(parent) = parent
            && let Some(value) = inherited(parent)?
        {
            return Ok(value);
        }
        Ok((None, None))
    }

    fn store(
        &mut self,
        name: &str,
        p: &Pending,
        prior: Option<&Source>,
        serial: usize,
        secrets: &Secrets,
        poll: &mut Poll<'_>,
    ) -> Result<Option<Source>> {
        let parent = p
            .about
            .parent
            .as_ref()
            .map(|id| format!("{}-{id}", files::prefix(p.input.harness)));
        let parent = parent.as_deref();
        let mut position = prior.map(|s| s.position).unwrap_or_default();
        let source_name = prior
            .map(|s| s.name.clone())
            .or_else(|| p.input.result.clone())
            .unwrap_or_else(|| serial.to_string());
        let mut source = prior.map(|s| s.id);
        if p.scan.cursor.position.lines == 0 && prior.is_none() {
            return Ok(None);
        }
        if position == p.scan.cursor.position
            && prior.is_some_and(|s| s.path == p.input.path && s.stamp == p.input.stamp)
        {
            return Ok(None);
        }
        let result = p.input.result.is_some();
        let mut n = position
            .lines
            .checked_sub(p.scan.start.lines)
            .ok_or("file cursor is ahead of record")?;
        let offset = p.scan.offset(n)?;
        let text = &p.scan.text[offset..];
        let redacted = if result {
            Some(secrets.redact_text(&p.scan.text))
        } else {
            None
        };
        let mut lines = redacted
            .as_deref()
            .unwrap_or(text)
            .split_terminator('\n')
            .skip(if result { n } else { 0 });
        let mut ready = std::collections::VecDeque::new();
        let (folder, repository) = self.metadata(p, name, parent)?;
        let mut first = true;
        loop {
            let mut bytes = 0;
            while ready.len() < parts::LINES && bytes < parts::BYTES {
                let Some(line) = lines.next() else {
                    break;
                };
                bytes += line.len() + 1;
                ready.push_back(if result {
                    line.to_owned()
                } else {
                    secrets.redact_line(line).into_owned()
                });
            }
            let tx = self.db.transaction()?;
            if first {
                let started = p.about.started.map(|t| t.millis());
                let session:i64=tx.query_row(
                    "INSERT INTO session(name,harness,parent,folder,repository,branch,started,more_secrets)
                     VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(name) DO UPDATE SET
                     folder=coalesce(session.folder,excluded.folder),repository=coalesce(session.repository,excluded.repository),
                     branch=coalesce(session.branch,excluded.branch), more_secrets=session.more_secrets OR excluded.more_secrets,
                     started=CASE WHEN session.started IS NULL OR session.started>excluded.started THEN excluded.started ELSE session.started END
                     WHERE session.parent IS excluded.parent RETURNING id",
                    params![name,files::prefix(p.input.harness),parent,folder,repository,p.about.branch,started,secrets.has_more()],
                    |r|r.get(0))?;
                if folder.is_some() {
                    tx.execute("WITH RECURSIVE children(name) AS (VALUES(?1) UNION
                        SELECT s.name FROM session s JOIN children c ON s.parent=c.name WHERE s.folder IS NULL)
                        UPDATE session SET folder=?2,repository=?3 WHERE folder IS NULL AND name IN children",
                        params![name,folder,repository])?;
                }
                if source.is_none() {
                    source = Some(tx.query_row(
                        "INSERT INTO source(session,name,path,size,mtime,lines,bytes,hash,unknown)
                        VALUES(?,?,?,0,0,0,0,?,0) RETURNING id",
                        params![
                            session,
                            source_name,
                            p.input.path.as_os_str().as_bytes(),
                            position.hash
                        ],
                        |r| r.get(0),
                    )?);
                }
                first = false;
            }
            let id = source.ok_or("missing source")?;
            let count = if ready.is_empty() {
                0
            } else {
                parts::append(&tx, id, position.lines, ready.make_contiguous())?
            };
            n += count;
            let end = if count == 0 {
                position
            } else {
                *p.scan.ends.get(n - 1).ok_or("different line count")?
            };
            let finished = end == p.scan.cursor.position;
            if count == 0 && !finished {
                return Err("source did not advance".into());
            }
            let stamp = if finished { p.input.stamp } else { INCOMPLETE };
            if tx.execute(
                "UPDATE source SET lines=?,bytes=?,hash=?,unknown=?,path=?,size=?,mtime=?
                 WHERE id=? AND lines=? AND bytes=? AND hash=?",
                params![
                    end.lines,
                    end.bytes,
                    end.hash,
                    end.unknown,
                    p.input.path.as_os_str().as_bytes(),
                    stamp.size,
                    stamp.mtime,
                    id,
                    position.lines,
                    position.bytes,
                    position.hash
                ],
            )? != 1
            {
                return Err("record moved during copy".into());
            }
            tx.commit()?;
            ready.drain(..count);
            poll(self, Point::Stored)?;
            if finished {
                return Ok(Some(Source {
                    id,
                    name: source_name,
                    position: end,
                    path: p.input.path.clone(),
                    stamp,
                }));
            }
            position = end;
        }
    }
}

fn matching<'a>(sources: &'a [Source], input: &Input, scan: &Scan) -> Option<&'a Source> {
    sources
        .iter()
        .filter(|s| match &input.result {
            Some(file) => file == &s.name,
            None => !s.name.ends_with(".txt") && scan.contains(s.position),
        })
        .max_by_key(|s| (s.position.lines, s.path == input.path))
}

fn load_sources(db: &Connection, name: &str) -> Result<Vec<Source>> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    Ok(db
        .prepare(
            "SELECT f.id,f.name,f.lines,f.bytes,f.hash,f.unknown,f.path,f.size,f.mtime
        FROM source f JOIN session s ON s.id=f.session WHERE s.name=? ORDER BY f.id",
        )?
        .query_map([name], |r| {
            Ok(Source {
                id: r.get(0)?,
                name: r.get(1)?,
                position: Position {
                    lines: r.get(2)?,
                    bytes: r.get(3)?,
                    hash: r.get(4)?,
                    unknown: r.get(5)?,
                },
                path: PathBuf::from(OsString::from_vec(r.get(6)?)),
                stamp: Stamp {
                    size: r.get(7)?,
                    mtime: r.get(8)?,
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn gather(
    secrets: &mut Secrets,
    result: bool,
    text: &str,
    poll: &mut dyn FnMut() -> Result<()>,
) -> Result<bool> {
    if result {
        return Ok(secrets.gather_text(text));
    }
    let mut new = false;
    let mut budget = 0;
    for line in text.split_terminator('\n') {
        new |= secrets.gather_line(line);
        budget += line.len() + 1;
        if budget >= parts::BYTES {
            poll()?;
            budget = 0;
        }
    }
    Ok(new)
}
