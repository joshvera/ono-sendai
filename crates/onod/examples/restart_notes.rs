//! On-disk driver for the passive #105 checkpoint. No daemon or Rex connection.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Directory;
use onod::{
    decision::RestartApproval,
    restart_notes::{
        CloseOrigin, CloseStatus, OpenCertainty, RestartNote, RestartNotes, RestartNotice,
        RestartProgress, RestartReason, RestartReport, RestartSnapshot, RetryState,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead, ErrorKind},
    path::Path,
    process::Command,
};

const SESSION: &str = "selected";
const FILE: &str = "restart-notes.json";
const PENDING: &str = "restart-notes.pending";
const SPENT: &str = "restart-approval";
const APPROVAL: &str = ".restart";
const APPROVED: &str = "separate-approval";
const RECORDED: u64 = 8_000;
const WARN_AT: u64 = RECORDED + 3_600_000;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: Action },
    Quit,
}

#[derive(Deserialize)]
enum Action {
    #[serde(rename = "Disk::persist")]
    Persist,
    #[serde(rename = "Disk::interrupt")]
    Interrupt,
    #[serde(rename = "Disk::warn")]
    Warn,
    #[serde(rename = "Disk::record_retry")]
    RecordRetry,
    #[serde(rename = "Disk::record_progress")]
    RecordProgress,
    #[serde(rename = "Disk::write_failure")]
    WriteFailure,
    #[serde(rename = "Disk::refuse_origin_change")]
    RefuseOriginChange,
    #[serde(rename = "Disk::refuse_malformed")]
    RefuseMalformed,
    #[serde(rename = "Disk::refuse_unknown")]
    RefuseUnknown,
}

#[derive(Serialize)]
struct Disk {
    phase: u8,
    origin_kept: bool,
    request_kept: bool,
    close_kept: bool,
    progress_kept: bool,
    credits_kept: bool,
    notice_only: bool,
    prior_kept: bool,
    write_failed: bool,
    origin_refused: bool,
    malformed_refused: bool,
    unknown_refused: bool,
    approval_untouched: bool,
}

#[derive(Serialize)]
struct Reply<'a> {
    outcome: &'static str,
    state: &'a Disk,
}

struct Rig {
    directory: Directory,
    approval: Vec<u8>,
    initial: RestartSnapshot,
    warned: RestartSnapshot,
    retrying: RestartSnapshot,
    progressed: RestartSnapshot,
    disk: Disk,
}

fn report(project: &str, reason: RestartReason) -> RestartReport {
    RestartReport {
        project: project.into(),
        reason,
    }
}

fn initial() -> RestartSnapshot {
    RestartSnapshot {
        notes: [(
            SESSION.into(),
            RestartNote {
                origin: CloseOrigin {
                    project: "harbor".into(),
                    shown_roles: ["chief".into(), "reviewer".into()].into(),
                    tab: "window/block".into(),
                    rex_instance: "rex-before-reload".into(),
                    request: 42,
                    recorded_at_unix_ms: RECORDED,
                },
                progress: RestartProgress {
                    close: CloseStatus::Pending,
                    warned_at_unix_ms: None,
                    opened: OpenCertainty::NoneSince,
                    retries: RetryState {
                        failures: 0,
                        retry_at_unix_ms: None,
                    },
                    told: None,
                    left: Default::default(),
                    work_told: Default::default(),
                },
            },
        )]
        .into(),
        notices: vec![RestartNotice {
            session: "already-resolved".into(),
            reported_at_unix_ms: 7_000,
            report: report("inland", RestartReason::RoleVacant),
        }],
    }
}

