mod support;
use std::fs;
use support::*;

#[test]
fn forgetting_a_family_reaches_grandchildren_and_future_files() {
    let home = Home::new();
    let parent = home.codex("root", "top", "one\n");
    home.write(
        ".codex/sessions/sub.jsonl",
        format!("{}\n", meta("child", Some("root"))),
    );
    home.write(
        ".codex/sessions/nested.jsonl",
        format!("{}\n", meta("leaf", Some("child"))),
    );
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().sessions, 3);
    assert!(
        record
            .forget("codex-leaf")
            .unwrap_err()
            .to_string()
            .contains("recalld forget codex-root")
    );
    let family = record.family("codex-root").unwrap();
    assert!(family.recorded);
    assert_eq!(family.paths.len(), 3);
    assert_eq!(family.names.len(), 3);
    record.forget("codex-root").unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 3);
    assert_eq!(record.status().unwrap().sessions, 0);
    append(&parent, "two\n");
    home.codex("root", "rewound", "new\n");
    home.write(
        ".codex/sessions/new.jsonl",
        format!("{}\n", meta("later", Some("leaf"))),
    );
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().sessions, 0);
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 4);
    assert!(parent.exists());
}

#[test]
fn orphans_can_be_forgotten_by_the_missing_parents_name() {
    let home = Home::new();
    home.write(
        ".codex/sessions/only.jsonl",
        format!("{}\n", meta("child", Some("missing"))),
    );
    let mut record = home.record();
    record.pass().unwrap();
    assert!(record.forget("codex-child").is_err());
    let family = record.family("codex-missing").unwrap();
    assert!(!family.recorded);
    assert_eq!(family.names.len(), 2);
    record.forget("codex-missing").unwrap();
    record.forget("claude-absent").unwrap();
    home.claude("absent", "one\n");
    home.result("absent", "result.txt", "two");
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().sessions, 0);
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 3);
    for name in [
        "unknown-id",
        "claude-",
        "codex-/path",
        "pi-..",
        "agy-a b",
        "short",
    ] {
        assert!(record.forget(name).is_err());
    }
}

#[test]
fn errors_during_cleaning_never_promote_staged_secrets() {
    let home = Home::new();
    let path = home.claude("retry", &line(VALUE));
    let mut record = home.record();
    record.pass().unwrap();
    append(&path, line(&named()));
    home.db()
        .execute_batch(
            "CREATE TRIGGER fail BEFORE DELETE ON part BEGIN SELECT raise(ABORT,'injected'); END;",
        )
        .unwrap();
    record.pass().unwrap();
    let error = record.status().unwrap().progress.last_error.unwrap();
    assert!(error.contains("injected"), "{error}");
    assert!(home.text("claude-retry").contains(VALUE));
    home.db().execute_batch("DROP TRIGGER fail").unwrap();
    record.pass().unwrap();
    assert!(!home.text("claude-retry").contains(VALUE));
    assert_eq!(home.text("claude-retry").lines().count(), 2);
}

#[test]
fn a_forgotten_parent_is_seen_before_its_new_descendants() {
    let home = Home::new();
    let mut record = home.record();
    record.forget("codex-a").unwrap();
    let path = home.write(
        ".codex/sessions/a.jsonl",
        format!("{}\n", meta("b", Some("a"))),
    );
    age(&path);
    home.write(
        ".codex/sessions/z.jsonl",
        format!("{}\n", meta("c", Some("b"))),
    );
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().sessions, 0);
    assert_eq!(home.scalar("SELECT count(*) FROM forgotten"), 3);
    fs::remove_file(path).unwrap();
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().sessions, 0);
}
