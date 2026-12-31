//! How the revisions are kept in Git. No other module knows of it.
//!
//! The repository is the product's: bare, on one machine, apart from every source checkout, and never pushed. Only plumbing
//! touches it, so there is no index, no checkout, no branch that moves and no network.
//!
//! - Each task has the ref [`ref_of`]. It leads to the commit of the latest revision.
//! - The commit of revision 1 has no parent. Every other one has a single parent, the commit of the revision before.
//! - Its tree has two files: `record.json`, a [`crate::record::Record`], and `operation.json`, a [`Published`].
//! - Its author, its date and its message are always the same, so that one request always gives one commit. When it was made
//!   is not known, and nobody is named.
//!
//! What Git does and does not promise was probed in `docs/research/2026-12-30-git-as-a-store.md`. Above all, it does not say why
//! something failed. So [`GitStore`] looks at the history before it writes and again after that, and only the history counts.

mod command;
mod objects;

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::git::command::Git;
use crate::git::objects::{Chain, Failure, Id, Raw};
use crate::history::{History, Verdict};
use crate::names::{Digest, OperationId, Position, ProjectId, Revision, Scope, Timestamp};
use crate::record::{Record, Task, stored};
use crate::store::{
    Damage, Latest, Listed, PublishError, Receipt, Request, Store, Trouble, Wake, Whole,
};

/// Every ref of this crate is below it, and nothing else is.
pub const NAMESPACE: &str = "refs/ono-handoff/v1/";

/// `operation.json`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub operation: OperationId,
    /// SHA-256 of the bytes of `record.json`. Git's own ID of that file is something else.
    pub record: Digest,
}

/// `refs/ono-handoff/v1/<project>/<scope>`. In the project, each byte but `a-z`, `0-9`, `_` and `-` is `%` and two digits: Git
/// refuses some of them in a name, and a disk may not tell uppercase from lowercase.
pub fn ref_of(task: &Task) -> String {
    let mut name = String::from(NAMESPACE);
    for byte in task.project.as_str().bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-') {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("%{byte:02x}"));
        }
    }
    name.push('/');
    name.push_str(task.scope.as_str());
    name
}

/// None if [`ref_of`] never gives this name.
pub fn task_of(name: &str) -> Option<Task> {
    let (project, scope) = name.strip_prefix(NAMESPACE)?.split_once('/')?;
    let mut parts = project.split('%');
    let mut text = parts.next()?.to_owned();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        text.push(char::from(u8::from_str_radix(code, 16).ok()?));
        text.push_str(rest);
    }
    let task = Task {
        project: ProjectId::try_from(text).ok()?,
        scope: Scope::try_from(scope).ok()?,
    };
    // One task has one name.
    (ref_of(&task) == name).then_some(task)
}

/// Git 2.47 is the first with `git refs verify`, by which a person can look at a store. Nothing older was tried.
const OLDEST_GIT: (u32, u32) = (2, 47);

/// A store in one repository. It starts git for each question and keeps nothing in between, so several processes can use the same
/// one at once.
#[derive(Clone, Debug)]
pub struct GitStore {
    git: Git,
    /// The ID that says that there is no ref yet.
    zero: Id,
}

impl GitStore {
    /// Opens a repository that is there. It never makes one, and refuses any that is not as this module needs it: bare, with its refs
    /// in files, and with no worktree, no remote and no objects elsewhere. Then the store is [`Trouble::Unavailable`].
    pub fn open(path: &Path) -> Result<Self, Trouble> {
        Self::checked(path)
            .map_err(|reason| Trouble::Unavailable(format!("{}: {reason}", path.display())))
    }

    fn checked(path: &Path) -> Result<Self, String> {
        let dir = fs::canonicalize(path).map_err(|error| error.to_string())?;
        let git = Git::new(dir);
        let version = git.run(&["version"], b"")?.text()?;
        if parse_version(&version).is_none_or(|version| version < OLDEST_GIT) {
            let (major, minor) = OLDEST_GIT;
            return Err(format!(
                "{} is not {major}.{minor} or later",
                version.trim()
            ));
        }
        let args = [
            "rev-parse",
            "--is-bare-repository",
            "--show-object-format",
            "--show-ref-format",
            "--path-format=absolute",
            "--git-common-dir",
        ];
        let text = git.run(&args, b"")?.text()?;
        let mut lines = text.lines();
        let mut next = || lines.next().unwrap_or_default();
        if next() != "true" {
            return Err("it is not bare".to_owned());
        }
        let zero = match next() {
            "sha1" => "0".repeat(40),
            "sha256" => "0".repeat(64),
            other => return Err(format!("its objects have names by {other:?}")),
        };
        // Only files give each ref a lock of its own.
        if next() != "files" {
            return Err("its refs are not in files".to_owned());
        }
        if Path::new(next()) != git.dir() {
            return Err("it is a part of another one".to_owned());
        }
        if !git.run(&["remote"], b"")?.text()?.is_empty() {
            return Err("it has a remote".to_owned());
        }
        let worktrees = git.run(&["worktree", "list", "--porcelain"], b"")?.text()?;
        let is_worktree = |line: &&str| line.starts_with("worktree ");
        if worktrees.lines().filter(is_worktree).count() != 1 {
            return Err("it has a worktree".to_owned());
        }
        for name in ["objects", "refs"] {
            let found = fs::symlink_metadata(git.dir().join(name));
            if !found.is_ok_and(|found| found.is_dir()) {
                return Err(format!("its {name} are elsewhere"));
            }
        }
        for name in ["alternates", "http-alternates"] {
            if fs::symlink_metadata(git.dir().join("objects/info").join(name)).is_ok() {
                return Err("it has objects elsewhere".to_owned());
            }
        }
        Ok(Self { git, zero })
    }

