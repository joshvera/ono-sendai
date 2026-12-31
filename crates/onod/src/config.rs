//! `config.json` beside onod's state: the Rex server, and each harness's
//! configuration directory. `ono` writes it, except for `history` and `handoffs`, which only
//! a person adds or changes. onod reads it for the tabs that the worker opens and for each
//! transcript that somebody asks for.
use ono_handoff::names::ProjectId;
use ono_harnesses::{event::Harness, history::HistoryReader, install};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const HARNESSES: [(&str, Harness); 4] = [
    ("claude", Harness::Claude),
    ("codex", Harness::Codex),
    ("agy", Harness::Agy),
    ("pi", Harness::Pi),
];

/// The Rex session for tabs that nobody placed anywhere.
pub const DEFAULT_GROUP: &str = "ono";

pub fn harness(name: &str) -> Result<Harness, String> {
    HARNESSES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, harness)| *harness)
        .ok_or_else(|| format!("unknown harness {name}, expected claude, codex, agy or pi"))
}

pub fn name(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "claude",
        Harness::Codex => "codex",
        Harness::Agy => "agy",
        Harness::Pi => "pi",
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rex: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_default_rex: bool,
    #[serde(default)]
    pub harnesses: BTreeMap<String, HarnessConfig>,
    /// The `PATH` of agents that the worker opens. launchd gives onod a bare one, so
    /// `ono link` keeps that of the person's shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Folders whose agents are not asked whether they trust them, by real path. So are
    /// the linked worktrees of repositories in them, wherever those are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_roots: Vec<PathBuf>,
    /// Who may read the transcripts of this machine's agents through the worker, if the
    /// person has said so. No command changes it, since an agent can run one. `ono` keeps
    /// it as it is, and adds none: an onod from before the key refuses a file with it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "said"
    )]
    pub history: Option<HistoryExport>,
    /// By project, the bare repository with the records of its handoffs, by absolute path. As
    /// with `history`, no command changes it and an onod from before the key refuses it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub handoffs: BTreeMap<ProjectId, PathBuf>,
}

/// Not `null`, which could be meant as a no.
fn said<'de, D: Deserializer<'de>>(value: D) -> Result<Option<HistoryExport>, D::Error> {
    HistoryExport::deserialize(value).map(Some)
}

/// It has no `Default`, so that no error can turn into one that allows something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryExport {
    /// The person, in the viewer.
    #[serde(default = "on")]
    pub viewer: bool,
    /// Every agent of the account: its token does not tell a supervisor from the others.
    #[serde(default = "on")]
    pub mcp: bool,
}

/// For a reader of whom the file says nothing.
fn on() -> bool {
    true
}

impl HistoryExport {
    const UNSAID: Self = Self {
        viewer: true,
        mcp: true,
    };
    const OFF: Self = Self {
        viewer: false,
        mcp: false,
    };

