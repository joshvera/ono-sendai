//! The private record of agent sessions (RFD 0015, step 2).
mod copy;
mod db;
mod files;
mod maintenance;
mod parts;
mod read;
pub mod service;
pub use copy::Point;
pub use maintenance::Family;

use ono_harnesses::history::redact::RULES;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

pub fn directory(home: &Path) -> PathBuf {
    home.join("Library/Application Support/recalld")
}

/// Owned by the one writer, including the state of the current pass.
pub struct Record {
    db: Connection,
    directory: PathBuf,
    roots: files::Roots,
    sessions: HashMap<String, copy::Memory>,
    skipped: HashMap<PathBuf, copy::Skipped>,
    progress: Progress,
    pending_delete: bool,
    _lock: File,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct Progress {
    pub passes: usize,
    pub behind: usize,
    pub waiting_for_parent: usize,
    pub folder_lookup_errors: usize,
    pub waiting_for_readers: bool,
    pub last_error: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Status {
    pub sessions: u64,
    pub missing_folder: u64,
    pub more_secrets: u64,
    pub older_rules: u64,
    pub unknown: u64,
    pub bytes: u64,
    #[serde(flatten)]
    pub progress: Progress,
}

impl Record {
    pub fn open(home: &Path) -> Result<Self> {
        let directory = directory(home);
        let (db, lock) = db::open(&directory)?;
        let mut record = Self {
            db,
            pending_delete: false,
            _lock: lock,
            directory,
            roots: files::Roots::new(home)?,
            sessions: HashMap::new(),
            skipped: HashMap::new(),
            progress: Progress::default(),
        };
        record.recover()?;
        Ok(record)
    }

    pub fn status(&self) -> Result<Status> {
        let (sessions,missing_folder,more_secrets) = self.db.query_row(
            "SELECT count(*), count(*)-count(folder), count(*) FILTER(WHERE more_secrets) FROM session",
            [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let older_rules = self.db.query_row(
            "SELECT count(DISTINCT session) FROM source JOIN part ON source.id=part.source WHERE rules<?",
            [RULES],|r|r.get(0))?;
        let unknown =
            self.db
                .query_row("SELECT coalesce(sum(unknown),0) FROM source", [], |r| {
                    r.get(0)
                })?;
        let bytes = ["record.db", "record.db-wal", "record.db-shm"]
            .iter()
            .filter_map(|name| self.directory.join(name).metadata().ok())
            .map(|m| m.len())
            .sum();
        Ok(Status {
            sessions,
            missing_folder,
            more_secrets,
            older_rules,
            unknown,
            bytes,
            progress: self.progress.clone(),
        })
    }
}
