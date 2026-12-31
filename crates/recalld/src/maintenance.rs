use crate::{Record, Result, copy::concerns_all, files, parts};
use ono_harnesses::history::redact::RULES;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

#[derive(Serialize, Deserialize, Debug)]
pub struct Family {
    pub recorded: bool,
    pub names: Vec<String>,
    pub paths: Vec<String>,
}

fn hash(name: &str) -> [u8; 32] {
    Sha256::digest(name).into()
}

impl Record {
    pub(crate) fn forgotten(&self, name: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM forgotten WHERE hash=?)",
            [hash(name)],
            |r| r.get(0),
        )?)
    }

    fn family_names(&self, root: &str) -> Result<Vec<String>> {
        Ok(self
            .db
            .prepare(
                "WITH RECURSIVE tree(name) AS (
            VALUES(?) UNION SELECT s.name FROM session s JOIN tree t ON s.parent=t.name)
            SELECT name FROM tree",
            )?
            .query_map([root], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn family(&self, name: &str) -> Result<Family> {
        if !name.split_once('-').is_some_and(|(h, id)| {
            matches!(h, "claude" | "codex" | "pi" | "agy")
                && (files::valid_id(id)
                    || h == "claude"
                        && id
                            .split_once('.')
                            .is_some_and(|(a, b)| files::valid_id(a) && files::valid_id(b)))
        }) {
            return Err("expected a harness, a hyphen and a session ID".into());
        }
        let mut seen = HashSet::new();
        let mut top = name.to_owned();
        let mut recorded = false;
        loop {
            if !seen.insert(top.clone()) {
                return Err("cycle in session parents".into());
            }
            let row: Option<Option<String>> = self
                .db
                .query_row("SELECT parent FROM session WHERE name=?", [&top], |r| {
                    r.get(0)
                })
                .optional()?;
            recorded |= row.is_some();
            let Some(parent) = row.flatten() else {
                break;
            };
            top = parent;
        }
        if top != name {
            return Err(format!("forget the whole family with recalld forget {top}").into());
        }
        let names = self.family_names(name)?;
        let mut paths = Vec::new();
        let mut query = self.db.prepare(
            "SELECT path FROM source WHERE session=(SELECT id FROM session WHERE name=?)",
        )?;
        for id in &names {
            for path in query.query_map([id], |r| r.get::<_, Vec<u8>>(0))? {
                paths.push(
                    PathBuf::from(OsString::from_vec(path?))
                        .display()
                        .to_string(),
                );
            }
        }
        Ok(Family {
            recorded,
            names,
            paths,
        })
    }

    pub fn forget(&mut self, name: &str) -> Result<()> {
        self.forget_with(name, &mut |_| Ok(()))
    }
    pub fn forget_with(
        &mut self,
        name: &str,
        progress: &mut dyn FnMut(&Self) -> Result<()>,
    ) -> Result<()> {
        let family = self.family(name)?;
        self.erase(&family.names, progress)?;
        self.wait_for_checkpoint(progress)
    }

    pub(crate) fn inherit_forget(&mut self, name: &str) -> Result<()> {
        self.erase(&self.family_names(name)?, &mut |_| Ok(()))?;
        self.checkpoint()?;
        Ok(())
    }

    fn erase(
        &mut self,
        names: &[String],
        progress: &mut dyn FnMut(&Self) -> Result<()>,
    ) -> Result<()> {
        for name in names {
            self.sessions.remove(name);
        }
        // Even a duplicate or a file that is still waiting must be checked anew.
        self.skipped.clear();
        let tx = self.db.transaction()?;
        for name in names {
            tx.execute(
                "INSERT OR IGNORE INTO forgotten(hash) VALUES(?)",
                [hash(name)],
            )?;
        }
        tx.commit()?;
        self.pending_delete = true;
        progress(self)?;
        self.delete(names)?;
        self.pending_delete = false;
        Ok(())
    }

    fn delete(&mut self, names: &[String]) -> Result<()> {
        self.log_has_old_text = true;
        let tx = self.db.transaction()?;
        for name in names {
            tx.execute("DELETE FROM session WHERE name=?", [name])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn recover(&mut self) -> Result<()> {
        let mut pending = Vec::new();
        {
            let mut stmt = self.db.prepare("SELECT name FROM session")?;
            for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                let name = row?;
                if self.forgotten(&name)? {
                    pending.push(name);
                }
            }
        }
        if !pending.is_empty() {
            self.delete(&pending)?;
        }
        self.pending_delete = false;
        self.wait_for_checkpoint(&mut |_| Ok(()))
    }

    fn wait_for_checkpoint(&mut self, progress: &mut dyn FnMut(&Self) -> Result<()>) -> Result<()> {
        while !self.checkpoint()? {
            progress(self)?;
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(())
    }

    /// A committed deletion is not a completed request while an older snapshot
    /// pins the WAL. The socket worker waits for true before replying.
    pub fn checkpoint(&mut self) -> Result<bool> {
        let (busy, left, copied): (i64, i64, i64) =
            self.db
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
        if left < 0 {
            return Err("record.db is not in WAL mode".into());
        }
        let is_empty = busy == 0 && left == copied;
        self.progress.waiting_for_readers = !is_empty;
        self.log_has_old_text &= !is_empty;
        Ok(is_empty)
    }

    pub(crate) fn older(&self, name: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM part p JOIN source f ON p.source=f.id
            JOIN session s ON f.session=s.id WHERE s.name=? AND p.rules<?)",
            params![name, RULES],
            |r| r.get(0),
        )?)
    }

    pub fn redact(&mut self, between: &mut dyn FnMut(&Self) -> Result<()>) -> Result<usize> {
        let names = self
            .db
            .prepare(
                "SELECT DISTINCT s.name FROM session s JOIN source f ON s.id=f.session
            JOIN part p ON p.source=f.id WHERE p.rules<?",
            )?
            .query_map([RULES], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut changed = 0;
        let mut failed = None;
        for name in names {
            // An error drops what was gathered, as in a pass.
            let mut memory = self.sessions.remove(&name).unwrap_or_default();
            self.log_has_old_text = true;
            match parts::clean(&mut self.db, &name, &mut memory.secrets) {
                Ok(lines) => {
                    changed += lines;
                    self.sessions.insert(name, memory);
                }
                Err(e) if concerns_all(&e) => return Err(e),
                // The others are not worse for it.
                Err(e) => {
                    failed.get_or_insert_with(|| format!("{name}: {e}"));
                }
            }
            between(self)?;
        }
        self.wait_for_checkpoint(between)?;
        failed.map_or(Ok(changed), |reason| Err(reason.into()))
    }
}
