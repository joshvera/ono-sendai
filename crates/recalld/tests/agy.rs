mod support;
use rusqlite::Connection;
use serde_json::json;
use std::{fs, os::unix::fs::symlink};
use support::*;

fn message(parent: &str) -> String {
    let content =
        format!("<SYSTEM_MESSAGE>\n[Message] sender={parent} content=start\n</SYSTEM_MESSAGE>");
    format!("{}\n", json!({"type":"SYSTEM_MESSAGE","content":content}))
}
const FIRST: &str = "{\"type\":\"USER_INPUT\",\"content\":\"start\"}\n";
const DATABASE: &str = ".gemini/antigravity-cli/conversation_summaries.db";

#[test]
fn a_start_hook_waits_for_the_parent_even_after_forget() {
    let home = Home::new();
    let path = home.agy(
        "later",
        "{\"type\":\"SYSTEM_MESSAGE\",\"content\":\"hook\"}\n",
    );
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().progress.waiting_for_parent, 1);
    assert_eq!(record.status().unwrap().sessions, 0);
    record.forget("agy-top").unwrap();
    append(&path, message("top"));
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 2);
    assert_eq!(record.status().unwrap().sessions, 0);
}

#[test]
fn the_database_parent_is_resolved_separately_and_late_folders_reach_descendants() {
    for live in [false, true] {
        let home = Home::new();
        fs::create_dir_all(home.0.join("data/antigravity-cli")).unwrap();
        fs::create_dir_all(home.0.join("separate")).unwrap();
        symlink(home.0.join("data"), home.0.join(".gemini")).unwrap();
        symlink(
            home.0.join("separate"),
            home.0.join(".gemini/antigravity-cli/brain"),
        )
        .unwrap();
        let path = home.agy("parent", FIRST);
        home.agy("child", &message("parent"));
        home.agy("grandchild", &message("child"));
        let mut record = home.record();
        record.pass().unwrap();
        assert_eq!(record.status().unwrap().missing_folder, 3);
        // In the first turn there is no database yet.
        assert_eq!(record.status().unwrap().progress.folder_lookup_errors, 0);
        let db = Connection::open(home.0.join(DATABASE)).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE conversation_summaries(conversation_id,workspace_uris); PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        db.execute(
            "INSERT INTO conversation_summaries VALUES('parent',?)",
            [json!(["file:///test/folder%20one", "file:///other"]).to_string()],
        )
        .unwrap();
        let _writer = if live {
            Some(db)
        } else {
            drop(db);
            None
        };
        append(&path, FIRST);
        record.pass().unwrap();
        assert_eq!(
            home.scalar("SELECT count(*) FROM session WHERE folder='/test/folder one'"),
            3
        );
        assert_eq!(record.status().unwrap().progress.folder_lookup_errors, 0);
        assert_eq!(home.0.join(format!("{DATABASE}-wal")).exists(), live);
    }
}

#[test]
fn a_folder_that_agy_has_not_written_is_no_failed_lookup() {
    for row in [
        "",
        "INSERT INTO conversation_summaries VALUES('top',NULL)",
        "INSERT INTO conversation_summaries VALUES('top','[]')",
    ] {
        let home = Home::new();
        home.agy("top", FIRST);
        Connection::open(home.0.join(DATABASE))
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE conversation_summaries(conversation_id,workspace_uris);
                 INSERT INTO conversation_summaries VALUES('other','[\"file:///other\"]');{row}"
            ))
            .unwrap();
        let mut record = home.record();
        record.pass().unwrap();
        let status = record.status().unwrap();
        assert_eq!((status.sessions, status.missing_folder), (1, 1), "{row}");
        assert_eq!(status.progress.folder_lookup_errors, 0, "{row}");
    }
}

#[test]
fn a_failed_or_unsafe_folder_lookup_cannot_lose_the_session() {
    for case in ["bad", "different", "link", "wal-link", "locked"] {
        let home = Home::new();
        home.agy("top", FIRST);
        let path = home.0.join(DATABASE);
        let mut writer = None;
        if case == "bad" {
            fs::write(path, b"broken").unwrap();
        } else {
            let db = Connection::open(&path).unwrap();
            if case == "different" {
                db.execute_batch("CREATE TABLE other(id)").unwrap();
            } else {
                db.execute_batch(
                    "CREATE TABLE conversation_summaries(conversation_id,workspace_uris);
                    INSERT INTO conversation_summaries VALUES('top','[\"file:///ignored\"]');",
                )
                .unwrap();
                match case {
                    "locked" => {
                        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; UPDATE conversation_summaries SET workspace_uris='[]'").unwrap();
                        writer = Some(db);
                    }
                    "link" => {
                        drop(db);
                        let other = path.with_extension("actual");
                        fs::rename(&path, &other).unwrap();
                        symlink(other, path).unwrap();
                    }
                    "wal-link" => {
                        drop(db);
                        symlink(&path, home.0.join(format!("{DATABASE}-wal"))).unwrap();
                    }
                    _ => unreachable!(),
                }
            }
        }
        let mut record = home.record();
        record.pass().unwrap();
        let status = record.status().unwrap();
        assert_eq!(status.sessions, 1, "{case}");
        assert_eq!(status.missing_folder, 1, "{case}");
        assert_eq!(status.progress.folder_lookup_errors, 1, "{case}");
        drop(writer);
    }
}