impl Rig {
    fn new() -> Result<Self> {
        let directory = Directory::create();
        let approval = serde_json::to_vec(&RestartApproval {
            id: APPROVED.into(),
            sessions: vec![SESSION.into()],
            until: 60_000,
            wait_s: 20,
        })?;
        fs::write(directory.0.join(APPROVAL), &approval)?;
        fs::write(directory.0.join(SPENT), APPROVED)?;

        let initial = initial();
        let mut warned = initial.clone();
        let note = warned.notes.get_mut(SESSION).expect("fixture note");
        note.progress.warned_at_unix_ms = Some(WARN_AT + 5);
        note.progress.told = Some(report("harbor", RestartReason::RexIsSilent));

        let mut retrying = warned.clone();
        let note = retrying.notes.get_mut(SESSION).expect("fixture note");
        note.progress.close = CloseStatus::Ended;
        note.progress.retries = RetryState {
            failures: 2,
            retry_at_unix_ms: Some(WARN_AT + 30_000),
        };

        let mut progressed = retrying.clone();
        let note = progressed.notes.get_mut(SESSION).expect("fixture note");
        note.progress.opened = OpenCertainty::PerhapsATab;
        note.progress.retries.retry_at_unix_ms = None;
        note.progress.told = Some(report("inland", RestartReason::OpenUncertain));
        note.progress.left.extend(["harbor".into(), "mesa".into()]);
        note.progress
            .work_told
            .extend(["harbor".into(), "inland".into()]);

        Ok(Self {
            directory,
            approval,
            initial,
            warned,
            retrying,
            progressed,
            disk: Disk {
                phase: 0,
                origin_kept: false,
                request_kept: false,
                close_kept: false,
                progress_kept: false,
                credits_kept: false,
                notice_only: false,
                prior_kept: false,
                write_failed: false,
                origin_refused: false,
                malformed_refused: false,
                unknown_refused: false,
                approval_untouched: true,
            },
        })
    }

    fn step(&mut self, action: Action) -> Result<&'static str> {
        let dir = &self.directory.0;
        let store = RestartNotes::open(dir)?;
        match (self.disk.phase, action) {
            (0, Action::Persist) => store.save(&self.initial)?,
            (1, Action::Interrupt) => {
                let replacement = store.prepare(&self.warned)?;
                let before_commit = reopen(dir)?;
                drop(replacement);
                let after_interruption = reopen(dir)?;
                self.disk.prior_kept = before_commit == self.initial
                    && after_interruption == self.initial
                    && dir.join(PENDING).is_file();
            }
            (2, Action::Warn) => store.save(&self.warned)?,
            (3, Action::RecordRetry) => store.save(&self.retrying)?,
            (4, Action::RecordProgress) => store.save(&self.progressed)?,
            (5, Action::WriteFailure) => {
                let blocked = dir.join(PENDING);
                // A directory here forces a real staging I/O error even as root.
                fs::create_dir(&blocked)?;
                self.disk.write_failed = store
                    .save(&self.initial)
                    .is_err_and(|error| error.kind() != ErrorKind::InvalidData);
                fs::remove_dir(blocked)?;
            }
            (6, Action::RefuseOriginChange) => {
                let mut changed = self.progressed.clone();
                changed
                    .notes
                    .get_mut(SESSION)
                    .expect("fixture note")
                    .origin
                    .project = "foreign".into();
                self.disk.origin_refused = invalid_data(store.save(&changed));
            }
            (7, Action::RefuseMalformed) => {
                let mut missing_request = snapshot_json(dir)?;
                missing_request["snapshot"]["notes"][SESSION]["origin"]
                    .as_object_mut()
                    .ok_or(ErrorKind::InvalidData)
                    .map_err(io::Error::from)?
                    .remove("request");
                self.disk.malformed_refused =
                    refuses_without_replacing(dir, "malformed", b"{", &self.initial)?
                        && refuses_without_replacing(
                            dir,
                            "missing-request",
                            &serde_json::to_vec(&missing_request)?,
                            &self.initial,
                        )?;
            }
            (8, Action::RefuseUnknown) => {
                let mut future = snapshot_json(dir)?;
                future["version"] = "2".into();
                self.disk.unknown_refused = refuses_without_replacing(
                    dir,
                    "future",
                    &serde_json::to_vec(&future)?,
                    &self.initial,
                )?;
            }
            _ => return Ok("refused"),
        }

