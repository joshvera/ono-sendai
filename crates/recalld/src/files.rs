//! Resolve harness roots once. A transcript cannot add a path to this list.
use crate::{Error, Result, db};
use ono_harnesses::{
    event::Harness,
    history::full::{About, Reader},
};
use rusqlite::OptionalExtension;
use std::{
    ffi::OsStr,
    fs::{self, DirEntry, File, Metadata},
    io::{self, ErrorKind},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) struct Roots {
    folders: Vec<(Harness, PathBuf)>,
    agy: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Stamp {
    pub size: u64,
    pub mtime: i64,
}

impl Stamp {
    /// The two lowest times are reserved for an incomplete copy and a
    /// finished source whose names were unavailable during a later copy.
    pub const UNHEARD: i64 = i64::MIN + 1;

    pub fn of(meta: &Metadata) -> Self {
        Self {
            size: meta.len(),
            mtime: meta
                .mtime()
                .saturating_mul(1_000_000_000)
                .saturating_add(meta.mtime_nsec())
                .max(Self::UNHEARD + 1),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Input {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub harness: Harness,
    pub result: Option<String>,
}

/// What this pass did not read, though it is there or may be. It can name a
/// secret, or be a session whose parent was forgotten.
#[derive(Default)]
pub(crate) struct Missed {
    files: Vec<(Harness, PathBuf)>,
    folders: Vec<(Harness, PathBuf)>,
}

impl Missed {
    pub fn file(&mut self, input: &Input) {
        self.files.push((input.harness, input.path.clone()));
    }

    /// Whether the file that was recorded at this path can be one of them. Codex
    /// compresses its files and moves them, and keeps their names.
    pub fn covers(&self, harness: Harness, recorded: &Path) -> bool {
        fn unpacked(path: &Path) -> Option<&OsStr> {
            if path.extension().is_some_and(|s| s == "zst") {
                path.file_stem()
            } else {
                path.file_name()
            }
        }
        let is_it = |path: &Path| {
            path == recorded || harness == Harness::Codex && unpacked(path) == unpacked(recorded)
        };
        self.files.iter().any(|(h, p)| *h == harness && is_it(p))
            || self
                .folders
                .iter()
                .any(|(_, dir)| recorded.starts_with(dir))
    }

    /// Whether one of them can be the transcript of this session. Its first line
    /// was not read, so there is only the ID that harnesses put into a path.
    pub fn may_have(&self, harness: Harness, id: &str) -> bool {
        self.files
            .iter()
            .any(|(h, p)| *h == harness && p.to_string_lossy().contains(id))
            || self.folders.iter().any(|(h, _)| *h == harness)
    }
}

#[derive(Default)]
pub(crate) struct Listing {
    pub inputs: Vec<Input>,
    pub missed: Missed,
    pub errors: Vec<(PathBuf, Error)>,
}

/// What a directory has at one path.
enum Entry {
    Folder,
    File(Input),
    /// A long result that is not known to be finished.
    Young(Input),
    Other,
}

pub(crate) fn prefix(h: Harness) -> &'static str {
    match h {
        Harness::Claude => "claude",
        Harness::Codex => "codex",
        Harness::Pi => "pi",
        Harness::Agy => "agy",
    }
}

pub(crate) fn valid_id(s: &str) -> bool {
    s.len() <= 200
        && s.bytes().any(|b| b != b'.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn resolve(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                return Ok(resolve(parent)?.join(name));
            }
            Err(e)
        }
        found => found,
    }
}

impl Roots {
    pub fn new(home: &Path) -> Result<Self> {
        let folders = [
            (Harness::Claude, ".claude/projects"),
            (Harness::Codex, ".codex/sessions"),
            (Harness::Codex, ".codex/archived_sessions"),
            (Harness::Agy, ".gemini/antigravity-cli/brain"),
            (Harness::Pi, ".pi/agent/sessions"),
        ]
        .into_iter()
        .map(|(h, path)| Ok((h, resolve(&home.join(path))?)))
        .collect::<io::Result<_>>()?;
        Ok(Self {
            folders,
            agy: resolve(&home.join(".gemini/antigravity-cli"))?,
        })
    }

    /// Goes on after an error. One file or directory says nothing of the others.
    pub fn list(&self) -> Listing {
        let mut found = Listing::default();
        for (h, root) in &self.folders {
            let mut dirs = vec![root.clone()];
            while let Some(dir) = dirs.pop() {
                let entries = match fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) => {
                        found.missed.folders.push((*h, dir.clone()));
                        found.errors.push((dir, e.into()));
                        continue;
                    }
                };
                for entry in entries {
                    let entry = match entry {
                        Ok(entry) => entry,
                        Err(e) => {
                            found.missed.folders.push((*h, dir.clone()));
                            found.errors.push((dir.clone(), e.into()));
                            break;
                        }
                    };
                    let path = entry.path();
                    match look(*h, root, &entry) {
                        Ok(Entry::Folder) => dirs.push(path),
                        Ok(Entry::File(input)) => found.inputs.push(input),
                        Ok(Entry::Young(input)) => found.missed.file(&input),
                        Ok(Entry::Other) => {}
                        Err(e) => {
                            found.missed.files.push((*h, path.clone()));
                            found.errors.push((path, e.into()));
                        }
                    }
                }
            }
        }
        let inputs = &mut found.inputs;
        let paths: std::collections::HashSet<_> = inputs.iter().map(|i| i.path.clone()).collect();
        inputs.retain(|i| match i.harness {
            Harness::Codex if i.compressed() => !paths.contains(&i.path.with_extension("")),
            Harness::Agy if i.path.ends_with("transcript.jsonl") => {
                !paths.contains(&i.path.with_file_name("transcript_full.jsonl"))
            }
            _ => true,
        });
        inputs.sort_by(|a, b| b.stamp.mtime.cmp(&a.stamp.mtime).then(a.path.cmp(&b.path)));
        found
    }

    /// None if `agy` has not said it. It writes its database after the first
    /// turn, and has no row for some conversations.
    pub fn agy_folder(&self, session: &str) -> Result<Option<PathBuf>> {
        let path = self.agy.join("conversation_summaries.db");
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            there => there?,
        };
        let json: Option<Option<String>> = db::readonly(&path)?
            .query_row(
                "SELECT workspace_uris FROM conversation_summaries WHERE conversation_id=?",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        let Some(json) = json.flatten() else {
            return Ok(None);
        };
        let list: Vec<String> = serde_json::from_str(&json)?;
        Ok(list.first().and_then(|s| file_uri(s)))
    }
}

