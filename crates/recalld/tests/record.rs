mod support;
use recalld::{Point, Record};
use std::{fs, os::unix::ffi::OsStrExt};
use support::*;

#[test]
fn a_reader_has_to_release_the_log_before_redact_can_report_success() {
    let home = Home::new();
    let mut record = home.record();
    let reader = home.db();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM session")
        .unwrap();
    home.db()
        .execute("INSERT INTO forgotten VALUES(zeroblob(32))", [])
        .unwrap();
    let mut waited = false;
    record
        .redact(&mut |r| {
            if r.status()?.progress.waiting_for_readers {
                waited = true;
                reader.execute_batch("ROLLBACK")?;
            }
            Ok(())
        })
        .unwrap();
    assert!(waited, "redact returned before a reader let go of the WAL");
    assert_eq!(
        home.dir().join("record.db-wal").metadata().unwrap().len(),
        0
    );
}

#[test]
fn an_interrupted_read_does_not_mark_the_earlier_copy_clean() {
    let home = Home::new();
    let file = home.claude("early", &line(VALUE));
    let mut record = home.record();
    record.pass().unwrap();
    assert!(home.text("claude-early").contains(VALUE));
    append(&file, line(&named()));
    let err = record
        .pass_with(&mut |_, at| {
            if at == Point::Gathered {
                return Err("interrupted".into());
            }
            Ok(())
        })
        .unwrap_err();
    assert_eq!(err.to_string(), "interrupted");
    assert!(home.text("claude-early").contains(VALUE));
    record.pass().unwrap();
    assert!(!home.text("claude-early").contains(VALUE));
    assert_eq!(home.text("claude-early").lines().count(), 2);
}

#[test]
fn a_second_copy_is_read_again_once_its_names_are_out_of_memory() {
    for copy in ["shorter", "archived"] {
        for redacts in [false, true] {
            let home = Home::new();
            let first = home.codex("twice", "first", &format!("{}\nhi\n", named()));
            let text = fs::read_to_string(&first).unwrap();
            if copy == "shorter" {
                home.codex("twice", "second", &format!("{}\n", named()));
            } else {
                home.write(".codex/archived_sessions/second.jsonl", &text);
            }
            let mut record = home.record();
            record.pass().unwrap();
            assert_eq!(home.scalar("SELECT count(*) FROM source"), 1);

            // Only the second copy still says that it is a secret.
            fs::remove_file(&first).unwrap();
            home.codex("twice", "third", &format!("{VALUE}\n"));
            record
                .pass_with(&mut |_, at| match at {
                    Point::Gathered => Err("interrupted".into()),
                    _ => Ok(()),
                })
                .unwrap_err();
            if redacts {
                // This makes a new memory, which has only what the record says.
                old(&home);
                record.redact(&mut |_| Ok(())).unwrap();
            }
            record.pass().unwrap();
            // A shorter one cannot be told from a new file any more, so it is
            // stored as well. Twice is better than never.
            let sources = if copy == "shorter" { 3 } else { 2 };
            assert_eq!(home.scalar("SELECT count(*) FROM source"), sources);
            assert!(!home.text("codex-twice").contains(VALUE), "{copy}");
            home.absent(VALUE);
        }
    }
}

#[test]
fn a_second_copy_takes_the_place_of_a_file_that_is_gone() {
    let home = Home::new();
    let first = home.codex("twice", "first", "one\n");
    let second = home.write(
        ".codex/archived_sessions/second.jsonl",
        fs::read(&first).unwrap(),
    );
    let mut record = home.record();
    record.pass().unwrap();
    fs::remove_file(&first).unwrap();
    record.pass().unwrap();
    let path: Vec<u8> = home
        .db()
        .query_row("SELECT path FROM source", [], |r| r.get(0))
        .unwrap();
    assert_eq!(path, second.as_os_str().as_bytes());
}

#[test]
fn a_later_file_cleans_an_earlier_part_and_a_restarted_pass_knows_both() {
    let home = Home::new();
    let first = home.codex("branch", "one", &format!("{VALUE}\n{}", "a\n".repeat(5000)));
    home.record().pass().unwrap();
    assert!(home.text("codex-branch").contains(VALUE));
    home.codex("branch", "two", &format!("{}\n", named()));
    home.record().pass().unwrap();
    assert!(!home.text("codex-branch").contains(VALUE));
    append(&first, format!("{VALUE}\n"));
    home.record().pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 2);
    assert_eq!(home.text("codex-branch").lines().count(), 5005);
    assert!(!home.text("codex-branch").contains(VALUE));
}

#[test]
fn long_results_and_transcripts_share_names_in_either_order_and_across_restarts() {
    for transcript_names in [true, false] {
        let home = Home::new();
        let (a, b) = if transcript_names {
            (named(), VALUE.to_string())
        } else {
            (VALUE.to_string(), named())
        };
        let file = home.claude("pair", &line(&a));
        home.result("pair", "long-A.txt", &b);
        home.record().pass().unwrap();
        assert!(!home.text("claude-pair").contains(VALUE));
        append(&file, line(VALUE));
        home.result("pair", "long-B.txt", VALUE);
        home.record().pass().unwrap();
        assert!(!home.text("claude-pair").contains(VALUE));
        assert_eq!(home.text("claude-pair").lines().count(), 4);
    }
}

#[test]
fn incompatible_databases_are_untouched() {
    for ddl in ["PRAGMA user_version=42", "CREATE TABLE legacy (n INTEGER)"] {
        let home = Home::new();
        drop(home.record());
        let dir = home.dir();
        let file = dir.join("record.db");
        fs::remove_file(&file).unwrap();
        home.db().execute_batch(ddl).unwrap();
        let before = fs::read(&file).unwrap();
        assert!(Record::open(&home.0).is_err());
        assert_eq!(before, fs::read(&file).unwrap());
        assert!(!dir.join("record.db-wal").exists());
    }
}

#[test]
fn a_timestamp_change_does_not_hide_a_finished_results_names_after_restart() {
    let home = Home::new();
    let result = home.result("timestamp", "known.txt", named());
    home.record().pass().unwrap();
    std::fs::File::open(&result)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
        .unwrap();
    home.claude("timestamp", &line(VALUE));
    home.record().pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 2);
    assert!(!home.text("claude-timestamp").contains(VALUE));
}

#[test]
fn a_same_length_replacement_cannot_change_a_finished_result_or_add_names() {
    let home = Home::new();
    let first = "x".repeat(named().len());
    home.result("replaced", "out.txt", &first);
    home.record().pass().unwrap();
    let result = home.result("replaced", "out.txt", named());
    std::fs::File::open(&result)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
        .unwrap();
    home.claude("replaced", &line(VALUE));
    let mut record = home.record();
    record.pass().unwrap();
    record.pass().unwrap();
    assert_eq!(
        home.text("claude-replaced"),
        format!("{first}\n{}", line(VALUE))
    );
}
