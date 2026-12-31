mod support;
use recalld::{Point, Record};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
};
use support::*;

#[test]
fn a_new_record_is_private_versioned_and_exclusive() {
    let home = Home::new();
    let writer = home.record();
    assert!(Record::open(&home.0).is_err());
    assert_eq!(home.scalar("PRAGMA user_version"), 1);
    assert_eq!(
        home.dir().metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        home.dir()
            .join("record.db")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    drop(writer);
    let path = home.dir().join("record.db");
    fs::write(&path, b"broken").unwrap();
    assert!(Record::open(&home.0).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"broken");
    fs::remove_file(&path).unwrap();
    fs::write(home.dir().join("index.db"), b"").unwrap();
    assert!(Record::open(&home.0).is_err());
    assert!(!path.exists());
}

#[test]
fn unsafe_directories_do_not_get_even_a_lock() {
    let home = Home::new();
    let dir = home.dir();
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(Record::open(&home.0).is_err());
    assert!(!dir.join("lock").exists());
    let renamed = dir.with_file_name("private");
    fs::rename(&dir, &renamed).unwrap();
    fs::set_permissions(&renamed, fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&renamed, &dir).unwrap();
    assert!(Record::open(&home.0).is_err());
    assert!(!renamed.join("lock").exists());
}

#[test]
fn only_finished_lines_advance_the_raw_cursor_even_across_gaps() {
    let home = Home::new();
    let mut bytes = b"raw\n\xff\n".to_vec();
    bytes.extend(vec![b'a'; 16 * 1024 * 1024 + 1]);
    bytes.extend_from_slice(b"\nend");
    let path = home.write(".claude/projects/-work/raw.jsonl", &bytes);
    let mut record = home.record();
    record.pass().unwrap();
    let (n, read, hash): (usize, u64, Vec<u8>) = home
        .db()
        .query_row("SELECT lines,bytes,hash FROM source", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((n, read), (3, (bytes.len() - 3) as u64));
    assert_eq!(hash, Sha256::digest(&bytes[..bytes.len() - 3]).to_vec());
    append(&path, b"\n");
    record.pass().unwrap();
    assert_eq!(
        home.text("claude-raw"),
        "raw\n{\"recalld\":{\"gap\":\"not UTF-8\",\"bytes\":1}}\n{\"recalld\":{\"gap\":\"too long\",\"bytes\":16777217}}\nend\n"
    );
}

#[test]
fn only_safe_finished_results_below_a_resolved_root_are_read() {
    let home = Home::new();
    let other = home.0.join("external");
    fs::create_dir_all(&other).unwrap();
    symlink(&other, home.0.join(".claude")).unwrap();
    let source = json!({"toolUseResult":{"persistedOutputPath":"/etc/passwd"}});
    home.claude("safe", &format!("{source}\n"));
    let safe = home.result("safe", "regular-A_2.txt", "first\nlast");
    let dir = safe.parent().unwrap();
    symlink(&safe, dir.join("link.txt")).unwrap();
    let fifo = std::ffi::CString::new(dir.join("waiting.txt").as_os_str().as_bytes()).unwrap();
    // SAFETY: the terminated name is live during mkfifo.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    home.result("safe", "bad.name.txt", "skip");
    home.result("safe", "bad.txt", [0xff]);
    home.result("safe", "long.txt", vec![b'x'; 16 * 1024 * 1024 + 1]);
    home.result("orphan", "one.txt", "alone");
    home.write(
        ".claude/projects/-work/safe/tool-results/recent.txt",
        "recent",
    );
    home.record().pass().unwrap();
    let text = home.text("claude-safe");
    assert!(text.contains("first\nlast\n"));
    assert!(text.contains(r#""gap":"not UTF-8""#));
    assert!(text.contains(r#""gap":"too long""#));
    assert_eq!(text.lines().count(), 5);
    assert_eq!(home.text("claude-orphan"), "alone\n");
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 5);
}

fn compress(path: &Path) -> PathBuf {
    let zipped = path.with_extension("jsonl.zst");
    fs::write(
        &zipped,
        zstd::encode_all(&fs::read(path).unwrap()[..], 3).unwrap(),
    )
    .unwrap();
    fs::remove_file(path).unwrap();
    zipped
}

#[test]
fn moves_compression_and_second_copies_settle_after_one_pass() {
    let home = Home::new();
    let a = home.codex("many", "first", "one\n");
    let b = home.codex("many", "second", "two\n");
    let c = home.codex("many", "third", "three\n");
    age(&a);
    age(&b);
    let mut record = home.record();
    record.pass().unwrap();
    let compressed = compress(&c);
    let moved = home.0.join(".codex/archived_sessions/moved.jsonl.zst");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(compressed, &moved).unwrap();
    let duplicate = b.with_file_name("backup.jsonl");
    fs::copy(&b, &duplicate).unwrap();
    record.pass().unwrap();
    let db = home.db();
    for path in [&a, &b, &moved] {
        assert!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM source WHERE path=?)",
                [path.as_os_str().as_bytes()],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
    }
    record
        .pass_with(&mut |_, at| {
            assert_eq!(
                at,
                Point::Reading,
                "unchanged files should not even be gathered"
            );
            Ok(())
        })
        .unwrap();
    drop(record);
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 3);
    assert_eq!(home.scalar("SELECT sum(lines) FROM source"), 6);
    for word in ["one", "two", "three"] {
        assert_eq!(
            home.text("codex-many")
                .lines()
                .filter(|line| *line == word)
                .count(),
            1
        );
    }
    append(&b, b"next\n");
    append(&duplicate, b"diverging\n");
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 4);
    assert!(home.text("codex-many").contains("diverging\n"));
}

#[test]
fn replacing_a_file_in_place_with_a_longer_one_starts_a_source() {
    let home = Home::new();
    home.codex("rewind", "one", "first\n");
    let mut record = home.record();
    record.pass().unwrap();
    home.codex("rewind", "one", "other words here\n");
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 2);
    assert!(home.text("codex-rewind").contains("other words here\n"));
}

#[test]
fn a_snapshot_is_not_spliced_to_a_new_file() {
    for operation in ["compress", "rewrite", "delete", "append"] {
        let home = Home::new();
        let path = home.codex("running", "one", "before\n");
        let mut record = home.record();
        record
            .pass_with(&mut |_, at| {
                if at == Point::Gathered {
                    match operation {
                        "compress" => {
                            compress(&path);
                        }
                        "rewrite" => {
                            home.codex("running", "one", "replacement\n");
                        }
                        "delete" => fs::remove_file(&path)?,
                        _ => append(&path, b"later\n"),
                    }
                }
                Ok(())
            })
            .unwrap();
        let first = home.text("codex-running");
        assert!(first.ends_with("before\n"));
        record.pass().unwrap();
        let text = home.text("codex-running");
        assert_eq!(text.matches("before\n").count(), 1);
        if operation == "rewrite" {
            assert!(text.ends_with("replacement\n"));
        }
        if operation == "append" {
            assert!(text.ends_with("later\n"));
        }
    }
}

#[test]
fn the_first_complete_parent_and_late_metadata_come_from_real_readers() {
    let home = Home::new();
    let file = home.claude("local", "{\"type\":\"new-format\",\"text\":\"one\"}\n");
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().unknown, 1);
    let folder = home.0.join("work");
    fs::create_dir_all(folder.join(".git")).unwrap();
    let later = json!({"type":"user","cwd":folder.join("gone"),"gitBranch":"branch","message":{"content":"two"}});
    append(&file, format!("{later}\n"));
    record.pass().unwrap();
    let (repo, branch): (String, String) = home
        .db()
        .query_row("SELECT repository,branch FROM session", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(repo, folder.join(".git").to_string_lossy());
    assert_eq!(branch, "branch");
    home.write(
        ".pi/agent/sessions/a.jsonl",
        "{\"type\":\"session\",\"id\":\"pi-one\"}\n",
    );
    record.pass().unwrap();
    assert!(record.family("pi-pi-one").unwrap().recorded);
}

#[test]
fn worktrees_share_a_repository_also_behind_a_link() {
    let home = Home::new();
    let main = home.0.join("disk/main");
    let private = main.join(".git/worktrees/side");
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join("commondir"), "../..\n").unwrap();
    symlink(home.0.join("disk"), home.0.join("link")).unwrap();
    // Git writes the path by which the person went there.
    let side = home.0.join("side");
    fs::create_dir_all(&side).unwrap();
    let linked = home.0.join("link/main/.git/worktrees/side");
    fs::write(side.join(".git"), format!("gitdir: {}\n", linked.display())).unwrap();
    // The directory itself can be a link as well.
    let other = home.0.join("other");
    fs::create_dir_all(&other).unwrap();
    symlink(&private, other.join(".git")).unwrap();
    for (id, folder) in [("main", &main), ("side", &side), ("other", &other)] {
        let first = json!({"type":"user","cwd":folder,"message":{"content":"one"}});
        home.claude(id, &format!("{first}\n"));
    }
    home.record().pass().unwrap();
    let repositories: Vec<String> = home
        .db()
        .prepare("SELECT repository FROM session")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let shared = main.join(".git").to_string_lossy().into_owned();
    assert_eq!(repositories, vec![shared; 3]);
}

