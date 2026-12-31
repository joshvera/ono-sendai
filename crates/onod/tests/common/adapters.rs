//! Adapters of projects, for tests: real programs, and approvals that this user writes in place of an administrator.
#![allow(dead_code)]
use ono_handoff::names::{Digest, ProjectId};
use onod::handoff::adapter::{Approval, Approved, Asking, Limits, ProjectAdapters, Turns};
use std::{
    fs::{self, Permissions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// When a person approved whatever a test sets.
pub const APPROVED_AT: u64 = 1_700_000_000_000;

/// Long enough for a busy machine. Only a test that waits for the end of it has shorter ones.
pub const LONG: Limits = Limits {
    question: Duration::from_secs(20),
    call: Duration::from_secs(40),
    with_ono: Duration::from_secs(60),
};

/// One onod's directory and the administrator's.
pub struct Setup {
    pub root: PathBuf,
    pub adapters: ProjectAdapters,
    pub turns: Turns,
}
impl Setup {
    /// `root` is a directory of the test, which removes it.
    pub fn new(root: &Path) -> Self {
        let etc = root.join("etc");
        fs::create_dir_all(&etc).unwrap();
        fs::set_permissions(&etc, Permissions::from_mode(0o755)).unwrap();
        let owner = fs::metadata(&etc).unwrap().uid();
        Self {
            root: root.to_owned(),
            adapters: ProjectAdapters::at(etc, owner).with_limits(LONG),
            turns: Turns::default(),
        }
    }

    pub fn with_limits(mut self, question: u64, call: u64) -> Self {
        self.adapters = self.adapters.with_limits(Limits {
            question: Duration::from_millis(question),
            call: Duration::from_millis(call),
            ..LONG
        });
        self
    }

    /// For a caller that waits as long as it takes.
    pub fn asking<'a>(&'a self, project: &'a ProjectId) -> Asking<'a> {
        Asking::new(&self.adapters, project, &self.turns, &|| true)
    }

    /// Where a person has the program, before `ono handoff adapter set` keeps a copy of it.
    pub fn program(&self, project: &ProjectId) -> PathBuf {
        self.root
            .join(format!("program-{}", project.as_file_name()))
    }

    /// A shell script becomes the adapter of this project, as a person sets it.
    pub fn set(&self, project: &ProjectId, script: &str) -> Digest {
        let program = self.program(project);
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        self.set_file(project, &program)
    }
    pub fn set_file(&self, project: &ProjectId, program: &Path) -> Digest {
        let sha256 = self.keep(project, &fs::read(program).unwrap());
        self.approve(
            project,
            Some(Approved {
                path: program.to_str().unwrap().into(),
                sha256: sha256.clone(),
                at: APPROVED_AT,
            }),
        );
        sha256
    }
    /// What an administrator does before the approval. The command for that is in `crates/ono`.
    pub fn keep(&self, project: &ProjectId, program: &[u8]) -> Digest {
        let sha256 = Digest::of(program);
        let copy = self.adapters.copy(project, &sha256);
        let folder = copy.parent().unwrap();
        fs::create_dir_all(folder).unwrap();
        fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
        let new = folder.join(".new");
        fs::write(&new, program).unwrap();
        fs::set_permissions(&new, Permissions::from_mode(0o555)).unwrap();
        fs::rename(&new, copy).unwrap();
        sha256
    }
    pub fn approve(&self, project: &ProjectId, adapter: Option<Approved>) {
        let project_of = project.clone();
        let approval = Approval {
            project: project_of,
            adapter,
        };
        let file = self.adapters.file(project);
        fs::write(&file, serde_json::to_vec(&approval).unwrap()).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    }
}

/// Reads one question after the other, and has its ID in `$id` and its kind in `$ask` for `body`.
pub fn answering(body: &str) -> String {
    format!(
        r#"while read -r line; do
rest=${{line#*\"id\":\"}}; id=${{rest%%\"*}}
rest=${{line#*\"ask\":\"}}; ask=${{rest%%\"*}}
say() {{ printf '{{"id":"%s","answer":%s}}\n' "$id" "$1"; }}
{body}
done"#
    )
}

/// The same answer to every question of a kind.
pub fn saying(content: &str, start: &str, work: &str) -> String {
    answering(&format!(
        "case $ask in content) say '{content}';; start) say '{start}';; work) say '{work}';; esac"
    ))
}
