//! The store on real repositories: who gets a receipt, what holds a task, and what never comes back as an older revision.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::thread;

use ono_handoff::git::{GitStore, NAMESPACE, Published, ref_of};
use ono_handoff::names::{Digest, Revision, Timestamp};
use ono_handoff::record::{Contents, Invalid, Record, Task};
use ono_handoff::store::{
    Damage, Latest, Listed, PublishError, Receipt, Request, Store, Tip, Trouble, Wake,
};

mod common;
use common::{Repository, contents, digest, fixture, path, request, revision, start, stored, task};

const NOW: Timestamp = Timestamp(1_000);

fn open(repository: &Repository) -> GitStore {
    GitStore::open(&repository.0).unwrap()
}

fn one() -> Task {
    task("project-example", "one")
}

fn two() -> Task {
    task("project-example", "two")
}

/// That many revisions of a task, without starts.
fn publish(store: &GitStore, task: &Task, revisions: u32) -> Vec<Receipt> {
    let mut receipts: Vec<Receipt> = Vec::new();
    for n in 1..=revisions {
        let expected = receipts.last().map(|receipt| &receipt.tip);
        let next = request(
            task,
            &n.to_string(),
            expected,
            contents(&n.to_string(), vec![]),
        );
        receipts.push(store.publish(&next).unwrap());
    }
    receipts
}

fn tip(store: &GitStore, task: &Task, wakes: &[Wake]) -> Result<Tip, Trouble> {
    store.read(task, wakes, NOW).map(|latest| latest.tip)
}

fn corrupt_at(trouble: Trouble) -> Option<Revision> {
    match trouble {
        Trouble::Broken {
            at,
            why: Damage::Corrupt(_),
        } => at,
        other => panic!("{other:?}"),
    }
}

// ─── Publishing ──────────────────────────────────────────────────────────────

/// To the last byte, and so to the name of each commit.
#[test]
fn the_requests_of_the_falsifier_give_its_store_and_its_receipt() {
    let (made, imported) = (Repository::new(), Repository::new());
    let stream = fs::read(path("falsifier/store.fast-import")).unwrap();
    imported.git(&["fast-import", "--quiet"], &stream);
    let requests: [Request; 2] = [
        fixture("falsifier/requests/1.json"),
        fixture("falsifier/requests/2.json"),
    ];
    let store = open(&made);
    let receipts = requests.each_ref().map(|next| store.publish(next).unwrap());
    assert_eq!(receipts[1], fixture("falsifier/receipt.json"));
    let name = ref_of(&requests[0].task);
    assert_eq!(
        made.line(&["rev-parse", &name]),
        imported.line(&["rev-parse", &name])
    );

    let wake: Wake = fixture("falsifier/wake.json");
    for repository in [&made, &imported] {
        let latest = open(repository)
            .read(&requests[0].task, std::slice::from_ref(&wake), NOW)
            .unwrap();
        let record: Record = fixture("falsifier/records/2.json");
        let expected = Latest {
            record,
            tip: receipts[1].tip.clone(),
            read_at: NOW,
        };
        assert_eq!(latest, expected, "the late wake names revision 1");
    }
}

#[test]
fn a_request_gets_its_first_receipt_again_after_any_later_revision() {
    let repository = Repository::new();
    let store = open(&repository);
    let next = request(&one(), "1", None, contents("1", vec![]));
    let first = store.publish(&next).unwrap();
    assert_eq!(store.publish(&next), Ok(first.clone()));
    let later = request(&one(), "2", Some(&first.tip), contents("2", vec![]));
    let second = store.publish(&later).unwrap();
    assert_eq!(second.tip.revision, revision(2));
    assert_eq!(store.publish(&next), Ok(first));
    assert_eq!(tip(&store, &one(), &[]), Ok(second.tip));
}

#[test]
fn a_stale_writer_is_told_the_tip_and_changes_nothing() {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 2);
    let last = receipts[1].tip.clone();
    for expected in [None, Some(&receipts[0].tip)] {
        let late = request(&one(), "late", expected, contents("late", vec![]));
        assert_eq!(store.publish(&late), Err(PublishError::Stale(last.clone())));
    }
    assert_eq!(tip(&store, &one(), &[]), Ok(last));
}

#[test]
fn an_operation_is_not_used_for_anything_else() {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 2);
    let first = receipts[0].tip.clone();
    let again =
        |expected, text| store.publish(&request(&one(), "1", expected, contents(text, vec![])));
    let reused = Err(PublishError::OperationReused(first.clone()));
    assert_eq!(again(None, "other"), reused, "with other contents");
    assert_eq!(again(Some(&first), "1"), reused, "after another tip");
    // Another task has operations of its own.
    assert_eq!(publish(&store, &two(), 1)[0].tip.revision, revision(1));
}