    /// As the file says now. One that cannot be read allows nothing. Nor does one that is
    /// missing: `ono link` writes it, so it was lost, perhaps with a no in it.
    pub fn load(state: &Path) -> Self {
        Self::said(state).unwrap_or(Self::OFF)
    }
    /// Nothing if there is no file to go by. Only with one can a person have said no.
    pub(crate) fn said(state: &Path) -> Option<Self> {
        let config = Config::read(state).ok().flatten()?;
        Some(config.history.unwrap_or(Self::UNSAID))
    }
    pub fn is_off(&self) -> bool {
        !self.viewer && !self.mcp
    }
    pub fn allows(self, reader: HistoryReader) -> bool {
        match reader {
            HistoryReader::Viewer => self.viewer,
            HistoryReader::Mcp => self.mcp,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessConfig {
    /// What the harness's launch is given: `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or a `HOME`.
    pub config_dir: PathBuf,
    /// The file with ono's hooks in it.
    pub hooks: PathBuf,
}

impl Config {
    pub fn load(state: &Path) -> Result<Self, String> {
        Self::read(state).map(Option::unwrap_or_default)
    }

    /// The exact file the command is going to change, including its absence.
    pub fn edit(state: &Path) -> Result<(Self, Revision), String> {
        let revision = Revision::read(state, false)?;
        Ok((revision.parse()?.unwrap_or_default(), revision))
    }

    /// For a short read-modify-write like adding a trusted root. A writer
    /// waiting for another command gets to start from that command's changes.
    pub fn edit_locked(state: &Path) -> Result<(Self, Revision), String> {
        let revision = Revision::read(state, true)?;
        Ok((revision.parse()?.unwrap_or_default(), revision))
    }

    fn read(state: &Path) -> Result<Option<Self>, String> {
        Revision::read(state, false)?.parse()
    }

    /// What an open of this harness needs from here: its entry, the `PATH` and the program.
    pub(crate) fn launcher(&self, name: &str) -> Result<(&HarnessConfig, &str, PathBuf), String> {
        let entry = self.harnesses.get(name).ok_or_else(|| {
            format!(
                "ono's hooks for {name} are not installed on this machine: run `ono hooks install`"
            )
        })?;
        let path = self
            .path
            .as_ref()
            .ok_or("this machine has no PATH for agents: run `ono link` again")?;
        let program = find_program(name, path.as_ref())
            .ok_or_else(|| format!("{name} is not on the PATH that `ono link` was run with"))?;
        Ok((entry, path, program))
    }
}

/// A command may only replace the revision from which it built its change.
pub struct Revision {
    path: PathBuf,
    target: PathBuf,
    before: Option<String>,
    lock: Option<WriteLock>,
}

impl Revision {
    fn read(state: &Path, exclusive: bool) -> Result<Self, String> {
        let path = file(state);
        let target = install::resolve(&path).map_err(|e| e.to_string())?;
        let lock = exclusive.then(|| WriteLock::acquire(&target)).transpose()?;
        let before = match fs::read_to_string(&target) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Self {
            path,
            target,
            before,
            lock,
        })
    }

    fn parse(&self) -> Result<Option<Config>, String> {
        self.before
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }

    pub fn save(self, config: &Config) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
        text.push('\n');
        let _lock = match self.lock {
            Some(held) => held,
            None => WriteLock::acquire(&self.target)?,
        };
        // An editor need not take the lock. Check the destination again and
        // let replace compare the bytes after writing the temporary file.
        let target = install::resolve(&self.path).map_err(|e| e.to_string())?;
        if target != self.target {
            return Err(install::InstallError::ChangedMeanwhile(self.path).to_string());
        }
        install::replace(&target, self.before.as_deref(), &text).map_err(|e| e.to_string())
    }
}

/// A sibling of the actual destination, so the lock survives a rename and
/// commands using different links to the same file still share one lock.
struct WriteLock(fs::File);

impl WriteLock {
    fn acquire(target: &Path) -> Result<Self, String> {
        let lock = target.with_added_extension("lock");
        let directory = lock.parent().ok_or("config has no parent directory")?;
        let guard = fs::create_dir_all(directory)
            .and_then(|()| {
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .mode(0o600)
                    .open(&lock)
            })
            .map_err(|e| format!("{}: {e}", lock.display()))?;
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            match guard.try_lock() {
                Ok(()) => return Ok(Self(guard)),
                Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(format!("cannot lock {}: {e}", lock.display())),
            }
        }
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        // A fork on another thread can keep this open file description alive.
        let _ = self.0.unlock();
    }
}

pub fn file(state: &Path) -> PathBuf {
    state.join("config.json")
}