    /// The whole history that the ref leads to. A commit that no ref leads to is not published, and is not looked for.
    fn history(&self, task: &Task) -> Result<History, Trouble> {
        let mut history = History::new(task.clone());
        let Some(tip) = self.tip(&ref_of(task))? else {
            return Ok(history);
        };
        let Chain {
            newest_first,
            broken_by,
        } = objects::chain(&self.git, tip);
        if let Some(failure) = broken_by {
            return Err(trouble(failure, before(newest_first.last())));
        }
        self.verify(&newest_first)?;
        for (raw, revision) in newest_first.into_iter().rev().zip(1..) {
            add(&mut history, raw).map_err(|why| Trouble::Broken {
                at: Revision::new(revision),
                why,
            })?;
        }
        Ok(history)
    }

    /// Where the ref leads, or None if there is none. What cannot be read is not absent.
    fn tip(&self, name: &str) -> Result<Option<Id>, Trouble> {
        let broken = |reason: String| trouble(Failure::Corrupt(reason), None);
        self.check_packed().map_err(Trouble::Unavailable)?;
        self.check_way(name)
            .map_err(|failure| trouble(failure, None))?;
        // Each question is a git of its own, and somebody can publish between two of them.
        for _ in 0..3 {
            let format = "--format=%(refname) %(objectname) %(symref)";
            let listed = self
                .git
                .run(&["for-each-ref", format, name], b"")
                .map_err(Trouble::Unavailable)?;
            if listed.code != 0 {
                return Err(Trouble::Unavailable(listed.reason()));
            }
            // It can also complain of others whose names begin with this one.
            let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
            let mine = listed
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '));
            if let Some((id, symbolic)) = mine.and_then(|rest| rest.split_once(' ')) {
                return if symbolic.is_empty() {
                    Ok(Some(id.to_owned()))
                } else {
                    Err(broken(format!("{name} leads to {symbolic}")))
                };
            }
            let exists = self
                .git
                .run(&["show-ref", "--exists", name], b"")
                .map_err(Trouble::Unavailable)?;
            match exists.code {
                0 => {}
                1 => return Err(broken(format!("{name}: {}", exists.reason()))),
                2 => return Ok(None),
                _ => return Err(Trouble::Unavailable(exists.reason())),
            }
        }
        Err(broken(format!("{name} is there, and leads nowhere")))
    }

    /// Whether the way to the file of a ref is as Git makes it: directories that can be read, and then a file. It can also end
    /// early, since a packed ref needs none of them. Anything else on it, such as a link to nowhere, Git takes for a ref that has no
    /// file. Then it calls the ref absent, or gives the older value that is packed, and says nothing.
    fn check_way(&self, name: &str) -> Result<(), Failure> {
        let mut way = PathBuf::new();
        for part in name.split('/') {
            way.push(part);
            let place = self.git.dir().join(&way);
            let found = fs::symlink_metadata(&place).and_then(|found| {
                if found.is_dir() {
                    fs::read_dir(&place)?;
                }
                Ok(found)
            });
            match found {
                Ok(found) if found.is_dir() => {}
                Ok(found) if found.is_file() && way == Path::new(name) => {}
                Ok(_) => {
                    let reason = format!("{}: git did not make this", way.display());
                    return Err(Failure::Corrupt(reason));
                }
                Err(error) => {
                    let reason = format!("{}: {error}", way.display());
                    return match error.kind() {
                        ErrorKind::NotFound => Ok(()),
                        ErrorKind::PermissionDenied => Err(Failure::Corrupt(reason)),
                        // Such as too many open files.
                        _ => Err(Failure::Unavailable(reason)),
                    };
                }
            }
        }
        Ok(())
    }