#[test]
fn the_starts_of_before_come_first_and_each_new_one_is_of_this_revision() {
    let repository = Repository::new();
    let store = open(&repository);
    let next = |n: &str, expected: Option<&Tip>, starts: &[_]| {
        store.publish(&request(&one(), n, expected, contents(n, starts.to_vec())))
    };
    let id = |id: &str| id.try_into().unwrap();
    let (s, t, u) = (start("s", 1), start("t", 1), start("u", 2));
    let first = next("1", None, &[s.clone(), t.clone()]).unwrap().tip;
    let refused = |starts: &[_]| next("2", Some(&first), starts).unwrap_err();

    assert_eq!(
        refused(std::slice::from_ref(&t)),
        PublishError::LostStart(id("s"))
    );
    let mut changed = s.clone();
    changed.how = start("other", 1).how;
    assert_eq!(
        refused(&[changed, t.clone()]),
        PublishError::ChangedStart(id("s"))
    );
    assert_eq!(
        refused(&[t.clone(), s.clone()]),
        PublishError::MovedStart(id("s"))
    );
    assert_eq!(
        refused(&[u.clone(), s.clone(), t.clone()]),
        PublishError::MovedStart(id("s"))
    );
    for against in [1, 3] {
        let late = start("u", against);
        assert_eq!(
            refused(&[s.clone(), t.clone(), late]),
            PublishError::LateStart(id("u"))
        );
    }
    let twice = Invalid::StartTwice(id("s"));
    assert_eq!(
        refused(&[s.clone(), t.clone(), s.clone()]),
        PublishError::Invalid(twice)
    );
    let second = next("2", Some(&first), &[s, t, u]).unwrap();
    assert_eq!(second.tip.revision, revision(2));
}

#[test]
fn of_many_writers_after_one_tip_one_wins() {
    let repository = Repository::new();
    let store = open(&repository);
    let first = publish(&store, &one(), 1).remove(0).tip;
    let answers: Vec<_> = thread::scope(|scope| {
        let writers: Vec<_> = (0..8)
            .map(|n| {
                let name = format!("writer-{n}");
                let next = request(&one(), &name, Some(&first), contents(&name, vec![]));
                let store = &store;
                scope.spawn(move || store.publish(&next))
            })
            .collect();
        writers.into_iter().map(|one| one.join().unwrap()).collect()
    });
    let (won, lost): (Vec<_>, Vec<_>) = answers.into_iter().partition(Result::is_ok);
    let [Ok(winner)] = won.as_slice() else {
        panic!("{won:?}")
    };
    assert_eq!(tip(&store, &one(), &[]), Ok(winner.tip.clone()));
    for answer in lost {
        assert_eq!(answer, Err(PublishError::Stale(winner.tip.clone())));
    }
}

#[test]
fn one_request_that_is_tried_by_many_is_published_once() {
    let repository = Repository::new();
    let store = open(&repository);
    let next = request(&one(), "1", None, contents("1", vec![]));
    let answers: BTreeSet<String> = thread::scope(|scope| {
        let tries: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| store.publish(&next).unwrap()))
            .collect();
        tries
            .into_iter()
            .map(|one| one.join().unwrap().tip.position.to_string())
            .collect()
    });
    assert_eq!(answers.len(), 1);
    assert_eq!(repository.line(&["rev-list", "--all", "--count"]), "1");
}

#[test]
fn a_lock_stays_and_holds_only_the_writers_of_its_task() {
    let repository = Repository::new();
    let store = open(&repository);
    let first = publish(&store, &one(), 1).remove(0).tip;
    let lock = repository.0.join(format!("{}.lock", ref_of(&one())));
    fs::write(&lock, "").unwrap();
    let next = request(&one(), "2", Some(&first), contents("2", vec![]));
    let Err(PublishError::NotPublished(reason)) = store.publish(&next) else {
        panic!("it was locked")
    };
    assert!(reason.contains(".lock"), "{reason}");
    assert!(lock.exists());
    assert_eq!(tip(&store, &one(), &[]), Ok(first), "it can be read");
    publish(&store, &two(), 2);
    assert_eq!(
        store.tasks().unwrap(),
        [Listed::Task(one()), Listed::Task(two())],
        "a lock is no task"
    );
    // A person has made sure that nobody is at work.
    fs::remove_file(&lock).unwrap();
    assert_eq!(store.publish(&next).unwrap().tip.revision, revision(2));
}

/// Both tasks have the same commits, except for the task itself.
#[test]
fn a_commit_that_no_ref_leads_to_is_not_published() {
    let repository = Repository::new();
    let store = open(&repository);
    publish(&store, &one(), 2);
    let name = ref_of(&one());
    repository.git(&["update-ref", "-d", &name], b"");
    assert_eq!(tip(&store, &one(), &[]), Err(Trouble::Nothing));
    assert_eq!(store.tasks().unwrap(), []);
}