#[test]
fn once_copied_a_rewritten_long_result_cannot_hold_up_the_pass() {
    let home = Home::new();
    let transcript = home.claude("main", "first\n");
    home.result("main", "output.txt", "original");
    home.record().pass().unwrap();
    home.result("main", "output.txt", "rewritten result");
    append(&transcript, "second\n");
    let mut record = home.record();
    record.pass().unwrap();
    let text = home.text("claude-main");
    assert!(text.contains("original\n") && text.contains("second\n"));
    assert!(!text.contains("rewritten"));
    record
        .pass_with(&mut |_, at| {
            assert_eq!(at, Point::Reading, "an immutable result should be settled");
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_longer_duplicate_does_not_make_a_new_source_from_the_unchanged_file() {
    let home = Home::new();
    let original = home.codex("split", "first", "shared\n");
    let mut record = home.record();
    record.pass().unwrap();
    let second = home.codex("split", "second", "shared\nextended\n");
    record.pass().unwrap();
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 1);
    assert_eq!(home.text("codex-split").matches("shared\n").count(), 1);
    drop(record);
    home.record().pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 1);
    append(&original, "other\n");
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 2);
    assert!(home.text("codex-split").contains("other\n"));
    append(&second, "after\n");
    record.pass().unwrap();
    assert_eq!(home.text("codex-split").matches("after\n").count(), 1);
}

