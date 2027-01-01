//! Real repositories, the fixtures, and a product that says what it is told to say.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use ono_handoff::facts::{ActionFact, ContentFact, Observed, ProductFacts, WorkFact};
use ono_handoff::names::{Digest, ProjectId, Revision, Scope, Timestamp};
use ono_handoff::record::{ContentRef, Contents, How, Record, Start, Task};
use ono_handoff::store::{Request, Tip};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};

pub fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

/// One that is stored. It is written as it is read.
pub fn fixture<T: DeserializeOwned + Serialize>(name: &str) -> T {
    let text = fs::read_to_string(path(name)).unwrap();
    let value: T = serde_json::from_str(&text).unwrap();
    assert_eq!(String::from_utf8(stored(&value)).unwrap(), text, "{name}");
    value
}

pub fn stored(value: &impl Serialize) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).unwrap();
    bytes.push(b'\n');
    bytes
}

pub fn digest(bytes: &[u8]) -> Digest {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Digest::try_from(hex).unwrap()
}

pub fn task(project: &str, scope: &str) -> Task {
    Task {
        project: ProjectId::try_from(project).unwrap(),
        scope: Scope::try_from(scope).unwrap(),
    }
}

pub fn revision(number: u32) -> Revision {
    Revision::new(number).unwrap()
}

/// A prompt, made against that revision.
pub fn start(id: &str, against: u32) -> Start {
    Start {
        late: None,
        id: id.try_into().unwrap(),
        against: revision(against),
        how: How::Prompt {
            session: "h:session-a".try_into().unwrap(),
            request: format!("request-{id}").as_str().try_into().unwrap(),
        },
    }
}

/// `text` makes them differ.
pub fn contents(text: &str, starts: Vec<Start>) -> Contents {
    let content = |name: &str| ContentRef {
        locator: format!("contents/{name}.md").as_str().try_into().unwrap(),
        sha256: digest(name.as_bytes()),
    };
    Contents {
        owner: "lead".to_owned().try_into().unwrap(),
        decision: content("decision"),
        acceptance: content(text),
        evidence: vec![],
        starts,
    }
}

pub fn request(task: &Task, operation: &str, expected: Option<&Tip>, next: Contents) -> Request {
    Request {
        task: task.clone(),
        operation: format!("operation-{operation}")
            .as_str()
            .try_into()
            .unwrap(),
        expected: expected.cloned(),
        next,
    }
}

/// A bare repository that is gone when the test is over.
pub struct Repository(pub PathBuf);

impl Repository {
    pub fn new() -> Self {
        Self::with(&["--bare", "--object-format=sha1"])
    }

    pub fn with(args: &[&str]) -> Self {
        let repository = Self::directory();
        repository.line(&[&["init", "--quiet"], args].concat());
        repository
    }

    /// Nothing is in it.
    pub fn directory() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("handoff-{}-{n}.git", std::process::id());
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&dir).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }

    pub fn output(&self, args: &[&str], stdin: &[u8]) -> Output {
        let mut child = Command::new("git")
            .arg("--git-dir")
            .arg(&self.0)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        child.wait_with_output().unwrap()
    }

    pub fn git(&self, args: &[&str], stdin: &[u8]) -> Vec<u8> {
        let output = self.output(args, stdin);
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    pub fn line(&self, args: &[&str]) -> String {
        let bytes = self.git(args, b"");
        String::from_utf8(bytes).unwrap().trim_end().to_owned()
    }

    pub fn write(&self, kind: &str, bytes: &[u8]) -> String {
        let id = self.git(&["hash-object", "-w", "--stdin", "-t", kind], bytes);
        String::from_utf8(id).unwrap().trim_end().to_owned()
    }

    /// A commit as the store makes them, but with whatever record.
    pub fn commit(&self, operation: &[u8], record: &[u8], parent: Option<&str>) -> String {
        let (operation, record) = (self.write("blob", operation), self.write("blob", record));
        let entries =
            format!("100644 blob {operation}\toperation.json\n100644 blob {record}\trecord.json\n");
        let tree = String::from_utf8(self.git(&["mktree"], entries.as_bytes())).unwrap();
        let parent = parent.map_or(String::new(), |id| format!("parent {id}\n"));
        let who = "ono-handoff <> 0 +0000";
        let text = format!("tree {tree}{parent}author {who}\ncommitter {who}\n\n");
        self.write("commit", text.as_bytes())
    }

    /// Where the bytes of a loose object are. They can be written to after this.
    pub fn object(&self, id: &str) -> PathBuf {
        let file = self.0.join("objects").join(&id[..2]).join(&id[2..]);
        writable(&file, 0o644);
        file
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        // If it fails, the next `cargo clean` does it.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn writable(file: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
}

/// The boundary to the product. What it has nothing on, it says so of.
#[derive(Clone, Default)]
pub struct Product {
    /// By locator.
    pub contents: BTreeMap<String, Observed<ContentFact>>,
    /// By the ID of the start.
    pub starts: BTreeMap<String, Vec<Observed<ActionFact>>>,
    /// By scope.
    pub work: BTreeMap<String, Observed<WorkFact>>,
}

/// Asked and answered at these times.
pub fn seen<T>(fact: T, asked_at: u64, answered_at: u64) -> Observed<T> {
    Observed {
        fact,
        asked_at: Timestamp(asked_at),
        answered_at: Timestamp(answered_at),
    }
}

impl ProductFacts for Product {
    fn content(&self, _: &Task, content: &ContentRef) -> Observed<ContentFact> {
        let known = self.contents.get(content.locator.as_str());
        known.copied().unwrap_or(seen(ContentFact::Unknown, 0, 0))
    }

    fn start(&self, _: &Task, start: &Start) -> Vec<Observed<ActionFact>> {
        let known = self.starts.get(start.id.as_str());
        known.cloned().unwrap_or_default()
    }

    fn work(&self, record: &Record) -> Observed<WorkFact> {
        let known = self.work.get(record.task().scope.as_str());
        known.copied().unwrap_or(seen(WorkFact::Unknown, 0, 0))
    }
}