// ─── Loss ────────────────────────────────────────────────────────────────────

#[test]
fn every_wake_counts_and_a_loss_shows_by_any_of_them() {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 3);
    let wakes: Vec<Wake> = receipts.iter().map(Receipt::wake).collect();
    let last = receipts[2].tip.clone();
    assert_eq!(tip(&store, &one(), &wakes), Ok(last.clone()));
    assert_eq!(tip(&store, &one(), &wakes[..1]), Ok(last));

    let first = receipts[0].tip.clone();
    let back = first.position.as_str();
    repository.git(&["update-ref", &ref_of(&one()), back], b"");
    let lost = Trouble::Lost {
        known: revision(3),
        readable: Some(revision(1)),
    };
    assert_eq!(tip(&store, &one(), &wakes), Err(lost));
    assert_eq!(
        tip(&store, &one(), &wakes[..1]),
        Ok(first.clone()),
        "a limit: nobody speaks of it"
    );
    let expected = Some(&receipts[1].tip);
    let next = request(&one(), "next", expected, contents("next", vec![]));
    let lost = Trouble::Lost {
        known: revision(2),
        readable: Some(revision(1)),
    };
    assert_eq!(store.publish(&next), Err(PublishError::Trouble(lost)));

    // Then somebody goes on from what is left. The wake of revision 2 shows it, and that of revision 1 does not.
    let other = request(&one(), "other", Some(&first), contents("other", vec![]));
    let other = store.publish(&other).unwrap();
    let diverged = Trouble::Diverged(revision(2));
    let both = [other.wake(), wakes[1].clone()];
    assert_eq!(tip(&store, &one(), &both), Err(diverged.clone()));
    assert_eq!(tip(&store, &one(), &both[..1]), Ok(other.tip));
    assert_eq!(store.publish(&next), Err(PublishError::Trouble(diverged)));

    // All of it is gone.
    repository.git(&["update-ref", "-d", &ref_of(&one())], b"");
    let lost = Trouble::Lost {
        known: revision(1),
        readable: None,
    };
    assert_eq!(tip(&store, &one(), &wakes[..1]), Err(lost));
    assert_eq!(
        tip(&store, &two(), &wakes),
        Err(Trouble::Nothing),
        "wakes of another task do not count"
    );
}

// ─── Damage ──────────────────────────────────────────────────────────────────

/// Of each of the four objects behind that revision, for each thing that can happen to it.
fn whatever_is_wrong_holds_its_task_and_no_other(damaged: usize) {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 3);
    let beside = publish(&store, &two(), 1).remove(0).tip;
    let ids = |tip: &Tip| {
        let commit = &tip.position;
        let part = |name: &str| repository.line(&["rev-parse", &format!("{commit}{name}")]);
        ["", "^{tree}", ":operation.json", ":record.json"].map(part)
    };
    let last = &receipts[2].tip;
    let next = request(&one(), "4", Some(last), contents("4", vec![]));
    // If it is the last one, nothing says which revision it is.
    let at = (damaged < 3).then(|| receipts[damaged - 1].tip.revision);
    let held = |what: &str| {
        let trouble = tip(&store, &one(), &[]).unwrap_err();
        assert_eq!(corrupt_at(trouble), at, "{what}");
    };
    // Whole objects of the same kinds. Nothing is wrong with them but their place.
    let mine = ids(&receipts[damaged - 1].tip);
    for (id, other) in mine.iter().zip(ids(&beside)) {
        let file = repository.object(id);
        let whole = fs::read(&file).unwrap();
        fs::write(&file, fs::read(repository.object(&other)).unwrap()).unwrap();
        held(&format!("another one instead of {id}"));
        assert!(matches!(
            store.publish(&next),
            Err(PublishError::Trouble(Trouble::Broken { .. }))
        ));
        assert_eq!(tip(&store, &two(), &[]), Ok(beside.clone()));
        fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        held(&format!("a half of {id}"));
        fs::write(&file, "").unwrap();
        held(&format!("nothing in {id}"));
        fs::remove_file(&file).unwrap();
        held(&format!("no {id}"));
        fs::write(&file, &whole).unwrap();
    }
    let sound = tip(&store, &one(), &[]);
    assert_eq!(sound.as_ref(), Ok(last), "all is whole again");
}

#[test]
fn whatever_is_wrong_with_the_first_revision_holds_the_task() {
    whatever_is_wrong_holds_its_task_and_no_other(1);
}

#[test]
fn whatever_is_wrong_with_one_in_the_middle_holds_the_task() {
    whatever_is_wrong_holds_its_task_and_no_other(2);
}

#[test]
fn whatever_is_wrong_with_the_last_revision_holds_the_task() {
    whatever_is_wrong_holds_its_task_and_no_other(3);
}

