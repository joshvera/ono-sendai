//! RFD 0017, rule 4. A session and all its successors have the same first
//! session. A note ends the search but cannot itself be listed or resumed.
use crate::log::{Log, replace};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, io, path::Path};

const NOTE: &str = "first";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct First {
    session: String,
    first: String,
}

impl Log {
    /// Starts at a real session. A cycle or a missing link (e.g. after a
    /// rollback) makes the first unknown. Never guess from the last ID seen.
    pub fn first_session(&self, id: &str) -> io::Result<Option<String>> {
        let mut session = self.session(id)?;
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(session.id()) {
                return Ok(None);
            }
            let Some(before) = session.place().and_then(|p| p.resumed_from.as_deref()) else {
                return Ok(Some(session.id().to_owned()));
            };
            if let Some(previous) = self.sessions.get(before) {
                session = previous;
                continue;
            }

            let bytes = match fs::read(self.file(before)?.with_extension(NOTE)) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            let Ok(note) = serde_json::from_slice::<First>(&bytes) else {
                return Ok(None);
            };
            if note.session != before
                || seen.contains(note.first.as_str())
                || self.file(&note.first).is_err()
            {
                return Ok(None);
            }
            return Ok(Some(note.first));
        }
    }

    /// Always save the note before unlinking the checkpoint. A successor
    /// may have passed the resume check but have no checkpoint of its own yet.
    pub(crate) fn forget(&mut self, id: &str) -> io::Result<()> {
        let file = self.file(id)?;
        let first = self.first_session(id)?;
        self.poisoned = true;
        self.save_first(id, &file, first)?;
        fs::remove_file(&file)?;
        self.directory.sync_all()?;
        self.sessions.remove(id);
        self.poisoned = false;
        Ok(())
    }

    fn save_first(&self, id: &str, file: &Path, first: Option<String>) -> io::Result<()> {
        let path = file.with_extension(NOTE);
        if let Some(first) = first {
            let note = First {
                session: id.to_owned(),
                first,
            };
            return replace(&self.directory, &path, &serde_json::to_vec(&note)?);
        }
        // A previous attempt could have stopped with both files in place.
        // An older daemon may since have forgotten a predecessor.
        match fs::remove_file(path) {
            Ok(()) => self.directory.sync_all(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Called only at startup, once unfinished opens have been recovered.
    /// Notes point directly to the first session, never through another note.
    pub(crate) fn prune_first_sessions<'a>(
        &'a self,
        opening: impl Iterator<Item = &'a str>,
    ) -> io::Result<()> {
        let filed = self
            .sessions()
            .filter_map(|s| s.place()?.resumed_from.as_deref());
        let needed = filed
            .chain(opening)
            .map(|id| Ok(self.file(id)?.with_extension(NOTE)))
            .collect::<io::Result<BTreeSet<_>>>()?;
        let mut removed = false;
        for entry in fs::read_dir(&self.path)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == NOTE) && !needed.contains(&path) {
                fs::remove_file(path)?;
                removed = true;
            }
        }
        if removed {
            self.directory.sync_all()?;
        }
        Ok(())
    }
}