#[test]
fn a_pass_never_records_a_partial_prefix_while_an_input_is_rewritten() {
    for replacement in ["rewrite", "compress", "delete"] {
        let home = Home::new();
        let path = home.codex(
            "active",
            "in-progress",
            &format!("{}\nbefore\n", "x".repeat(4 * 1024 * 1024)),
        );
        let mut record = home.record();
        let mut reads = 0;
        let pass = record.pass_with(&mut |_, at| {
            if at == Point::Reading {
                reads += 1;
                // The first callback is discovery. The next is the 4 MiB read boundary.
                if reads == 2 {
                    match replacement {
                        "rewrite" => {
                            home.codex("active", "in-progress", "new version\n");
                        }
                        "compress" => {
                            compress(&path);
                        }
                        _ => fs::remove_file(&path)?,
                    }
                }
            }
            Ok(())
        });
        assert!(reads >= 2);
        if replacement == "rewrite" {
            pass.unwrap();
            assert!(record.status().unwrap().progress.last_error.is_some());
            assert_eq!(home.scalar("SELECT count(*) FROM source"), 0);
            record.pass().unwrap();
            assert_eq!(
                home.text("codex-active"),
                format!("{}\nnew version\n", meta("active", None))
            );
        } else {
            pass.unwrap();
            record.pass().unwrap();
            assert_eq!(home.scalar("SELECT count(*) FROM source"), 1);
            assert_eq!(home.scalar("SELECT lines FROM source"), 3);
        }
    }
}

#[test]
fn moving_an_older_source_keeps_the_original_unknown_count() {
    let home = Home::new();
    let input = home.codex("archived", "file", "raw\n");
    home.record().pass().unwrap();
    // A previous reader did not recognize the metadata line. The count
    // describes the reader at the time each line was copied.
    home.db()
        .execute("UPDATE source SET unknown=1", [])
        .unwrap();
    let moved = input.with_file_name("elsewhere.jsonl");
    fs::rename(&input, &moved).unwrap();
    let mut record = home.record();
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().unknown, 1);
    append(&moved, "{\"type\":\"unrecognized\"}\n");
    record.pass().unwrap();
    assert_eq!(record.status().unwrap().unknown, 2);
    assert_eq!(home.scalar("SELECT sum(lines) FROM source"), 3);
}

#[test]
fn an_earlier_copy_that_appears_after_the_longer_file_is_still_a_duplicate() {
    let home = Home::new();
    home.codex("shared", "complete", "one\ntwo\n");
    let mut record = home.record();
    record.pass().unwrap();
    home.codex("shared", "early", "one\n");
    record.pass().unwrap();
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 1);
    assert_eq!(home.text("codex-shared").matches("one\n").count(), 1);
}

#[test]
fn a_long_result_that_grows_during_the_read_must_wait_until_it_is_finished() {
    let home = Home::new();
    let path = home.result("growing", "unfinished.txt", "before\n");
    let mut record = home.record();
    let mut reads = 0;
    record
        .pass_with(&mut |_, at| {
            if at == Point::Reading {
                reads += 1;
                if reads == 2 {
                    append(&path, "after");
                }
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(reads, 2);
    assert!(record.status().unwrap().progress.last_error.is_some());
    assert_eq!(home.scalar("SELECT count(*) FROM source"), 0);
    age(&path);
    record.pass().unwrap();
    assert_eq!(home.text("claude-growing"), "before\nafter\n");
}

#[test]
fn an_interrupted_long_result_resumes_where_the_last_part_ended() {
    let home = Home::new();
    let data = format!("{}last\n", "entry\n".repeat(5_000));
    home.result("partial", "output.txt", &data);
    let mut record = home.record();
    let result = record.pass_with(&mut |_, at| {
        if at == Point::Stored {
            return Err("stop after one part".into());
        }
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(home.scalar("SELECT lines FROM source"), 5000);
    drop(record);
    home.record().pass().unwrap();
    assert_eq!(home.text("claude-partial"), data);
}