/// The same record by another operation, or another record by the same one. Each reads as a sound history, and only the names of the
/// objects say that it is not the one that was published.
#[test]
fn an_object_that_is_sound_elsewhere_holds_the_task_as_well() {
    for (operation, text) in [("other", "1"), ("1", "other")] {
        for revisions in [1, 2] {
            for (name, kind) in ["", "^{tree}"].into_iter().zip(["commit", "tree"]) {
                let (repository, elsewhere) = (Repository::new(), Repository::new());
                let store = open(&repository);
                let receipts = publish(&store, &one(), revisions);
                let next = request(&one(), operation, None, contents(text, vec![]));
                let other = open(&elsewhere).publish(&next).unwrap().tip.position;
                let first = &receipts[0].tip.position;
                let mine = repository.line(&["rev-parse", &format!("{first}{name}")]);
                let other = elsewhere.line(&["rev-parse", &format!("{other}{name}")]);
                // What it leads to is there as well.
                for id in elsewhere
                    .line(&[
                        "cat-file",
                        "--batch-all-objects",
                        "--batch-check=%(objectname)",
                    ])
                    .lines()
                {
                    let kind = elsewhere.line(&["cat-file", "-t", id]);
                    let bytes = elsewhere.git(&["cat-file", &kind, id], b"");
                    assert_eq!(repository.write(&kind, &bytes), id);
                }
                let file = repository.object(&mine);
                fs::write(&file, fs::read(elsewhere.object(&other)).unwrap()).unwrap();
                let trouble = tip(&store, &one(), &[]).unwrap_err();
                let at = (revisions == 2).then_some(revision(1));
                assert_eq!(corrupt_at(trouble), at, "{kind}, {operation}, {text}");
            }
        }
    }
}

/// Git leaves such a ref out, with a warning or without one.
#[test]
fn a_ref_that_cannot_be_followed_holds_its_task_and_is_listed() {
    let repository = Repository::new();
    let store = open(&repository);
    let first = publish(&store, &one(), 1).remove(0).tip;
    let beside = publish(&store, &two(), 1).remove(0).tip;
    let name = ref_of(&one());
    let file = repository.0.join(&name);
    let whole = fs::read(&file).unwrap();
    let blob = repository.write("blob", b"no commit");
    let held = |what: &str| {
        let trouble = tip(&store, &one(), &[]).unwrap_err();
        assert_eq!(corrupt_at(trouble), None, "{what}");
        let next = request(&one(), "1", None, contents("1", vec![]));
        assert!(
            matches!(
                store.publish(&next),
                Err(PublishError::Trouble(Trouble::Broken { .. }))
            ),
            "{what}"
        );
        assert_eq!(tip(&store, &two(), &[]), Ok(beside.clone()), "{what}");
        assert_eq!(
            store.tasks().unwrap(),
            [Listed::Task(one()), Listed::Task(two())],
            "{what}"
        );
    };
    let ids = [
        ("garbage", "garbage\n".to_owned()),
        ("nothing", String::new()),
        ("zeros", "\0\0\0\0".to_owned()),
        ("no object", format!("{}\n", "12".repeat(20))),
        ("a blob", format!("{blob}\n")),
        ("another ref", format!("ref: {}\n", ref_of(&two()))),
        ("no ref", format!("ref: {NAMESPACE}p/none\n")),
    ];
    for (what, text) in ids {
        fs::write(&file, text).unwrap();
        held(what);
    }
    fs::write(&file, &whole).unwrap();
    common::writable(&file, 0o000);
    held("a file that cannot be read");
    fs::remove_file(&file).unwrap();
    symlink("nowhere", &file).unwrap();
    held("a link to nowhere");
    fs::remove_file(&file).unwrap();
    fs::write(&file, &whole).unwrap();
    assert_eq!(tip(&store, &one(), &[]), Ok(first));
}

