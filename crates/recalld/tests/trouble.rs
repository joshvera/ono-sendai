//! What goes wrong with one file or one session. It stays there, is said in the
//! status, and never costs a secret: a file that was not read can name one.
mod support;
use recalld::{Point, Record};
use rusqlite::params;
use serde_json::json;
use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use support::*;

const AGY: &str = "{\"type\":\"USER_INPUT\",\"content\":\"start\"}\n";

/// One healthy session of each harness.
fn healthy(home: &Home) -> [(&'static str, PathBuf); 4] {
    let files = [
        ("claude-good", home.claude("good", &line("one"))),
        ("codex-good", home.codex("good", "good", "one\n")),
        ("agy-good", home.agy("good", AGY)),
        (
            "pi-good",
            home.write(
                ".pi/agent/sessions/good.jsonl",
                "{\"type\":\"session\",\"id\":\"good\"}\n",
            ),
        ),
    ];
    for (_, path) in &files {
        age(path);
    }
    files
}

fn is_recorded(home: &Home, name: &str) -> bool {
    home.db()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM session WHERE name=?)",
            [name],
            |r| r.get(0),
        )
        .unwrap()
}

/// Neither the first pass nor the next one stops at it.
fn assert_only_one_is_left(home: &Home, record: &mut Record, case: &str) {
    for _ in 0..2 {
        record.pass().unwrap();
        let progress = record.status().unwrap().progress;
        assert!(progress.last_error.is_some(), "{case}: nothing is said");
        assert_eq!(progress.behind, 1, "{case}");
        for name in ["claude-good", "codex-good", "agy-good", "pi-good"] {
            assert!(is_recorded(home, name), "{case}: {name} was not copied");
        }
    }
}

fn assert_all_is_well(record: &mut Record) {
    record.pass().unwrap();
    let progress = record.status().unwrap().progress;
    assert_eq!(progress.last_error, None);
    assert_eq!(progress.behind, 0);
}

/// Codex compresses a file, and is not done yet.
fn half_compressed(path: &Path) -> PathBuf {
    let zipped = path.with_extension("jsonl.zst");
    let whole = zstd::encode_all(&fs::read(path).unwrap()[..], 3).unwrap();
    fs::write(&zipped, &whole[..whole.len() / 2]).unwrap();
    fs::remove_file(path).unwrap();
    zipped
}

fn finish(zipped: &Path, text: &str) {
    fs::write(zipped, zstd::encode_all(text.as_bytes(), 3).unwrap()).unwrap();
}

