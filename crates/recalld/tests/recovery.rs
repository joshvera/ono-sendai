//! Crash probes are ordinary test subprocesses over one temporary home. No
//! service, launchd job, or harness runs. Only the child kills itself.
mod support;
use recalld::{Point, Record};
use rusqlite::params;
use std::{env, os::unix::process::ExitStatusExt, path::Path, process::Command};
use support::*;

#[test]
fn kill_point() {
    let Some(home) = env::var_os("RECORD_TEST_HOME") else {
        return;
    };
    let point = env::var("RECORD_TEST_STOP").unwrap();
    let mut record = Record::open(Path::new(&home)).unwrap();
    let stop = || -> ! {
        // SAFETY: signal only this disposable test subprocess, never the parent.
        unsafe {
            libc::kill(libc::getpid(), libc::SIGKILL);
        }
        panic!("could not stop test subprocess");
    };
    match point.as_str() {
        "forget" => record.forget_with("claude-main", &mut |_| stop()).unwrap(),
        "redact" => {
            record.redact(&mut |_| stop()).unwrap();
        }
        "store" | "clean" => record
            .pass_with(&mut |_, at| {
                if matches!(
                    (point.as_str(), at),
                    ("store", Point::Stored) | ("clean", Point::Cleaned)
                ) {
                    stop()
                }
                Ok(())
            })
            .unwrap(),
        _ => unreachable!(),
    }
    panic!("did not reach crash point");
}

fn crash(home: &Home, point: &str) {
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", "kill_point"])
        .env("RECORD_TEST_HOME", &home.0)
        .env("RECORD_TEST_STOP", point)
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[test]
fn a_killed_copy_reopens_at_exactly_the_first_uncommitted_line() {
    let home = Home::new();
    let data = format!("{}last\n", "earlier\n".repeat(5000));
    home.claude("main", &data);
    crash(&home, "store");
    assert_eq!(home.scalar("SELECT lines FROM source"), 5000);
    assert_eq!(home.scalar("SELECT sum(lines) FROM part"), 5000);
    home.record().pass().unwrap();
    assert_eq!(home.text("claude-main"), data);
}

#[test]
fn killing_after_cleanup_cannot_resurrect_a_secret_or_skip_the_new_line() {
    for scenario in ["older", "part", "other", "file"] {
        let home = Home::new();
        let first = format!("{VALUE}\n{}", "unchanged\n".repeat(5000));
        let (session, path, before, after) = if scenario == "file" {
            (
                "codex-main",
                home.codex("main", "first", &first),
                5002,
                5004,
            )
        } else {
            ("claude-main", home.claude("main", &first), 5001, 5002)
        };
        home.record().pass().unwrap();
        if scenario == "older" {
            old(&home);
        }
        if scenario == "file" {
            home.codex("main", "second", &format!("{}\n", named()));
        } else if scenario == "other" {
            home.result("main", "long.txt", named());
        } else {
            append(&path, format!("{}\n", named()));
        }
        crash(&home, "clean");
        assert_eq!(home.scalar("SELECT sum(lines) FROM source"), before);
        assert!(!home.text(session).contains(VALUE));
        home.absent(VALUE);
        home.record().pass().unwrap();
        assert_eq!(home.scalar("SELECT sum(lines) FROM source"), after);
        assert!(!home.text(session).contains(VALUE));
        home.absent(VALUE);
    }
}

#[test]
fn a_killed_forget_resumes_from_the_family_tombstones() {
    let home = Home::new();
    home.claude("main", "retire-this-line\n");
    home.write(
        ".claude/projects/-work/main/subagents/agent-sub.jsonl",
        "another-line\n",
    );
    home.record().pass().unwrap();
    crash(&home, "forget");
    let mut record = home.record();
    record.pass().unwrap();
    for table in ["session", "source", "part"] {
        assert_eq!(home.scalar(&format!("SELECT count(*) FROM {table}")), 0);
    }
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 2);
    home.absent("claude-main");
    home.absent("retire-this-line");
}

fn older_secret(home: &Home, id: &str) {
    let data = format!(
        "{}{}last\n",
        "ordinary\n".repeat(5000),
        "continued\n".repeat(5000)
    );
    home.claude(id, &data);
    home.record().pass().unwrap();
    let db = home.db();
    // A previous version kept a line now covered by the password rule.
    let payload = zstd::encode_all(format!("{}\n", named()).as_bytes(), 3).unwrap();
    db.execute(
        "UPDATE part SET data=? WHERE first=10001 AND source IN (
        SELECT f.id FROM source f JOIN session s ON s.id=f.session WHERE s.name=?)",
        params![payload, format!("claude-{id}")],
    )
    .unwrap();
    old(home);
}

#[test]
fn a_killed_redact_never_upgrades_half_a_session() {
    let home = Home::new();
    older_secret(&home, "one");
    older_secret(&home, "two");
    assert_eq!(home.scalar("SELECT count(*) FROM part"), 6);
    crash(&home, "redact");
    let mut record = home.record();
    assert_eq!(record.status().unwrap().older_rules, 1);
    assert_eq!(home.scalar("SELECT count(*) FROM part WHERE rules=0"), 3);
    assert_eq!(record.redact(&mut |_| Ok(())).unwrap(), 1);
    assert_eq!(record.status().unwrap().older_rules, 0);
    assert_eq!(home.scalar("SELECT count(*) FROM part WHERE rules=0"), 0);
    for name in ["claude-one", "claude-two"] {
        assert!(!home.text(name).contains(VALUE));
        assert_eq!(home.text(name).lines().count(), 10001);
    }
    home.absent(VALUE);
}

#[test]
fn a_reader_delays_both_maintenance_commands_and_neither_leaves_bytes() {
    for erase in [false, true] {
        let home = Home::new();
        older_secret(&home, "sample");
        let mut record = home.record();
        let reader = home.db();
        reader.execute_batch("BEGIN; SELECT * FROM part").unwrap();
        // Check that the literal is observable in this small zstd frame,
        // so checking every file again after the checkpoint is meaningful.
        assert!(home.contains_bytes(VALUE));
        assert!(home.contains_bytes("claude-sample"));
        let mut blocked = false;
        let mut progress = |r: &Record| {
            if r.status()?.progress.waiting_for_readers {
                blocked = true;
                assert!(home.dir().join("record.db-wal").metadata()?.len() > 0);
                reader.execute_batch("ROLLBACK")?;
            }
            Ok(())
        };
        if erase {
            record.forget_with("claude-sample", &mut progress).unwrap();
        } else {
            assert_eq!(record.redact(&mut progress).unwrap(), 1);
        }
        assert!(blocked);
        assert!(!record.status().unwrap().progress.waiting_for_readers);
        assert_eq!(
            home.dir().join("record.db-wal").metadata().unwrap().len(),
            0
        );
        assert!(!home.text("claude-sample").contains(VALUE));
        home.absent(VALUE);
        if erase {
            home.absent("claude-sample");
        }
    }
}