/// Git takes the older one out of the list of packed refs then, and says nothing.
#[test]
fn a_packed_revision_does_not_stand_in_for_a_later_one_that_cannot_be_reached() {
    let repository = Repository::new();
    let store = open(&repository);
    let other = task("project-other", "one");
    let beside = publish(&store, &other, 1).remove(0).tip;
    let first = publish(&store, &one(), 1).remove(0).tip;
    repository.git(&["pack-refs", "--all"], b"");
    let next = request(&one(), "2", Some(&first), contents("2", vec![]));
    let second = store.publish(&next).unwrap().tip;

    let file = repository.0.join(ref_of(&one()));
    let dir = file.parent().unwrap();
    let kept = repository.0.join("kept");
    let link = |to: &Path, at: &Path| symlink(to, at).unwrap();
    // Git would wait for somebody to write to it.
    let pipe = |at: &Path| assert!(Command::new("mkfifo").arg(at).status().unwrap().success());
    type Make<'a> = &'a dyn Fn(&Path);
    let instead: [(&str, &Path, Make); 6] = [
        ("a link to nowhere", &file, &|at| link(Path::new("x"), at)),
        ("a link to the file", &file, &|at| link(&kept, at)),
        ("a pipe", &file, &pipe),
        ("a directory that is a link to nowhere", dir, &|at| {
            link(Path::new("x"), at);
        }),
        ("a directory that is a link to it", dir, &|at| {
            link(&kept, at);
        }),
        ("a directory that is a file", dir, &|at| {
            fs::write(at, "").unwrap();
        }),
    ];
    let mut trusted = Vec::new();
    let mut look = |what: &'static str| {
        match tip(&store, &one(), &[]) {
            Ok(tip) => trusted.push((what, tip.revision)),
            Err(trouble) => {
                assert_eq!(corrupt_at(trouble), None, "{what}");
                let published = store.publish(&next);
                let is_held = matches!(
                    published,
                    Err(PublishError::Trouble(Trouble::Broken { .. }))
                );
                assert!(is_held, "{what}: {published:?}");
            }
        }
        assert_eq!(tip(&store, &other, &[]), Ok(beside.clone()), "{what}");
        store.tasks()
    };
    for (what, at, make) in instead {
        fs::rename(at, &kept).unwrap();
        make(at);
        let tasks = look(what).unwrap();
        assert!(tasks.contains(&Listed::Task(one())), "{what}: {tasks:?}");
        fs::remove_file(at).unwrap();
        fs::rename(&kept, at).unwrap();
    }
    let modes = [
        ("a directory that cannot be read", 0o000),
        ("a directory that cannot be listed", 0o300),
    ];
    for (what, mode) in modes {
        common::writable(dir, mode);
        let tasks = look(what);
        common::writable(dir, 0o755);
        assert!(matches!(tasks, Err(Trouble::Unavailable(_))), "{what}");
    }
    assert_eq!(trusted, [], "each of these holds the task");
    assert_eq!(tip(&store, &one(), &[]), Ok(second));
}

/// Git follows it as well, and what is behind it can be anything, or the store itself once more.
#[test]
fn a_link_is_listed_once_and_nothing_behind_it() {
    let (repository, elsewhere) = (Repository::new(), Repository::directory());
    let store = open(&repository);
    publish(&store, &one(), 1);
    fs::write(elsewhere.0.join("no ref"), "").unwrap();
    fs::write(elsewhere.0.join("file"), "").unwrap();
    let project = format!("{NAMESPACE}project-example");
    let links = [
        ("away", elsewhere.0.as_path()),
        ("loop", Path::new("..")),
        ("nowhere", Path::new("nothing")),
    ];
    for (name, to) in links {
        symlink(to, repository.0.join(&project).join(name)).unwrap();
    }
    // Such a name could be that of a task, and the link is no ref. So each is held, and none is left out.
    let named = links.map(|(name, _)| Listed::Task(task("project-example", name)));
    let expected = [&named[..], &[Listed::Task(one())]].concat();
    assert_eq!(store.tasks().unwrap(), expected);
    for (name, _) in links {
        let trouble = tip(&store, &task("project-example", name), &[]).unwrap_err();
        assert_eq!(corrupt_at(trouble), None, "{name}");
    }
}

/// Git says nothing at all of that.
#[test]
fn a_list_that_may_lack_a_task_is_an_error() {
    let repository = Repository::new();
    let store = open(&repository);
    let hidden = task("project-hidden", "one");
    publish(&store, &hidden, 1);
    publish(&store, &two(), 1);
    let name = ref_of(&hidden);
    let dir = repository.0.join(&name).parent().unwrap().to_owned();
    common::writable(&dir, 0o000);
    let tasks = store.tasks();
    common::writable(&dir, 0o755);
    assert!(matches!(tasks, Err(Trouble::Unavailable(_))), "{tasks:?}");
    assert_eq!(store.tasks().unwrap().len(), 2);

    let all = repository.0.join(NAMESPACE.trim_end_matches('/'));
    let kept = repository.0.join("kept");
    fs::rename(&all, &kept).unwrap();
    for to in [Path::new("nowhere"), &kept] {
        symlink(to, &all).unwrap();
        let tasks = store.tasks();
        assert!(matches!(tasks, Err(Trouble::Unavailable(_))), "{tasks:?}");
        fs::remove_file(&all).unwrap();
    }
}