#[test]
fn a_transcript_that_grows_after_it_was_listed_is_copied_with_what_came() {
    for nth in 0..4 {
        let home = Home::new();
        let files = healthy(&home);
        let (name, active) = &files[nth];
        let mut record = home.record();
        let mut is_listed = false;
        record
            .pass_with(&mut |_, at| {
                if at == Point::Reading && !is_listed {
                    is_listed = true;
                    append(active, "came later\n");
                }
                Ok(())
            })
            .unwrap();
        let status = record.status().unwrap();
        assert_eq!(status.progress.last_error, None, "{name}");
        assert_eq!(status.sessions, 4, "{name}");
        assert!(home.text(name).ends_with("came later\n"), "{name}");
        // Its new size was stored with it, so it is not read again.
        record
            .pass_with(&mut |_, at| {
                assert_eq!(at, Point::Reading, "{name}");
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn a_file_that_vanishes_after_it_was_listed_holds_up_no_other() {
    let home = Home::new();
    healthy(&home);
    // The newest, so it is looked at first.
    let gone = home.codex("gone", "gone", "one\n");
    let mut record = home.record();
    let mut is_listed = false;
    record
        .pass_with(&mut |_, _| {
            if !is_listed {
                is_listed = true;
                fs::remove_file(&gone)?;
            }
            Ok(())
        })
        .unwrap();
    let status = record.status().unwrap();
    assert_eq!(status.sessions, 4);
    assert!(status.progress.last_error.is_some());
    assert_all_is_well(&mut record);
}

#[test]
fn a_transcript_that_cannot_be_unpacked_holds_up_no_other() {
    let home = Home::new();
    healthy(&home);
    let zipped = half_compressed(&home.codex("half", "half", "one\n"));
    let mut record = home.record();
    assert_only_one_is_left(&home, &mut record, "half a file");
    finish(&zipped, &format!("{}\none\n", meta("half", None)));
    assert_all_is_well(&mut record);
    assert!(home.text("codex-half").ends_with("one\n"));
}

#[test]
fn what_may_not_be_read_holds_up_no_other() {
    // SAFETY: geteuid has no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return; // Root may read all of it.
    }
    let home = Home::new();
    healthy(&home);
    let file = home.claude("closed", &line("one"));
    fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
    let mut record = home.record();
    assert_only_one_is_left(&home, &mut record, "file");
    fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
    assert_all_is_well(&mut record);

    // Nobody can say how many sessions are in a directory.
    let inside = home.write(".codex/sessions/closed/one.jsonl", meta("inside", None));
    append(&inside, "\n");
    let folder = inside.parent().unwrap();
    fs::set_permissions(folder, Permissions::from_mode(0o000)).unwrap();
    home.claude("later", &line("one"));
    record.pass().unwrap();
    assert!(is_recorded(&home, "claude-later"));
    assert!(record.status().unwrap().progress.last_error.is_some());
    fs::set_permissions(folder, Permissions::from_mode(0o700)).unwrap();
    assert_all_is_well(&mut record);
    assert!(is_recorded(&home, "codex-inside"));
}

#[test]
fn a_session_that_contradicts_itself_holds_up_no_other() {
    for case in ["two parents", "cycle"] {
        let home = Home::new();
        healthy(&home);
        let codex = |file: &str, id: &str, parent: Option<&str>| {
            home.write(
                &format!(".codex/sessions/{file}.jsonl"),
                format!("{}\n", meta(id, parent)),
            );
        };
        if case == "cycle" {
            codex("one", "itself", Some("itself"));
        } else {
            codex("one", "torn", Some("good"));
            codex("two", "torn", None);
        }
        let mut record = home.record();
        assert_only_one_is_left(&home, &mut record, case);
        assert_eq!(record.status().unwrap().sessions, 4, "{case}");
    }
}

#[test]
fn a_damaged_part_holds_up_neither_a_pass_nor_redact_for_the_others() {
    let home = Home::new();
    let files = healthy(&home);
    let path = home.claude("bad", &line("one"));
    let mut record = home.record();
    record.pass().unwrap();
    let changed = home
        .db()
        .execute(
            "UPDATE part SET data=? WHERE source=(SELECT f.id FROM source f
             JOIN session s ON s.id=f.session WHERE s.name='claude-bad')",
            params![b"damaged".to_vec()],
        )
        .unwrap();
    assert_eq!(changed, 1);
    append(&path, line("two"));
    append(&files[0].1, line("two"));
    record.pass().unwrap();
    assert_eq!(home.text("claude-good"), line("one") + &line("two"));
    let progress = record.status().unwrap().progress;
    assert!(progress.last_error.unwrap().contains("claude-bad"));
    assert_eq!(progress.behind, 1);

    old(&home);
    let error = record.redact(&mut |_| Ok(())).unwrap_err().to_string();
    assert!(error.contains("claude-bad"), "{error}");
    assert_eq!(record.status().unwrap().older_rules, 1);
}

#[test]
fn names_of_a_file_that_cannot_be_read_are_not_taken_for_none() {
    for case in ["packed", "moved", "folder", "young result"] {
        let home = Home::new();
        // SAFETY: geteuid has no arguments and cannot fail.
        if case == "folder" && unsafe { libc::geteuid() } == 0 {
            continue;
        }
        let (session, names) = if case == "young result" {
            let path = home.result("pair", "names.txt", named());
            ("claude-pair", path)
        } else {
            let path = home.codex("pair", "sub/names", &format!("{}\n", named()));
            ("codex-pair", path)
        };
        let whole = fs::read_to_string(&names).unwrap();
        home.record().pass().unwrap();

        // It is there, but nobody can read the name when the copy comes.
        let mut zipped = None;
        match case {
            "packed" => zipped = Some(half_compressed(&names)),
            "moved" => {
                let half = half_compressed(&names);
                let to = home.0.join(".codex/archived_sessions/names.jsonl.zst");
                fs::create_dir_all(to.parent().unwrap()).unwrap();
                fs::rename(half, &to).unwrap();
                zipped = Some(to);
            }
            "folder" => {
                fs::set_permissions(names.parent().unwrap(), Permissions::from_mode(0o000))
                    .unwrap();
            }
            _ => fs::write(&names, &whole).unwrap(),
        }
        if session == "codex-pair" {
            home.codex("pair", "repeats", &format!("{VALUE}\n"));
        } else {
            home.claude("pair", &line(VALUE));
        }
        let mut record = home.record();
        record.pass().unwrap();
        assert!(!home.text(session).contains(VALUE), "{case}");
        assert_eq!(home.scalar("SELECT count(*) FROM source"), 1, "{case}");
        assert!(
            record.status().unwrap().progress.last_error.is_some(),
            "{case}"
        );
        home.absent(VALUE);

        match (&zipped, case) {
            (Some(zipped), _) => finish(zipped, &whole),
            (None, "folder") => {
                fs::set_permissions(names.parent().unwrap(), Permissions::from_mode(0o700)).unwrap()
            }
            _ => age(&names),
        }
        assert_all_is_well(&mut record);
        assert_eq!(home.scalar("SELECT count(*) FROM source"), 2, "{case}");
        home.absent(VALUE);
    }
}

#[test]
fn a_file_that_comes_back_broken_is_waited_for_after_a_pass_without_it() {
    let home = Home::new();
    let names = home.codex("pair", "names", &format!("{}\n", named()));
    let whole = fs::read_to_string(&names).unwrap();
    home.record().pass().unwrap();
    let mut record = home.record();
    // A pass goes through while the file is away, and learns nothing from it.
    let away = home.0.join("elsewhere.jsonl");
    fs::rename(&names, &away).unwrap();
    let repeats = home.codex("pair", "repeats", "first\n");
    record.pass().unwrap();
    fs::rename(&away, &names).unwrap();
    let zipped = half_compressed(&names);
    append(&repeats, format!("{VALUE}\n"));
    record.pass().unwrap();
    assert!(!home.text("codex-pair").contains(VALUE));
    assert!(record.status().unwrap().progress.last_error.is_some());
    home.absent(VALUE);
    finish(&zipped, &whole);
    assert_all_is_well(&mut record);
    assert!(home.text("codex-pair").contains("first\n"));
    home.absent(VALUE);
}

#[test]
fn a_file_whose_names_are_known_holds_up_no_other_file_of_its_session() {
    // SAFETY: geteuid has no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return; // Root may read all of it.
    }
    let home = Home::new();
    let names = home.codex("pair", "names", &format!("{}\n", named()));
    let repeats = home.codex("pair", "repeats", "first\n");
    let mut record = home.record();
    record.pass().unwrap();
    append(&names, "second\n");
    fs::set_permissions(&names, Permissions::from_mode(0o000)).unwrap();
    append(&repeats, format!("{VALUE}\n"));
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT sum(lines) FROM source"), 5);
    assert!(record.status().unwrap().progress.last_error.is_some());
    home.absent(VALUE);
}

#[test]
fn a_transcript_whose_names_are_known_holds_up_no_long_result() {
    // SAFETY: geteuid has no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return; // Root may read all of it.
    }
    let home = Home::new();
    let names = home.claude("main", &format!("{}\n", named()));
    let mut record = home.record();
    record.pass().unwrap();
    // Whose it is can be told from its path, so nobody finds out before the copy.
    append(&names, "second\n");
    fs::set_permissions(&names, Permissions::from_mode(0o000)).unwrap();
    home.result("main", "out.txt", format!("{VALUE}\n"));
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT sum(lines) FROM source"), 2);
    assert!(record.status().unwrap().progress.last_error.is_some());
    home.absent(VALUE);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Return {
    Moved,
    Compressed,
    Retimed,
    Result,
    Unchanged,
}

#[test]
fn a_return_after_archiving_cleans_the_record() {
    returning_file(Return::Moved, false);
    returning_file(Return::Moved, true);
}

#[test]
fn a_return_after_compression_cleans_the_record() {
    returning_file(Return::Compressed, false);
    returning_file(Return::Compressed, true);
}

#[test]
fn a_return_after_a_touch_cleans_the_record() {
    returning_file(Return::Retimed, false);
    returning_file(Return::Retimed, true);
}

#[test]
fn a_return_of_a_long_result_cleans_the_transcript() {
    returning_file(Return::Result, false);
    returning_file(Return::Result, true);
}

#[test]
fn a_return_with_the_original_stamp_cleans_the_record() {
    returning_file(Return::Unchanged, false);
    returning_file(Return::Unchanged, true);
}

fn returning_file(case: Return, restart: bool) {
    let home = Home::new();
    let (session, names) = if case == Return::Result {
        ("claude-pair", home.result("pair", "names.txt", named()))
    } else {
        (
            "codex-pair",
            home.codex("pair", "names", &format!("{}\n", named())),
        )
    };
    home.record().pass().unwrap();
    let away = home.0.join("away");
    fs::rename(&names, &away).unwrap();
    let repeats = if case == Return::Result {
        home.claude("pair", &line(VALUE))
    } else {
        home.codex("pair", "repeats", &format!("{VALUE}\n"))
    };
    let mut record = home.record();
    assert_all_is_well(&mut record);
    assert!(!record.knows(session, VALUE));
    assert!(home.text(session).contains(VALUE));
    if restart {
        drop(record);
        record = home.record();
    }
    match case {
        Return::Moved => {
            let dir = home.0.join(".codex/archived_sessions");
            fs::create_dir_all(&dir).unwrap();
            fs::rename(away, dir.join("names.jsonl")).unwrap();
        }
        Return::Compressed => {
            let bytes = zstd::encode_all(&fs::read(away).unwrap()[..], 3).unwrap();
            fs::write(names.with_extension("jsonl.zst"), bytes).unwrap();
        }
        Return::Unchanged | Return::Retimed | Return::Result => {
            fs::rename(away, &names).unwrap();
            if case != Return::Unchanged {
                fs::File::open(&names)
                    .unwrap()
                    .set_modified(
                        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1234567890),
                    )
                    .unwrap();
            }
        }
    }
    if restart {
        record
            .pass_with(&mut |_, point| {
                if point == Point::Gathered {
                    return Err("stop before cleaning".into());
                }
                Ok(())
            })
            .unwrap_err();
        assert!(!record.knows(session, VALUE));
        assert!(home.text(session).contains(VALUE));
    }
    assert_all_is_well(&mut record);
    assert!(
        record.knows(session, VALUE),
        "{case:?}: did not read the returning file"
    );
    assert!(
        !home.text(session).contains(VALUE),
        "{case:?}: the writer knows a value still stored in clear text"
    );
    home.absent(VALUE);
    record
        .pass_with(&mut |_, point| {
            assert_eq!(point, Point::Reading, "did not settle after {case:?}");
            Ok(())
        })
        .unwrap();
    append(&repeats, "next\n");
    assert_all_is_well(&mut record);
    assert!(home.text(session).ends_with("next\n"));
    assert!(!home.text(session).contains(VALUE));
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 2);
    home.absent(VALUE);
}