/// The program's file, as a shell with this `PATH` would find it.
pub fn find_program(name: &str, path: &OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(name))
        .find(|file| {
            fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_without_trusted_roots_reads_and_writes_as_it_always_has() {
        // As an ono from before `ono trust` wrote it.
        let old = r#"{"harnesses":{"claude":{"config_dir":"/c","hooks":"/c/settings.json"}},"path":"/bin"}"#;
        let mut config: Config = serde_json::from_str(old).unwrap();
        assert_eq!(config.trusted_roots, [] as [PathBuf; 0]);
        // An old onod refuses fields that it does not know.
        assert_eq!(serde_json::to_string(&config).unwrap(), old);

        config.trusted_roots = vec!["/repository".into()];
        let text = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&text).unwrap(), config);
    }

    /// A state directory of its own, with this `config.json` in it.
    fn state(name: &str, config: Option<&str>) -> PathBuf {
        let state = std::env::temp_dir().join(format!("onod-{name}-{}", std::process::id()));
        fs::create_dir_all(&state).unwrap();
        if let Some(text) = config {
            fs::write(file(&state), text).unwrap();
        }
        state
    }
    #[test]
    fn a_command_cannot_undo_a_hand_edit_made_after_it_read_the_file() {
        let state = state("hand-edit", Some("{}"));
        let (mut config, revision) = Config::edit(&state).unwrap();
        config.trusted_roots.push("/work".into());
        let edited = Config {
            history: Some(HistoryExport::OFF),
            ..Config::default()
        };
        let bytes = serde_json::to_vec(&edited).unwrap();
        fs::write(file(&state), &bytes).unwrap();
        let saved = revision.save(&config);
        assert_eq!(readers(&state), (false, false), "the person's no was lost");
        assert_eq!(fs::read(file(&state)).unwrap(), bytes);
        assert!(saved.is_err());
        fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn two_commands_cannot_both_publish_from_an_absent_file() {
        let state = state("two-writers", None);
        let (mut first, one) = Config::edit(&state).unwrap();
        let (second, two) = Config::edit(&state).unwrap();
        first.path = Some("/programs".into());
        one.save(&first).unwrap();
        assert!(two.save(&second).is_err());
        assert_eq!(Config::load(&state).unwrap(), first);

        let (_, revision) = Config::edit(&state).unwrap();
        fs::remove_file(file(&state)).unwrap();
        assert!(revision.save(&second).is_err());
        assert!(!file(&state).exists());
        fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_writer_preserves_a_config_symlink_and_refuses_a_changed_target() {
        use std::os::unix::fs::symlink;

        let state = state("symlink", None);
        let target = state.join("settings.json");
        fs::write(&target, "{}").unwrap();
        symlink("settings.json", file(&state)).unwrap();
        let (mut config, revision) = Config::edit(&state).unwrap();
        config.path = Some("/programs".into());
        revision.save(&config).unwrap();
        assert!(file(&state).is_symlink(), "the writer replaced the link");
        assert_eq!(Config::load(&state).unwrap(), config);

        let (mut config, revision) = Config::edit(&state).unwrap();
        let other = state.join("other.json");
        let before = fs::read(&target).unwrap();
        fs::write(&other, &before).unwrap();
        fs::remove_file(file(&state)).unwrap();
        symlink("other.json", file(&state)).unwrap();
        config.path = None;
        assert!(revision.save(&config).is_err(), "the link was redirected");
        assert_eq!(fs::read(&target).unwrap(), before);
        assert_eq!(fs::read(&other).unwrap(), before);
        fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn an_inherited_descriptor_cannot_keep_a_finished_writers_lock() {
        let state = state("inherited", Some("{}"));
        let path = state.join("config.json.lock");
        let mut still_locked = Vec::new();
        for stale in [false, true] {
            let (config, revision) = Config::edit_locked(&state).unwrap();
            if stale {
                fs::write(file(&state), "{}").unwrap();
            }
            // A fork, like try_clone, leaves another descriptor for the same open file.
            let inherited = revision.lock.as_ref().unwrap().0.try_clone().unwrap();
            let result = revision.save(&config);
            assert_eq!(result.is_err(), stale);
            let next = fs::File::open(&path).unwrap();
            match next.try_lock() {
                Ok(()) => next.unlock().unwrap(),
                Err(e) => still_locked.push((stale, e)),
            }
            drop(inherited);
        }
        fs::remove_dir_all(state).unwrap();
        assert!(
            still_locked.is_empty(),
            "lock held after save (stale, error): {still_locked:?}"
        );
    }

    #[test]
    fn a_writer_waits_for_a_short_lock_and_then_saves() {
        use std::{sync::mpsc, thread};

        let state = state("waiting", Some("{}"));
        let lock = fs::File::create(state.join("config.json.lock")).unwrap();
        lock.lock().unwrap();
        let (mut config, revision) = Config::edit(&state).unwrap();
        config.path = Some("/programs".into());
        let (send, done) = mpsc::channel();
        thread::scope(|scope| {
            let config = &config;
            scope.spawn(move || send.send(revision.save(config)).unwrap());
            let early = done.recv_timeout(Duration::from_millis(50));
            lock.unlock().unwrap();
            assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
            done.recv().unwrap().unwrap();
        });
        assert_eq!(Config::load(&state).unwrap(), config);
        fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_writer_cannot_publish_while_another_has_the_lock() {
        let state = state("writing", Some("{}"));
        let lock = fs::File::create(state.join("config.json.lock")).unwrap();
        lock.lock().unwrap();
        let (config, revision) = Config::edit(&state).unwrap();
        assert!(revision.save(&config).is_err());
        assert_eq!(fs::read_to_string(file(&state)).unwrap(), "{}");
        lock.unlock().unwrap();
        let (config, revision) = Config::edit(&state).unwrap();
        revision.save(&config).unwrap();
        fs::remove_dir_all(state).unwrap();
    }

    fn readers(state: &Path) -> (bool, bool) {
        let export = HistoryExport::load(state);
        let allows = |reader| export.allows(reader);
        (allows(HistoryReader::Viewer), allows(HistoryReader::Mcp))
    }

    #[test]
    fn everybody_may_read_transcripts_unless_the_file_says_no_and_ono_keeps_what_it_says() {
        for (text, expected) in [
            ("{}", (true, true)),
            (r#"{"harnesses":{},"path":"/bin"}"#, (true, true)),
            (r#"{"history":{}}"#, (true, true)),
            // The other one keeps the default.
            (r#"{"history":{"mcp":false}}"#, (true, false)),
            (r#"{"history":{"viewer":false}}"#, (false, true)),
            // Also if it was written when the default was off.
            (r#"{"history":{"mcp":true}}"#, (true, true)),
            (r#"{"history":{"viewer":true}}"#, (true, true)),
            (r#"{"history":{"viewer":true,"mcp":false}}"#, (true, false)),
            (
                r#"{"history":{"viewer":false,"mcp":false}}"#,
                (false, false),
            ),
        ] {
            let state = state("export", Some(text));
            assert_eq!(readers(&state), expected, "{text}");
            // As `ono hooks` and `ono trust` do it, more than once.
            for root in ["/one", "/two"] {
                let (mut config, revision) = Config::edit(&state).unwrap();
                config.trusted_roots.push(root.into());
                revision.save(&config).unwrap();
                assert_eq!(readers(&state), expected, "{text}, written again");
            }
            // An onod from before the key refuses a file with it, so nobody gets it unasked.
            let written = fs::read_to_string(file(&state)).unwrap();
            let had_key = text.contains("history");
            assert_eq!(written.contains("history"), had_key, "{text}: {written}");
            fs::remove_dir_all(state).unwrap();
        }
    }

    #[test]
    fn a_config_that_cannot_be_read_lets_nobody_read_transcripts() {
        let missing = state("no-config", None);
        assert_eq!(readers(&missing), (false, false), "there is no file");
        fs::create_dir(file(&missing)).unwrap();
        assert_eq!(readers(&missing), (false, false), "it is a directory");
        fs::remove_dir_all(missing).unwrap();
        for broken in [
            "",
            "{",
            "null",
            r#"{"history":null}"#,
            r#"{"history":true}"#,
            r#"{"history":false}"#,
            r#"{"history":{"mcp":null}}"#,
            r#"{"history":{"mcp":"false"}}"#,
            r#"{"history":{"everybody":false}}"#,
            r#"{"History":{"mcp":false}}"#,
            r#"{"history":{"mcp":false},"history":{}}"#,
        ] {
            let state = state("broken-config", Some(broken));
            assert_eq!(readers(&state), (false, false), "{broken}");
            fs::remove_dir_all(state).unwrap();
        }
    }
}
