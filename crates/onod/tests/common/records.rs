//! A bare repository with the records of handoffs, for tests. The store itself makes them.
#![allow(dead_code)]
use ono_handoff::{
    git::{GitStore, ref_of},
    names::{
        Digest, Locator, OperationId, Position, ProjectId, RequestId, Revision, Role, Scope,
        SessionAddress, StartId, Timestamp,
    },
    record::{ContentRef, Contents, How, Start, Task},
    store::{Receipt, Request, Store, Trouble},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Such an ID as ono gives.
pub const PROJECT: &str = "00000000-0000-4000-8000-000000000001.project.0";
pub const OTHER: &str = "other";
/// The one task of each project.
pub const SCOPE: &str = "task";

/// The digest of an offer that nobody has written.
pub fn offer(number: u32) -> Digest {
    Digest::try_from(format!("{number:064x}")).unwrap()
}
pub fn text(locator: &str, sha256: Digest) -> ContentRef {
    let locator = Locator::try_from(locator).unwrap();
    ContentRef { locator, sha256 }
}
/// A start of this revision, by a prompt with this number.
pub fn prompt(revision: u32, number: u32, session: &str) -> Start {
    Start {
        late: None,
        id: StartId::try_from(format!("start-{number}")).unwrap(),
        against: Revision::new(revision).unwrap(),
        how: How::Prompt {
            session: SessionAddress::try_from(session).unwrap(),
            request: RequestId::try_from(format!("prompt-{number}")).unwrap(),
        },
    }
}
pub fn task(project: &ProjectId) -> Task {
    Task {
        project: project.clone(),
        scope: Scope::try_from(SCOPE).unwrap(),
    }
}

pub struct Repository(PathBuf);
impl Repository {
    /// In place of whatever is there.
    pub fn new(path: &Path) -> Self {
        for old in [path.to_owned(), aside(path)] {
            let _ = fs::remove_dir_all(old);
        }
        let own = Self(path.to_owned());
        own.git(&["init", "-q", "--bare", "--ref-format=files"]);
        own
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    pub fn store(&self) -> GitStore {
        GitStore::open(&self.0).unwrap()
    }

    /// Nothing of the configuration of whoever runs this counts.
    pub fn git(&self, args: &[&str]) {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        let command = command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        let done = command.arg("--git-dir").arg(&self.0).args(args).output();
        let done = done.unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    }

    /// The next revision, which keeps the starts of those before. It can bring a prompt with its
    /// own number, to this session.
    pub fn publish(
        &self,
        project: &ProjectId,
        revision: u32,
        offers: Vec<ContentRef>,
        prompts: Option<&str>,
    ) -> Result<Receipt, String> {
        let new = prompts.map(|session| prompt(revision, revision, session));
        self.publish_with(project, revision, offers, new.into_iter().collect())
    }
    /// The same with any number of new starts.
    pub fn publish_with(
        &self,
        project: &ProjectId,
        revision: u32,
        offers: Vec<ContentRef>,
        new: Vec<Start>,
    ) -> Result<Receipt, String> {
        let store = self.store();
        let task = task(project);
        let before = match store.read(&task, &[], Timestamp(1)) {
            Ok(latest) => Some(latest),
            Err(Trouble::Nothing) => None,
            Err(trouble) => return Err(trouble.to_string()),
        };
        let mut starts = before
            .as_ref()
            .map(|latest| latest.record.contents().starts.clone())
            .unwrap_or_default();
        starts.extend(new);
        let note = text("notes/evidence.md", offer(9));
        let next = Contents {
            owner: Role::Orchestrator,
            decision: text("notes/decision.md", offer(7)),
            acceptance: text("notes/acceptance.md", offer(8)),
            evidence: [note].into_iter().chain(offers).collect(),
            starts,
        };
        let request = Request {
            task,
            operation: OperationId::try_from(format!("operation-{revision}")).unwrap(),
            expected: before.map(|latest| latest.tip),
            next,
        };
        store
            .publish(&request)
            .map_err(|error| format!("{error:?}"))
    }

    /// The ref of its task, as nobody but a test moves it.
    pub fn set(&self, project: &ProjectId, to: &Position) -> Result<(), String> {
        self.git(&["update-ref", &ref_of(&task(project)), to.as_str()]);
        Ok(())
    }
    /// The commit of a revision goes, or comes back.
    pub fn hide(&self, revision: &Position, hidden: bool) -> Result<(), String> {
        let (directory, name) = revision.as_str().split_at(2);
        let object = self.0.join("objects").join(directory).join(name);
        moves(&object, &object.with_extension("hidden"), hidden)
    }
    /// The whole repository goes, or comes back.
    pub fn goes(&self, gone: bool) -> Result<(), String> {
        moves(&self.0, &aside(&self.0), gone)
    }
}

fn aside(path: &Path) -> PathBuf {
    path.with_extension("aside")
}
fn moves(here: &Path, there: &Path, away: bool) -> Result<(), String> {
    let (from, to) = if away { (here, there) } else { (there, here) };
    fs::rename(from, to).map_err(|error| error.to_string())
}