#[test]
fn a_return_of_the_original_result_after_a_replacement_cleans_the_transcript() {
    for same_length in [false, true] {
        let home = Home::new();
        let names = home.result("pair", "names.txt", named());
        home.record().pass().unwrap();
        let away = home.0.join("away");
        fs::rename(&names, &away).unwrap();

        let replacement = if same_length {
            "x".repeat(named().len())
        } else {
            "other".into()
        };
        home.result("pair", "names.txt", &replacement);
        home.claude("pair", &line(VALUE));
        let mut record = home.record();
        assert_all_is_well(&mut record);
        assert!(!record.knows("claude-pair", VALUE));
        assert!(home.text("claude-pair").contains(VALUE));
        assert!(!home.text("claude-pair").contains(&replacement));
        drop(record);

        fs::rename(away, &names).unwrap();
        let mut record = home.record();
        assert_all_is_well(&mut record);
        assert!(
            record.knows("claude-pair", VALUE),
            "restoring the original must trigger a read"
        );
        assert!(!home.text("claude-pair").contains(VALUE));
        home.absent(VALUE);
    }
}

#[test]
fn a_move_without_a_name_or_new_lines_preserves_the_old_rules() {
    let home = Home::new();
    let first = home.codex("pair", "first", "one\n");
    let second = home.codex("pair", "second", "two\n");
    home.record().pass().unwrap();
    old(&home);
    fs::rename(&first, first.with_file_name("moved.jsonl")).unwrap();
    let mut record = home.record();
    assert_all_is_well(&mut record);
    assert_eq!(record.status().unwrap().older_rules, 1);
    append(&second, "next\n");
    assert_all_is_well(&mut record);
    assert_eq!(record.status().unwrap().older_rules, 0);
}