    /// Whether the list of packed refs is one that Git wrote. There need not be one. If it is a link to nowhere, or has nothing in it,
    /// Git says without a word that no ref is packed, and a task that is only there looks like one that nobody has started. On a
    /// pipe, Git waits for ever. It is the list of all tasks, so this says nothing of any one of them.
    fn check_packed(&self) -> Result<(), String> {
        let name = "packed-refs";
        let place = self.git.dir().join(name);
        let found = fs::symlink_metadata(&place).and_then(|found| {
            if found.is_file() {
                fs::File::open(&place)?;
            }
            Ok(found)
        });
        match found {
            // Git begins each with a line about the list itself.
            Ok(found) if found.is_file() && found.len() > 0 => Ok(()),
            Ok(_) => Err(format!("{name}: git did not write this")),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{name}: {error}")),
        }
    }

    /// Git follows one that leads to a directory, wherever that is.
    fn is_behind_a_link(&self, name: &str) -> bool {
        Path::new(name).ancestors().skip(1).any(|parent| {
            fs::symlink_metadata(self.git.dir().join(parent)).is_ok_and(|found| found.is_symlink())
        })
    }

    /// Whether each object has the bytes that its name stands for. From a tip alone, Git does not look at every tree and every
    /// earlier commit, so it is given each of them.
    fn verify(&self, newest_first: &[Raw]) -> Result<(), Trouble> {
        let ids: BTreeSet<&Id> = newest_first.iter().flat_map(Raw::ids).collect();
        let asked: String = ids.iter().map(|id| format!("{id}\n")).collect();
        let args = [
            "rev-list",
            "--no-walk",
            "--objects",
            "--verify-objects",
            "--stdin",
        ];
        let ended = self
            .git
            .run(&args, asked.as_bytes())
            .map_err(Trouble::Unavailable)?;
        let listed = String::from_utf8_lossy(&ended.stdout);
        let sound: BTreeSet<&str> = listed
            .lines()
            .filter_map(|line| line.split(' ').next())
            .collect();
        let is_sound = ended.code == 0
            && ended.stderr.is_empty()
            && ids.iter().all(|id| sound.contains(id.as_str()));
        if is_sound {
            return Ok(());
        }
        let reason = ended.reason();
        let is_named = |raw: &Raw| raw.ids().iter().any(|id| reason.contains(id.as_str()));
        match newest_first.iter().position(is_named) {
            Some(at) => {
                let after = at.checked_sub(1).and_then(|after| newest_first.get(after));
                Err(trouble(Failure::Corrupt(reason), before(after)))
            }
            None => Err(Trouble::Unavailable(reason)),
        }
    }

    /// Writes the commit, and then moves the ref, if it is still where the writer has read it. An error says only what git said.
    fn advance(&self, request: &Request, next: &Record) -> Result<(), String> {
        let record = next.to_stored()?;
        let operation = stored(&Published {
            operation: request.operation.clone(),
            record: Digest::of(&record),
        })?;
        let operation = self.write("blob", &operation)?;
        let record = self.write("blob", &record)?;
        let tree = objects::tree(&operation, &record).ok_or("git gave no name of an object")?;
        let tree = self.write("tree", &tree)?;
        let parent = request.expected.as_ref().map(|tip| tip.position.as_str());
        let commit = self.write("commit", &objects::commit(&tree, parent))?;
        let name = ref_of(&request.task);
        let from = parent.unwrap_or(&self.zero);
        let moved = self
            .git
            .run(&["update-ref", "--no-deref", &name, &commit, from], b"")?;
        if moved.code == 0 {
            Ok(())
        } else {
            Err(moved.reason())
        }
    }

    fn write(&self, kind: &str, bytes: &[u8]) -> Result<Id, String> {
        let args = ["hash-object", "-w", "--stdin", "-t", kind];
        Ok(self.git.run(&args, bytes)?.text()?.trim_end().to_owned())
    }

    /// The names of all files and links where the refs are. Git says nothing of a directory that it cannot read.
    fn files(&self) -> Result<BTreeSet<String>, String> {
        let mut names = BTreeSet::new();
        let top = NAMESPACE.trim_end_matches('/');
        self.check_way(top).map_err(|failure| match failure {
            Failure::Corrupt(reason) | Failure::Unavailable(reason) => reason,
        })?;
        let mut left = vec![top.to_owned()];
        while let Some(parent) = left.pop() {
            let failed = |error: std::io::Error| format!("{parent}: {error}");
            let entries = match fs::read_dir(self.git.dir().join(&parent)) {
                // Git takes an empty one away.
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                entries => entries.map_err(failed)?,
            };
            for entry in entries {
                let entry = entry.map_err(failed)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                // As Git does. A lock is no ref, and one without a ref beside it is of a task that has nothing yet.
                if name.starts_with('.') || name.ends_with(".lock") {
                    continue;
                }
                let name = format!("{parent}/{name}");
                if fs::symlink_metadata(entry.path()).is_ok_and(|found| found.is_dir()) {
                    left.push(name);
                } else {
                    names.insert(name);
                }
            }
        }
        Ok(names)
    }

