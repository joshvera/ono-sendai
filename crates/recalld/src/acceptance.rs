//! Exercise real SQLite failures on the private writer. Bound the database
//! page count instead of consuming free space on the host.

use crate::support::{Home, VALUE, append, named, old};
use crate::{Point, Record};
use rusqlite::ErrorCode;

fn full(record: &Record) {
    let pages: i64 = record
        .db
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    record
        .db
        .pragma_update(None, "max_page_count", pages)
        .unwrap();
}

fn assert_full(error: &crate::Error) {
    let sqlite = error
        .downcast_ref::<rusqlite::Error>()
        .expect("SQLite error");
    assert_eq!(
        sqlite.sqlite_error_code(),
        Some(ErrorCode::DiskFull),
        "{sqlite}"
    );
}

fn large_line() -> String {
    // Many distinct bytes so even a compressed part needs several pages.
    let mut text = String::new();
    for n in 0..30_000 {
        use std::fmt::Write;
        write!(text, "{n:05} ").unwrap();
    }
    text.push('\n');
    text
}

#[test]
fn no_space_after_cleanup_leaves_the_old_cursor_and_no_staged_secrets() {
    for case in ["part", "file", "rules", "result"] {
        let home = Home::new();
        let session = if case == "result" {
            "claude-test"
        } else {
            "codex-test"
        };
        let first = format!("{VALUE}\n{}", "unchanged\n".repeat(5_000));
        let input = if case == "result" {
            home.claude("test", &first)
        } else {
            home.codex("test", "first", &first)
        };
        let mut record = home.record();
        record.pass().unwrap();
        let position = home.scalar("SELECT lines FROM source");
        let before = home.scalar("SELECT bytes FROM source");
        let data = format!("{}\n{}", named(), large_line());
        match case {
            "file" => {
                home.codex("test", "second", &data);
            }
            "result" => {
                home.result("test", "out.txt", &data);
            }
            _ => {
                if case == "rules" {
                    old(&home);
                }
                append(&input, &data);
            }
        }
        let mut cleaned = false;
        let error = record
            .pass_with(&mut |r, at| {
                if at == Point::Cleaned {
                    cleaned = true;
                    full(r);
                }
                Ok(())
            })
            .unwrap_err();
        assert!(cleaned);
        assert_full(&error);
        assert!(record.status().unwrap().progress.last_error.is_some());
        assert!(!record.sessions.contains_key(session));
        assert_eq!(home.scalar("SELECT sum(lines) FROM source"), position);
        assert_eq!(home.scalar("SELECT sum(bytes) FROM source"), before);
        assert_eq!(home.scalar("SELECT count(*) FROM part WHERE rules=0"), 0);
        assert!(!home.text(session).contains(VALUE));
        home.absent(VALUE);
        record
            .db
            .pragma_update(None, "max_page_count", 1_000_000)
            .unwrap();
        record.pass().unwrap();
        assert!(record.status().unwrap().progress.last_error.is_none());
        assert_eq!(
            home.scalar("SELECT sum(lines) FROM source"),
            position + if case == "file" { 3 } else { 2 }
        );
        let stored = home.text(session);
        assert_eq!(stored.matches("29999 ").count(), 1);
        assert!(!stored.contains(VALUE));
    }
}

#[test]
fn a_full_disk_rolls_back_the_whole_first_part_and_its_session() {
    let home = Home::new();
    let mut record = home.record();
    let data = large_line();
    home.claude("full", &data);
    full(&record);
    assert_full(&record.pass().unwrap_err());
    assert_eq!(record.status().unwrap().sessions, 0);
    for table in ["source", "part"] {
        assert_eq!(home.scalar(&format!("SELECT count(*) FROM {table}")), 0);
    }
    drop(record);
    home.record().pass().unwrap();
    assert_eq!(home.text("claude-full"), data);
}

#[test]
fn forget_drops_every_cached_session_and_cursor_before_the_tombstones_are_used() {
    let home = Home::new();
    home.claude("main", &format!("{}\n", named()));
    home.write(
        ".claude/projects/-work/main/subagents/agent-worker.jsonl",
        format!("{}\n", named()),
    );
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(record.sessions.len(), 2);
    for session in record.sessions.values() {
        assert!(!session.secrets.redact_text(VALUE).contains(VALUE));
    }
    record
        .forget_with("claude-main", &mut |r| {
            assert!(r.sessions.is_empty());
            assert!(r.skipped.is_empty());
            Ok(())
        })
        .unwrap();
    record.pass().unwrap();
    assert!(record.sessions.is_empty());
    assert_eq!(record.status().unwrap().sessions, 0);
}

#[test]
fn no_space_during_maintenance_rolls_back_and_recovers_the_whole_session() {
    for forget in [true, false] {
        let home = Home::new();
        home.claude("test", &"line\n".repeat(5001));
        let mut record = home.record();
        record.pass().unwrap();
        let data = zstd::encode_all(format!("{}\n", named()).as_bytes(), 3).unwrap();
        home.db()
            .execute("UPDATE part SET data=? WHERE first=5001", [data])
            .unwrap();
        old(&home);

        // Neither deleting a row nor replacing a part normally needs more
        // pages. Make the real delete need new space on this connection only.
        record
            .db
            .execute_batch(
                "CREATE TABLE space (bytes BLOB);
             CREATE TEMP TRIGGER need_space AFTER DELETE ON part BEGIN
                INSERT INTO space VALUES(zeroblob(1048576));
             END;",
            )
            .unwrap();
        full(&record);
        if forget {
            assert_full(&record.forget("claude-test").unwrap_err());
            assert!(record.pending_delete);
            assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 1);
        } else {
            assert_full(&record.redact(&mut |_| Ok(())).unwrap_err());
        }
        assert!(record.sessions.is_empty());
        assert_eq!(home.scalar("SELECT count(*) FROM part WHERE rules=0"), 2);
        assert!(home.text("claude-test").contains(VALUE));
        drop(record);
        let mut record = home.record();
        if forget {
            record.pass().unwrap();
            assert_eq!(record.status().unwrap().sessions, 0);
            home.absent("claude-test");
        } else {
            assert_eq!(record.redact(&mut |_| Ok(())).unwrap(), 1);
            assert_eq!(record.status().unwrap().older_rules, 0);
            assert_eq!(home.text("claude-test").lines().count(), 5001);
        }
        assert!(!home.text("claude-test").contains(VALUE));
        home.absent(VALUE);
    }
}

#[test]
fn status_tracks_allocated_growth_independently_of_the_log() {
    let home = Home::new();
    let mut record = home.record();
    assert_eq!(record.status().unwrap().database_growth_bytes, 0);
    home.claude("growing", &large_line());
    record.pass().unwrap();
    let growth = record.status().unwrap().database_growth_bytes;
    assert!(growth > 0);
    assert!(record.checkpoint().unwrap());
    assert_eq!(record.status().unwrap().database_growth_bytes, growth);
    drop(record);
    assert_eq!(home.record().status().unwrap().database_growth_bytes, 0);
}