#[test]
fn a_new_name_in_either_budget_cleans_older_copies() {
    for (field, value) in [
        ("cache_key", "build-cache-item-0077"),
        ("password", "green-orchard-77"),
    ] {
        let home = Home::new();
        let path = home.codex("pair", "pair", &format!("{value}\n"));
        let mut record = home.record();
        assert_all_is_well(&mut record);
        assert!(home.text("codex-pair").contains(value));
        append(&path, format!("{}\n", json!({field: value})));
        assert_all_is_well(&mut record);
        assert!(record.knows("codex-pair", value));
        assert!(!home.text("codex-pair").contains(value), "{field}");
        home.absent(value);
    }
}

#[test]
fn names_that_come_back_with_their_file_clean_what_was_stored_meanwhile() {
    for restarts in [false, true] {
        let home = Home::new();
        let names = home.codex("pair", "names", &format!("{}\n", named()));
        let away = home.0.join("elsewhere.jsonl");
        home.record().pass().unwrap();
        fs::rename(&names, &away).unwrap();
        let repeats = home.codex("pair", "repeats", &format!("{VALUE}\n"));
        let mut record = home.record();
        record.pass().unwrap();
        // Nothing that is there could tell. The design admits that.
        assert!(home.text("codex-pair").contains(VALUE));

        fs::rename(&away, &names).unwrap();
        append(&repeats, "next\n");
        if restarts {
            drop(record);
            record = home.record();
        }
        record.pass().unwrap();
        assert!(home.text("codex-pair").ends_with("next\n"));
        assert!(!home.text("codex-pair").contains(VALUE), "{restarts}");
        home.absent(VALUE);
    }
}

