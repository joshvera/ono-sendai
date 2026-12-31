//! Resolve harness roots once. A transcript cannot add a path to this list.
use crate::{Result, db};
use ono_harnesses::{
    event::Harness,
    history::full::{About, Reader},
};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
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
    pub fn of(meta: &Metadata) -> Self {
        Self {
            size: meta.len(),
            mtime: meta
                .mtime()
                .saturating_mul(1_000_000_000)
                .saturating_add(meta.mtime_nsec()),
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

    pub fn list(&self) -> Result<Vec<Input>> {
        let mut inputs = Vec::new();
        for (h, root) in &self.folders {
            let mut dirs = vec![root.clone()];
            while let Some(dir) = dirs.pop() {
                let entries = match fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) => return Err(e.into()),
                };
                for entry in entries {
                    let entry = entry?;
                    let path = entry.path();
                    let ty = entry.file_type()?;
                    if ty.is_dir() {
                        if *h != Harness::Agy || entry.file_name() != "chunks" {
                            dirs.push(path);
                        }
                        continue;
                    }
                    if !ty.is_file() {
                        continue;
                    }
                    let result = if *h == Harness::Claude {
                        result_name(root, &path)
                    } else {
                        None
                    };
                    if result.is_none() && Reader::new(*h, &path).is_none() {
                        continue;
                    }
                    let meta = match entry.metadata() {
                        Err(e) if e.kind() == ErrorKind::NotFound => continue,
                        m => m?,
                    };
                    if result.is_some()
                        && meta.modified()?.elapsed().unwrap_or_default() < Duration::from_secs(5)
                    {
                        continue;
                    }
                    inputs.push(Input {
                        harness: *h,
                        stamp: Stamp::of(&meta),
                        path,
                        result,
                    });
                }
            }
        }
        let paths: std::collections::HashSet<_> = inputs.iter().map(|i| i.path.clone()).collect();
        inputs.retain(|i| match i.harness {
            Harness::Codex if i.compressed() => !paths.contains(&i.path.with_extension("")),
            Harness::Agy if i.path.ends_with("transcript.jsonl") => {
                !paths.contains(&i.path.with_file_name("transcript_full.jsonl"))
            }
            _ => true,
        });
        inputs.sort_by(|a, b| b.stamp.mtime.cmp(&a.stamp.mtime).then(a.path.cmp(&b.path)));
        Ok(inputs)
    }

    pub fn agy_folder(&self, session: &str) -> Result<Option<PathBuf>> {
        let conn = db::readonly(&self.agy.join("conversation_summaries.db"))?;
        let json: String = conn.query_row(
            "SELECT workspace_uris FROM conversation_summaries WHERE conversation_id=?",
            [session],
            |r| r.get(0),
        )?;
        let list: Vec<String> = serde_json::from_str(&json)?;
        Ok(list.first().and_then(|s| file_uri(s)))
    }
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
    pub fn result_about(&self) -> Option<About> {
        self.result.as_ref()?;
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
    pub fn open(&self) -> Result<File> {
        let file = regular(&self.path)?;
        let m = file.metadata()?;
        if !m.is_file() || Stamp::of(&m) != self.stamp {
            return Err("input changed during discovery".into());
        }
        Ok(file)
    }
}

#[cfg(target_os = "macos")]
fn regular(path: &Path) -> io::Result<File> {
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
        let git = dir.join(".git");
        let git = if git.is_dir() {
            git
        } else if let Some(link) = pointer(&git) {
            dir.join(link.strip_prefix("gitdir: ")?)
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