        self.disk.phase += 1;
        // Read through a fresh process. No expectations are inferred from
        // the object passed to save or from the staging file.
        let actual = reopen(dir)?;
        let expected = match self.disk.phase {
            1 | 2 => &self.initial,
            3 => &self.warned,
            4 => &self.retrying,
            _ => &self.progressed,
        };
        let expected_note = &expected.notes[SESSION];
        self.disk.origin_kept = actual.notes.len() == 1
            && actual.notes.get(SESSION).is_some_and(|note| {
                note.origin.project == expected_note.origin.project
                    && note.origin.shown_roles == expected_note.origin.shown_roles
                    && note.origin.tab == expected_note.origin.tab
            });
        self.disk.request_kept = actual.notes.get(SESSION).is_some_and(|note| {
            note.origin.rex_instance == expected_note.origin.rex_instance
                && note.origin.request == expected_note.origin.request
                && note.origin.recorded_at_unix_ms == RECORDED
                && note.origin.warn_at_unix_ms() == WARN_AT
        });
        self.disk.close_kept = actual.notes.get(SESSION).is_some_and(|note| {
            note.progress.close == expected_note.progress.close
                && note.progress.warned_at_unix_ms == expected_note.progress.warned_at_unix_ms
        });
        self.disk.progress_kept = actual.notes.get(SESSION).is_some_and(|note| {
            note.progress.opened == expected_note.progress.opened
                && note.progress.retries == expected_note.progress.retries
                && note.progress.told == expected_note.progress.told
        });
        self.disk.credits_kept = actual.notes.get(SESSION).is_some_and(|note| {
            note.progress.left == expected_note.progress.left
                && note.progress.work_told == expected_note.progress.work_told
        });
        self.disk.notice_only = actual.notices == expected.notices
            && actual
                .notices
                .iter()
                .all(|notice| !actual.notes.contains_key(&notice.session));
        self.disk.approval_untouched = fs::read(dir.join(SPENT))
            .is_ok_and(|v| v == APPROVED.as_bytes())
            && fs::read(dir.join(APPROVAL)).is_ok_and(|v| v == self.approval);
        Ok("took")
    }
}

fn snapshot_json(dir: &Path) -> Result<serde_json::Value> {
    Ok(serde_json::from_slice(&fs::read(dir.join(FILE))?)?)
}

fn invalid_data<T>(result: io::Result<T>) -> bool {
    result.is_err_and(|error| error.kind() == ErrorKind::InvalidData)
}

fn refuses_without_replacing(
    dir: &Path,
    case: &str,
    bytes: &[u8],
    replacement: &RestartSnapshot,
) -> Result<bool> {
    let dir = dir.join(case);
    fs::create_dir(&dir)?;
    let file = dir.join(FILE);
    fs::write(&file, bytes)?;
    let store = RestartNotes::open(&dir)?;
    let refused_read = invalid_data(store.load()) && fs::read(&file)? == bytes;
    let refused_write = invalid_data(store.save(replacement)) && fs::read(file)? == bytes;
    Ok(refused_read && refused_write && !dir.join(PENDING).exists())
}

fn reopen(dir: &Path) -> Result<RestartSnapshot> {
    let output = Command::new(std::env::current_exe()?)
        .arg("--read-snapshot")
        .arg(dir)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).into_owned()).into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--read-snapshot")) {
        let dir = args
            .next()
            .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
        let snapshot = RestartNotes::open(Path::new(&dir))?.load()?;
        serde_json::to_writer(io::stdout().lock(), &snapshot)?;
        return Ok(());
    }
    let mut rig = Rig::new()?;
    for line in io::stdin().lock().lines() {
        let outcome = match serde_json::from_str(&line?)? {
            Request::Reset => {
                rig = Rig::new()?;
                "took"
            }
            Request::Step { action } => rig.step(action)?,
            Request::Quit => break,
        };
        println!(
            "{}",
            serde_json::to_string(&Reply {
                outcome,
                state: &rig.disk
            })?
        );
    }
    Ok(())
}