#[test]
fn what_is_no_task_is_listed_by_its_name() {
    let repository = Repository::new();
    let store = open(&repository);
    let first = publish(&store, &one(), 1).remove(0).tip;
    let names = ["alone", "p/a/b", "p/Upper"].map(|rest| format!("{NAMESPACE}{rest}"));
    for name in &names {
        repository.git(&["update-ref", name, first.position.as_str()], b"");
    }
    fs::write(repository.0.join(NAMESPACE).join("p/.DS_Store"), "").unwrap();
    // Not all of them are files then.
    repository.git(&["pack-refs", "--all"], b"");
    repository.git(&["update-ref", "-d", &names[1]], b"");
    let listed: BTreeSet<String> = store
        .tasks()
        .unwrap()
        .into_iter()
        .map(|listed| match listed {
            Listed::Task(task) => ref_of(&task),
            Listed::Unnamed(name) => format!("unnamed {name}"),
        })
        .collect();
    let expected = [
        ref_of(&one()),
        format!("unnamed {}", names[0]),
        format!("unnamed {}", names[2]),
    ];
    assert_eq!(listed, BTreeSet::from(expected));
}

/// Written by hand, with every hash right.
#[test]
fn a_history_that_does_not_hold_together_is_broken_where_it_does_not() {
    let repository = Repository::new();
    let store = open(&repository);
    let file = |operation: &str, record: &[u8]| {
        stored(&Published {
            operation: format!("operation-{operation}")
                .as_str()
                .try_into()
                .unwrap(),
            record: digest(record),
        })
    };
    let record = |task: Task, n: u32, previous: Option<Digest>, contents: Contents| {
        stored(&Record::new(task, revision(n), previous, contents).unwrap())
    };
    let s = || vec![start("s", 1)];
    let base = record(one(), 1, None, contents("1", s()));
    let root = repository.commit(&file("1", &base), &base, None);
    let before = || Some(digest(&base));
    let sound = record(one(), 2, before(), contents("2", s()));

    let later = String::from_utf8(sound.clone())
        .unwrap()
        .replace("\"version\": 1", "\"version\": 2,\n  \"new\": true");
    let twice = String::from_utf8(sound.clone()).unwrap();
    let from = twice.find("    {\n      \"id\": \"s\"").unwrap();
    let to = twice.rfind("\n  ]").unwrap();
    let twice = format!("{},\n{}{}", &twice[..to], &twice[from..to], &twice[to..]);
    let id = || "s".try_into().unwrap();
    let mut moved = s();
    moved.insert(0, start("t", 2));

    let cases = [
        (
            record(two(), 2, before(), contents("2", s())),
            Damage::Misplaced,
        ),
        (
            record(one(), 3, before(), contents("2", s())),
            Damage::Misplaced,
        ),
        (base.clone(), Damage::Misplaced),
        (
            record(one(), 2, Some(digest(b"other")), contents("2", s())),
            Damage::Discontinuous,
        ),
        (
            record(one(), 2, before(), contents("2", vec![])),
            Damage::Discontinuous,
        ),
        (
            record(one(), 2, before(), contents("2", moved)),
            Damage::Discontinuous,
        ),
        (
            record(
                one(),
                2,
                before(),
                contents("2", [s(), vec![start("t", 1)]].concat()),
            ),
            Damage::Discontinuous,
        ),
        (later.into_bytes(), Damage::Invalid(Invalid::Version(2))),
        (
            twice.into_bytes(),
            Damage::Invalid(Invalid::StartTwice(id())),
        ),
    ];
    let name = ref_of(&one());
    let read = |tip_of: &str| {
        repository.git(&["update-ref", &name, tip_of], b"");
        tip(&store, &one(), &[])
    };
    for (bytes, why) in cases {
        let commit = repository.commit(&file("2", &bytes), &bytes, Some(&root));
        let at = Some(revision(2));
        assert_eq!(read(&commit), Err(Trouble::Broken { at, why }));
    }

    let two_files = [
        (
            file("2", b"other"),
            sound.clone(),
            "a digest of something else",
        ),
        (
            file("1", &sound),
            sound.clone(),
            "an operation that was used",
        ),
        (b"{}".to_vec(), sound.clone(), "no operation"),
        (file("2", b"no record"), b"no record".to_vec(), "no record"),
    ];
    for (operation, bytes, what) in two_files {
        let commit = repository.commit(&operation, &bytes, Some(&root));
        let at = corrupt_at(read(&commit).unwrap_err());
        assert_eq!(at, Some(revision(2)), "{what}");
    }

    let commit = repository.commit(&file("2", &sound), &sound, Some(&root));
    assert_eq!(read(&commit).unwrap().revision, revision(2));
    let tree = repository.line(&["rev-parse", &format!("{commit}^{{tree}}")]);
    let who = "somebody <a@example.org> 0 +0000";
    let text = format!("tree {tree}\nparent {root}\nauthor {who}\ncommitter {who}\n\n");
    let foreign = repository.write("commit", text.as_bytes());
    assert_eq!(corrupt_at(read(&foreign).unwrap_err()), None);
}