#[test]
fn a_subagent_waits_as_long_as_nobody_knows_who_began_its_parent() {
    for harness in ["codex", "agy"] {
        let home = Home::new();
        let mut record = home.record();
        record.forget(&format!("{harness}-top")).unwrap();
        let message = |parent: &str| {
            let content = format!(
                "<SYSTEM_MESSAGE>\n[Message] sender={parent} content=go\n</SYSTEM_MESSAGE>"
            );
            format!("{}\n", json!({"type":"SYSTEM_MESSAGE","content":content}))
        };
        let middle = if harness == "codex" {
            let path = home.write(
                ".codex/sessions/rollout-middle.jsonl",
                format!("{}\n", meta("middle", Some("top"))),
            );
            home.write(
                ".codex/sessions/rollout-leaf.jsonl",
                format!("{}\n", meta("leaf", Some("middle"))),
            );
            half_compressed(&path)
        } else {
            home.agy("leaf", &message("middle"));
            home.agy(
                "middle",
                "{\"type\":\"SYSTEM_MESSAGE\",\"content\":\"hook\"}\n",
            )
        };
        for _ in 0..2 {
            record.pass().unwrap();
            let status = record.status().unwrap();
            assert_eq!(status.sessions, 0, "{harness}: a forgotten family is back");
            assert!(status.progress.waiting_for_parent > 0, "{harness}");
        }
        if harness == "codex" {
            finish(&middle, &format!("{}\n", meta("middle", Some("top"))));
        } else {
            append(&middle, message("top"));
        }
        assert_all_is_well(&mut record);
        assert_eq!(record.status().unwrap().sessions, 0, "{harness}");
        assert_eq!(
            home.scalar("SELECT count(*) FROM forgotten"),
            3,
            "{harness}"
        );
    }
}