    fn names(&self) -> Result<BTreeSet<String>, String> {
        self.check_packed()?;
        // Not in one moment, so what goes from a file into the list of packed refs in between is in the second.
        let mut names = self.files()?;
        let listed = self
            .git
            .run(&["for-each-ref", "--format=%(refname)", NAMESPACE], b"")?;
        if listed.code != 0 {
            return Err(listed.reason());
        }
        for line in listed.stderr.lines() {
            let left_out = [
                "warning: ignoring broken ref ",
                "warning: ignoring ref with broken name ",
                "warning: ignoring dangling symref ",
            ];
            let name = left_out.iter().find_map(|text| line.strip_prefix(text));
            names.insert(name.ok_or_else(|| listed.stderr.clone())?.to_owned());
        }
        let listed = String::from_utf8(listed.stdout).map_err(|error| error.to_string())?;
        names.extend(listed.lines().map(str::to_owned));
        // The link itself is among them. A task stays, whatever its ref is behind.
        names.retain(|name| task_of(name).is_some() || !self.is_behind_a_link(name));
        Ok(names)
    }
}

impl Store for GitStore {
    fn publish(&self, request: &Request) -> Result<Receipt, PublishError> {
        let history = self.history(&request.task).map_err(PublishError::Trouble)?;
        let next = match history.verdict(request) {
            Verdict::Published(receipt) => return Ok(receipt),
            Verdict::Refused(refusal) => return Err(refusal),
            Verdict::Next(record) => record,
        };
        let moved = self.advance(request, &next);
        // However that ended, and also if git says that it went well: only the history can say.
        let history = self
            .history(&request.task)
            .map_err(|trouble| PublishError::Unsure(trouble.to_string()))?;
        match history.verdict(request) {
            Verdict::Published(receipt) => Ok(receipt),
            Verdict::Refused(PublishError::Trouble(trouble)) => {
                Err(PublishError::Unsure(trouble.to_string()))
            }
            Verdict::Refused(refusal) => Err(refusal),
            Verdict::Next(_) => Err(PublishError::NotPublished(match moved {
                Ok(()) => "the ref was moved, and is back where it was".to_owned(),
                Err(reason) => reason,
            })),
        }
    }

    fn read(&self, task: &Task, wakes: &[Wake], now: Timestamp) -> Result<Latest, Trouble> {
        Ok(self.read_through(task, wakes, now)?.latest)
    }

    fn read_through(&self, task: &Task, wakes: &[Wake], now: Timestamp) -> Result<Whole, Trouble> {
        let history = self.history(task)?;
        let (record, tip) = history.latest(wakes)?;
        Ok(Whole {
            latest: Latest {
                record,
                tip,
                read_at: now,
            },
            earlier: history.earlier(),
        })
    }

    fn tasks(&self) -> Result<Vec<Listed>, Trouble> {
        let names = self.names().map_err(Trouble::Unavailable)?;
        let listed = |name: String| match task_of(&name) {
            Some(task) => Listed::Task(task),
            None => Listed::Unnamed(name),
        };
        Ok(names.into_iter().map(listed).collect())
    }
}

/// Which revision comes before this one, by what this one says. To count them is no good if one of them is not what it was: it can
/// have another history behind it.
fn before(after: Option<&Raw>) -> Option<Revision> {
    let record = Record::from_stored(&after?.record).ok()?;
    Revision::new(record.revision().get() - 1)
}

fn trouble(failure: Failure, at: Option<Revision>) -> Trouble {
    match failure {
        Failure::Corrupt(reason) => Trouble::Broken {
            at,
            why: Damage::Corrupt(reason),
        },
        Failure::Unavailable(reason) => Trouble::Unavailable(reason),
    }
}

/// Adds what was read as the next revision.
fn add(history: &mut History, raw: Raw) -> Result<(), Damage> {
    let corrupt = |reason: String| Damage::Corrupt(reason);
    let position = Position::try_from(raw.commit).map_err(|error| corrupt(error.to_string()))?;
    let published: Published =
        serde_json::from_slice(&raw.operation).map_err(|error| corrupt(error.to_string()))?;
    if published.record != Digest::of(&raw.record) {
        return Err(corrupt(
            "it is not the record that was published".to_owned(),
        ));
    }
    history.push(position, published.operation, &raw.record)
}

/// `git version 2.54.0`, and whatever follows.
fn parse_version(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.strip_prefix("git version ")?.split('.');
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}