/// All of these change what Git shows of a history, and not one of them what the commits say.
#[test]
fn nothing_beside_the_commits_can_hide_a_revision() {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 3);
    let last = receipts[2].tip.clone();
    let id = last.position.as_str();
    fs::write(repository.0.join("shallow"), format!("{id}\n")).unwrap();
    assert_eq!(repository.line(&["rev-list", "--count", id]), "1");
    assert_eq!(tip(&store, &one(), &[]), Ok(last.clone()));
    fs::remove_file(repository.0.join("shallow")).unwrap();

    fs::create_dir_all(repository.0.join("info")).unwrap();
    fs::write(repository.0.join("info/grafts"), format!("{id}\n")).unwrap();
    assert_eq!(repository.line(&["rev-list", "--count", id]), "1");
    assert_eq!(tip(&store, &one(), &[]), Ok(last.clone()));
    fs::remove_file(repository.0.join("info/grafts")).unwrap();

    let first = receipts[0].tip.position.as_str();
    repository.git(&["replace", id, first], b"");
    assert_eq!(repository.line(&["rev-list", "--count", id]), "1");
    assert_eq!(tip(&store, &one(), &[]), Ok(last));
}

#[test]
fn packed_objects_and_refs_are_as_good() {
    let repository = Repository::new();
    let store = open(&repository);
    let receipts = publish(&store, &one(), 3);
    repository.git(&["gc", "--quiet", "--prune=now"], b"");
    assert!(!repository.0.join(ref_of(&one())).exists());
    assert_eq!(store.tasks().unwrap(), [Listed::Task(one())]);
    let last = receipts[2].tip.clone();
    let next = request(&one(), "4", Some(&last), contents("4", vec![]));
    assert_eq!(store.publish(&next).unwrap().tip.revision, revision(4));

    let packed = repository.0.join("packed-refs");
    let mut text = fs::read_to_string(&packed).unwrap();
    text.push_str("no line of such a file\n");
    fs::write(&packed, text).unwrap();
    assert!(matches!(store.tasks(), Err(Trouble::Unavailable(_))));
    let nothing = tip(&store, &two(), &[]);
    assert!(
        matches!(nothing, Err(Trouble::Unavailable(_))),
        "{nothing:?}"
    );
}

/// If Git takes it for a list of nothing, a task that is only packed looks like one that nobody has started.
#[test]
fn a_list_of_packed_refs_that_git_did_not_write_is_an_error() {
    let repository = Repository::new();
    let store = open(&repository);
    let packed = publish(&store, &one(), 1).remove(0).tip;
    let list = repository.0.join("packed-refs");
    assert!(!list.exists());
    assert_eq!(tip(&store, &one(), &[]), Ok(packed.clone()), "no list");
    assert_eq!(store.tasks().unwrap(), [Listed::Task(one())], "no list");
    repository.git(&["pack-refs", "--all"], b"");
    assert!(!repository.0.join(ref_of(&one())).exists());
    let loose = publish(&store, &two(), 1).remove(0).tip;

    let kept = repository.0.join("kept");
    let answers = || {
        let again = request(&one(), "again", None, contents("again", vec![]));
        let is_silent = |trouble: &Trouble| matches!(trouble, Trouble::Unavailable(_));
        let mut answers = Vec::new();
        if !tip(&store, &one(), &[]).is_err_and(|trouble| is_silent(&trouble)) {
            answers.push("a read of the packed one");
        }
        if !tip(&store, &two(), &[]).is_err_and(|trouble| is_silent(&trouble)) {
            answers.push("a read of the loose one");
        }
        if !store.tasks().is_err_and(|trouble| is_silent(&trouble)) {
            answers.push("the list");
        }
        match store.publish(&again) {
            Err(PublishError::Trouble(Trouble::Unavailable(_))) => {}
            Ok(_) => answers.push("a second start"),
            Err(_) => answers.push("a publish"),
        }
        answers
    };
    type Make<'a> = &'a dyn Fn();
    let instead: [(&str, Make); 5] = [
        ("a link to nowhere", &|| symlink("nowhere", &list).unwrap()),
        ("a link to the list", &|| symlink(&kept, &list).unwrap()),
        ("a directory", &|| fs::create_dir(&list).unwrap()),
        ("nothing in it", &|| fs::write(&list, "").unwrap()),
        ("one that cannot be read", &|| {
            fs::copy(&kept, &list).unwrap();
            common::writable(&list, 0o000);
        }),
    ];
    let mut answered = Vec::new();
    for (what, make) in instead {
        fs::rename(&list, &kept).unwrap();
        make();
        answered.extend(answers().into_iter().map(|answer| (what, answer)));
        if fs::symlink_metadata(&list).unwrap().is_dir() {
            fs::remove_dir(&list).unwrap();
        }
        fs::rename(&kept, &list).unwrap();
    }
    assert_eq!(answered, []);

    // Git would wait for somebody to write to it.
    fs::rename(&list, &kept).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&list)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(answers(), [""; 0], "a pipe");
    fs::rename(&kept, &list).unwrap();

    assert_eq!(tip(&store, &one(), &[]), Ok(packed));
    assert_eq!(tip(&store, &two(), &[]), Ok(loose));
    assert_eq!(store.tasks().unwrap().len(), 2);
}

