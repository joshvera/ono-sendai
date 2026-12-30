//! The fixture is a store as real Git keeps it, and every item has a name there of its own.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ono_handoff::git::{NAMESPACE, Published, item_of, ref_of};
use ono_handoff::names::{Digest, OperationId, ProjectId, Scope};
use ono_handoff::record::{Item, Record};
use ono_handoff::store::{Receipt, Request, Tip, Wake};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/falsifier")
        .join(name)
}

fn fixture<T: DeserializeOwned + Serialize>(name: &str) -> T {
    let text = fs::read_to_string(path(name)).unwrap();
    let value: T = serde_json::from_str(&text).unwrap();
    let written = serde_json::to_string_pretty(&value).unwrap();
    assert_eq!(
        format!("{written}\n"),
        text,
        "{name} is written as it is read"
    );
    value
}

fn digest(bytes: &[u8]) -> Digest {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Digest::try_from(hex).unwrap()
}

fn item(project: &str, scope: &str) -> Item {
    Item {
        project: ProjectId::try_from(project).unwrap(),
        scope: Scope::try_from(scope).unwrap(),
    }
}

/// A bare repository that is gone when the test is over.
struct Repository(PathBuf);

impl Repository {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-{}.git", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let repository = Self(dir);
        repository.git(
            &["init", "--quiet", "--bare", "--object-format=sha1"],
            Stdio::null(),
        );
        repository
    }

    fn git(&self, args: &[&str], stdin: Stdio) -> Vec<u8> {
        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&self.0)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(stdin)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn line(&self, args: &[&str]) -> String {
        String::from_utf8(self.git(args, Stdio::null()))
            .unwrap()
            .trim_end()
            .to_owned()
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        // If it fails, the next `cargo clean` does it.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_store_of_the_falsifier_has_what_was_asked_for() {
    let store = Repository::new("falsifier");
    let stream = File::open(path("store.fast-import")).unwrap();
    store.git(&["fast-import", "--quiet"], Stdio::from(stream));

    let mut before: Option<Tip> = None;
    let requests: [Request; 2] = [fixture("requests/1.json"), fixture("requests/2.json")];
    let commits = store.line(&["rev-list", "--reverse", &ref_of(&requests[0].item)]);
    let commits: Vec<&str> = commits.lines().collect();
    assert_eq!(commits.len(), requests.len());

    for (index, (request, commit)) in requests.iter().zip(commits).enumerate() {
        assert_eq!(
            request.expected, before,
            "it goes on from the tip that was read"
        );
        let parents = store.line(&["show", "--no-patch", "--format=%P", commit]);
        assert_eq!(
            parents,
            before.map_or(String::new(), |tip| tip.position.to_string())
        );
        assert_eq!(
            store.line(&["ls-tree", "--name-only", commit]),
            "operation.json\nrecord.json"
        );

        let bytes = store.git(
            &["cat-file", "blob", &format!("{commit}:record.json")],
            Stdio::null(),
        );
        assert_eq!(
            bytes,
            fs::read(path(&format!("records/{}.json", index + 1))).unwrap()
        );
        let record: Record = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (record.item(), record.contents()),
            (&request.item, &request.next)
        );

        let published = store.git(
            &["cat-file", "blob", &format!("{commit}:operation.json")],
            Stdio::null(),
        );
        let published: Published = serde_json::from_slice(&published).unwrap();
        assert_eq!(
            published,
            Published {
                operation: request.operation.clone(),
                record: digest(&bytes)
            }
        );
        before = Some(Tip {
            revision: record.revision(),
            record: published.record,
            position: commit.try_into().unwrap(),
        });
    }

    let [_, last] = requests;
    let receipt = Receipt {
        item: last.item,
        operation: last.operation,
        tip: before.unwrap(),
    };
    assert_eq!(receipt, fixture("receipt.json"));
}

#[test]
fn the_late_wake_is_of_the_first_revision() {
    let first = fs::read(path("records/1.json")).unwrap();
    let wake: Wake = fixture("wake.json");
    assert_eq!(wake.record, digest(&first));

    let receipt: Receipt = fixture("receipt.json");
    let later = receipt.wake();
    assert_eq!(
        (&later.item, later.revision, &later.record),
        (&wake.item, receipt.tip.revision, &receipt.tip.record)
    );
    assert!(later.revision > wake.revision);
}

#[test]
fn each_item_has_a_ref_that_git_and_the_disk_tell_from_others() {
    let store = Repository::new("names");
    let projects = [
        "p",
        "P",
        "a:b",
        "a.b",
        "a..b",
        "a_b",
        "a-b",
        "x.lock",
        ".",
        "..",
        ".a",
        "44fd-0.project.0",
        "2e",
    ];
    let mut names: Vec<String> = Vec::new();
    for project in projects {
        let item = item(project, "item");
        let name = ref_of(&item);
        store.git(&["check-ref-format", &name], Stdio::null());
        assert_eq!(item_of(&name), Some(item));
        assert_eq!(name, name.to_lowercase(), "a disk may not tell case apart");
        names.push(name);
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), projects.len());
    assert_eq!(
        ref_of(&item("h:P.0", "s-1")),
        "refs/ono-handoff/v1/h%3a%50%2e0/s-1"
    );
}

#[test]
fn a_ref_that_no_item_has_is_not_taken_for_one() {
    for rest in [
        "p", "p/", "/s", "p/s/t", "P/s", "p/S", "p%2E0/s", "p%70/s", "p%/s", "p%2/s", "p%+f/s",
        "p%ff/s", ".p/s",
    ] {
        assert_eq!(item_of(&format!("{NAMESPACE}{rest}")), None, "{rest}");
    }
    assert_eq!(item_of("refs/heads/p/s"), None);
}

#[test]
fn a_project_whose_ref_would_be_too_long_is_refused() {
    assert!(ProjectId::try_from("p".repeat(128)).is_ok());
    assert!(ProjectId::try_from("P".repeat(66)).is_ok());
    assert!(ProjectId::try_from("P".repeat(67)).is_err());
    assert!(OperationId::try_from("short").is_err());
}