#[test]
fn subagents_of_a_top_session_need_not_wait_for_its_file() {
    let home = Home::new();
    let mut record = home.record();
    let top = home.claude("top", &line("one"));
    home.write(
        ".claude/projects/-work/top/subagents/agent-one.jsonl",
        line("two"),
    );
    let mut is_listed = false;
    record
        .pass_with(&mut |_, _| {
            if !is_listed {
                is_listed = true;
                fs::remove_file(&top)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(is_recorded(&home, "claude-top.one"));
    record.forget("claude-top").unwrap();
    assert_eq!(record.status().unwrap().sessions, 0);
}

#[test]
fn a_long_result_that_changes_before_all_of_it_is_stored_keeps_what_was() {
    for same_length in [false, true] {
        let home = Home::new();
        let transcript = home.claude("main", "first\n");
        let data = format!("{}last\n", "entry\n".repeat(5_000));
        home.result("main", "out.txt", &data);
        let mut record = home.record();
        record
            .pass_with(&mut |_, at| match at {
                Point::Stored => Err("stop".into()),
                _ => Ok(()),
            })
            .unwrap_err();
        let begun = format!("SELECT count(*) FROM source WHERE mtime={}", i64::MIN);
        assert_eq!(home.scalar(&begun), 1, "only a part of it is stored");
        let before = home.text("claude-main");
        let other = if same_length {
            "x".repeat(data.len())
        } else {
            "other\n".into()
        };
        home.result("main", "out.txt", other);
        append(&transcript, "second\n");
        for _ in 0..2 {
            assert_all_is_well(&mut record);
        }
        let text = home.text("claude-main");
        assert_eq!(
            text.lines().count(),
            before.lines().count() + usize::from(!before.contains("first\n")) + 1
        );
        assert!(text.contains("second\n") && !text.contains("other") && !text.contains("xx"));
    }
}

#[test]
fn a_pass_that_is_broken_off_before_the_log_is_empty_leaves_it_to_the_next() {
    let home = Home::new();
    let path = home.claude("log", &format!("{VALUE}\n"));
    let mut record = home.record();
    record.pass().unwrap();
    append(&path, format!("{}\n", named()));
    record
        .pass_with(&mut |_, at| match at {
            Point::Rewritten => Err("stop".into()),
            _ => Ok(()),
        })
        .unwrap_err();
    assert!(!home.text("claude-log").contains(VALUE));
    assert!(home.contains_bytes(VALUE), "the log has the old text");
    record.pass().unwrap();
    home.absent(VALUE);
}