// ─── The repository and what is around it ────────────────────────────────────

#[test]
fn a_repository_that_is_not_its_own_is_refused() {
    let refused = |repository: &Repository, why: &str| {
        let Err(Trouble::Unavailable(reason)) = GitStore::open(&repository.0) else {
            panic!("it was opened, and {why}")
        };
        assert!(reason.contains(why), "{reason}");
    };
    let empty = Repository::directory();
    refused(&empty, "not a git repository");
    let left = fs::read_dir(&empty.0).unwrap().count();
    assert_eq!(left, 0, "nobody made one");

    let gone = Repository::directory();
    fs::remove_dir(&gone.0).unwrap();
    refused(&gone, "No such file");
    assert!(!gone.0.exists());

    let checkout = Repository::new();
    checkout.git(&["config", "core.bare", "false"], b"");
    refused(&checkout, "not bare");
    refused(
        &Repository::with(&["--bare", "--ref-format=reftable"]),
        "not in files",
    );

    let remote = Repository::new();
    remote.git(&["remote", "add", "origin", "elsewhere"], b"");
    refused(&remote, "a remote");

    let worktree = Repository::new();
    let first = publish(&open(&worktree), &one(), 1).remove(0).tip;
    let place = worktree.0.join("linked");
    let args = ["worktree", "add", "--quiet", "--detach", "--no-checkout"];
    let place = [place.to_str().unwrap(), first.position.as_str()];
    worktree.git(&[&args[..], &place].concat(), b"");
    refused(&worktree, "a worktree");

    let alternates = Repository::new();
    let file = alternates.0.join("objects/info/alternates");
    fs::write(file, format!("{}\n", worktree.0.join("objects").display())).unwrap();
    refused(&alternates, "objects elsewhere");

    let linked = Repository::new();
    let elsewhere = linked.0.join("elsewhere");
    fs::rename(linked.0.join("objects"), &elsewhere).unwrap();
    symlink(&elsewhere, linked.0.join("objects")).unwrap();
    refused(&linked, "objects are elsewhere");
}

#[test]
fn a_repository_with_longer_names_works_as_well() {
    let repository = Repository::with(&["--bare", "--object-format=sha256"]);
    let store = open(&repository);
    let receipts = publish(&store, &one(), 2);
    let last = receipts[1].tip.clone();
    assert_eq!(last.position.as_str().len(), 64);
    assert_eq!(tip(&store, &one(), &[receipts[0].wake()]), Ok(last));
}

const CHILD: &str = "HANDOFF_TEST_REPOSITORY";

/// Not a test of its own: see the next one.
#[test]
#[ignore = "it is started by another test, with an environment of its own"]
fn publishes_where_it_is_told_to() {
    let dir = std::env::var_os(CHILD).unwrap();
    let store = GitStore::open(dir.as_ref()).unwrap();
    publish(&store, &one(), 2);
}

/// A process of its own, since the environment is one for all tests here.
#[test]
fn the_environment_of_the_caller_leads_nowhere() {
    let (mine, other) = (Repository::new(), Repository::new());
    mine.git(&["config", "core.logAllRefUpdates", "always"], b"");
    let hooks = other.0.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("reference-transaction");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    common::writable(&hook, 0o755);
    // Also one that is not known by its name.
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "publishes_where_it_is_told_to", "--ignored"])
        .env(CHILD, &mine.0)
        .env("GIT_DIR", &other.0)
        .env("GIT_COMMON_DIR", &other.0)
        .env("GIT_OBJECT_DIRECTORY", other.0.join("objects"))
        .env("GIT_NAMESPACE", "elsewhere")
        .env("GIT_COMMITTER_NAME", "Somebody Real")
        .env("GIT_AUTHOR_NAME", "Somebody Real")
        .env("GIT_COMMITTER_DATE", "@1000000000 +0000")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.hooksPath")
        .env("GIT_CONFIG_VALUE_0", &hooks)
        .env("LC_ALL", "de_DE.UTF-8")
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stdout)
    );
    let expected = Repository::new();
    let receipts = publish(&open(&expected), &one(), 2);
    assert_eq!(tip(&open(&mine), &one(), &[]), Ok(receipts[1].tip.clone()));
    assert_eq!(open(&other).tasks().unwrap(), []);
    let log = fs::read_to_string(mine.0.join("logs").join(ref_of(&one()))).unwrap();
    assert!(log.contains("ono-handoff <> 0 +0000"), "{log}");
}