fn look(harness: Harness, root: &Path, entry: &DirEntry) -> io::Result<Entry> {
    let path = entry.path();
    let ty = entry.file_type()?;
    if ty.is_dir() {
        // `agy` keeps copies of the transcript there.
        let is_copy = harness == Harness::Agy && entry.file_name() == "chunks";
        return Ok(if is_copy { Entry::Other } else { Entry::Folder });
    }
    if !ty.is_file() {
        return Ok(Entry::Other);
    }
    let result = if harness == Harness::Claude {
        result_name(root, &path)
    } else {
        None
    };
    if result.is_none() && Reader::new(harness, &path).is_none() {
        return Ok(Entry::Other);
    }
    let meta = entry.metadata()?;
    let is_young =
        result.is_some() && meta.modified()?.elapsed().unwrap_or_default() < Duration::from_secs(5);
    let input = Input {
        harness,
        stamp: Stamp::of(&meta),
        path,
        result,
    };
    Ok(if is_young {
        Entry::Young(input)
    } else {
        Entry::File(input)
    })
}

fn file_uri(s: &str) -> Option<PathBuf> {
    let uri = s.strip_prefix("file:")?;
    let path = uri
        .strip_prefix("//localhost/")
        .map(|s| format!("/{s}"))
        .unwrap_or_else(|| uri.strip_prefix("//").unwrap_or(uri).to_owned());
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = path.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        });
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

fn result_name(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut parts = relative.iter();
    let folder = parts.next()?.to_str()?;
    let id = parts.next()?.to_str()?;
    if !folder.starts_with('-')
        || !valid_id(id)
        || id.contains('.')
        || parts.next()? != "tool-results"
    {
        return None;
    }
    let name = parts.next()?.to_str()?;
    let stem = name.strip_suffix(".txt")?;
    (parts.next().is_none()
        && !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then(|| name.into())
}

impl Input {
    /// What the path alone says. That is enough for Claude Code.
    pub fn about(&self) -> Option<About> {
        if self.result.is_none() {
            return Reader::new(self.harness, &self.path)?.about().cloned();
        }
        let id = self.path.parent()?.parent()?.file_name()?.to_str()?;
        Some(About {
            session: id.to_owned(),
            parent: None,
            folder: None,
            branch: None,
            started: None,
        })
    }
    pub fn compressed(&self) -> bool {
        self.path.extension().is_some_and(|s| s == "zst")
    }
    /// A session that is in use grows between the look at its directory and this
    /// one, so the open file says from now on what was read. A long result is
    /// finished. One that is not waits for another pass.
    pub fn open(&mut self) -> Result<File> {
        let file = regular(&self.path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err("not a regular file".into());
        }
        let stamp = Stamp::of(&meta);
        if self.result.is_some() && stamp != self.stamp {
            return Err("long result is still being written".into());
        }
        self.stamp = stamp;
        Ok(file)
    }
}

#[cfg(target_os = "macos")]
fn regular(path: &Path) -> io::Result<File> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

#[cfg(not(target_os = "macos"))]
fn regular(path: &Path) -> io::Result<File> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    };
    let mut dir = File::open("/")?;
    let mut parts = path
        .strip_prefix("/")
        .map_err(io::Error::other)?
        .iter()
        .peekable();
    while let Some(name) = parts.next() {
        let name = std::ffi::CString::new(name.as_bytes())?;
        let flags = libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | libc::O_NONBLOCK
            | if parts.peek().is_some() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // SAFETY: the parent descriptor and NUL-terminated name live through openat.
        let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openat returned a new descriptor, owned only here.
        dir = unsafe { File::from_raw_fd(fd) };
    }
    Ok(dir)
}

/// Read Git's directory pointers only. Never run a command from a recorded cwd.
pub(crate) fn repository(folder: &Path) -> Option<String> {
    if !folder.is_absolute() {
        return None;
    }
    fn pointer(path: &Path) -> Option<String> {
        use std::io::Read;
        let file = regular(path).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut data = String::new();
        file.take(4097).read_to_string(&mut data).ok()?;
        (data.len() <= 4096).then(|| data.trim_end().to_owned())
    }
    let folder = folder
        .ancestors()
        .find(|p| p.is_dir())?
        .canonicalize()
        .ok()?;
    for dir in folder.ancestors() {
        // Resolved at each step, since `pointer` follows no link.
        let Ok(git) = dir.join(".git").canonicalize() else {
            continue;
        };
        let git = if git.is_dir() {
            git
        } else if let Some(link) = pointer(&git) {
            let git = dir.join(link.strip_prefix("gitdir: ")?);
            git.canonicalize().ok().filter(|p| p.is_dir())?
        } else {
            continue;
        };
        let common = match pointer(&git.join("commondir")) {
            Some(common) => git.join(common),
            None => git,
        };
        return common.canonicalize().ok()?.to_str().map(String::from);
    }
    None
}
