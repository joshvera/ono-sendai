//! Passive restart recovery storage. The caller supplies a private directory.
//! Approval, reconciliation, and delivery are outside this module.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const FILE: &str = "restart-notes.json";
const CLOSE_WARNING_MS: u64 = 60 * 60 * 1_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartSnapshot {
    /// Keyed by the session that was selected for close, even after a move.
    pub notes: BTreeMap<String, RestartNote>,
    /// Dated information for a person. It does not create a recovery obligation.
    pub notices: Vec<RestartNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartNote {
    pub origin: CloseOrigin,
    pub progress: RestartProgress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloseOrigin {
    pub project: String,
    pub shown_roles: BTreeSet<String>,
    pub tab: String,
    pub rex_instance: String,
    pub request: u64,
    /// Unix milliseconds, recorded before the request is sent.
    pub recorded_at_unix_ms: u64,
}

impl CloseOrigin {
    pub fn warn_at_unix_ms(&self) -> u64 {
        self.recorded_at_unix_ms.saturating_add(CLOSE_WARNING_MS)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartProgress {
    pub close: CloseStatus,
    /// Unix milliseconds of the warning. Warning leaves the close pending.
    #[serde(deserialize_with = "Option::deserialize")]
    pub warned_at_unix_ms: Option<u64>,
    pub opened: OpenCertainty,
    pub retries: RetryState,
    #[serde(deserialize_with = "Option::deserialize")]
    pub told: Option<RestartReport>,
    pub left: BTreeSet<String>,
    pub work_told: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseStatus {
    Pending,
    Refused,
    PresentInReplacement,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenCertainty {
    NoneSince,
    PerhapsATab,
    ATab,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryState {
    pub failures: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    pub retry_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartReport {
    pub project: String,
    pub reason: RestartReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartNotice {
    pub session: String,
    pub reported_at_unix_ms: u64,
    pub report: RestartReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartReason {
    RexIsSilent,
    CloseUncertain,
    ProjectArchived,
    OpenUncertain,
    PriorOpenUncertain,
    MayAlreadyBeOpen,
    Parked,
    DeletionPending,
    Elsewhere,
    TranscriptUncertain,
    OpenFailed,
    AgentNotReady,
    TranscriptGone,
    EndedEarly,
    Ended,
    RoleVacant,
    WorkLost,
    NothingClosed,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Format<S> {
    version: Version,
    snapshot: S,
}

#[derive(Serialize, Deserialize)]
enum Version {
    #[serde(rename = "1")]
    V1,
}

pub struct RestartNotes {
    directory: PathBuf,
}

impl RestartNotes {
    pub fn open(directory: &Path) -> io::Result<Self> {
        if !fs::metadata(directory)?.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
        Ok(Self {
            directory: directory.to_owned(),
        })
    }

    pub fn load(&self) -> io::Result<RestartSnapshot> {
        let bytes = match fs::read(self.directory.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(RestartSnapshot::default());
            }
            Err(error) => return Err(error),
        };
        serde_json::from_slice::<Format<RestartSnapshot>>(&bytes)
            .map(|file| file.snapshot)
            .map_err(invalid)
    }

    pub fn save(&self, snapshot: &RestartSnapshot) -> io::Result<()> {
        self.prepare(snapshot)?.commit()
    }

    /// Syncs a replacement beside the published snapshot. Only commit makes it
    /// visible. Leaving a staged file behind is harmless, including after a crash.
    pub fn prepare(&self, snapshot: &RestartSnapshot) -> io::Result<PreparedSnapshot> {
        let directory = File::open(&self.directory)?;
        directory.try_lock().map_err(io::Error::from)?;

        let previous = self.load()?;
        for (session, note) in &snapshot.notes {
            if previous
                .notes
                .get(session)
                .is_some_and(|old| old.origin != note.origin)
            {
                return Err(invalid("cannot change a restart note's close origin"));
            }
        }

        let bytes = serde_json::to_vec(&Format {
            version: Version::V1,
            snapshot,
        })
        .map_err(invalid)?;
        let published = self.directory.join(FILE);
        let pending = published.with_extension("pending");
        match fs::remove_file(&pending) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pending)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(PreparedSnapshot {
            directory,
            published,
            pending,
        })
    }
}

#[must_use = "commit publishes the replacement, dropping it leaves the prior snapshot"]
pub struct PreparedSnapshot {
    directory: File,
    published: PathBuf,
    pending: PathBuf,
}

impl PreparedSnapshot {
    /// If syncing the directory fails after rename, reload to learn which
    /// complete snapshot is visible. The caller must still treat it as an error.
    pub fn commit(self) -> io::Result<()> {
        fs::rename(&self.pending, &self.published)?;
        self.directory.sync_all()
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error)
}
