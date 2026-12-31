//! How onod runs the adapter of a project (RFD 0016, section 10): real programs, most of which misbehave. What onod makes of the
//! answers is in `handoff.rs`.
#[path = "common/adapters.rs"]
mod adapters;
mod common;
use adapters::{APPROVED_AT, Setup, answering, saying};
use common::Directory;
use ono_handoff::{
    adapter::{Evidence, Found, OfContent, OfStart},
    facts::ContentFact,
    names::{Digest, ProjectId, Revision, Scope},
    record::{ContentRef, How, Start, Task},
};
use onod::handoff::adapter::{self, Approval, Approved, Asking, Failure};
use std::{
    fs::{self, Permissions},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::PermissionsExt,
    },
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn project(id: &str) -> ProjectId {
    ProjectId::try_from(id).unwrap()
}
fn text(locator: &str) -> ContentRef {
    ContentRef {
        locator: locator.try_into().unwrap(),
        sha256: Digest::of(b"text"),
    }
}
fn task(project: &ProjectId) -> Task {
    Task {
        project: project.clone(),
        scope: Scope::try_from("task").unwrap(),
    }
}
/// The question that most tests ask.
fn content(asking: &mut Asking, project: &ProjectId) -> Result<ContentFact, Failure> {
    let (task, content) = (task(project), text("notes/a.md"));
    asking.ask(&OfContent {
        task: &task,
        content: &content,
    })
}
fn started(asking: &mut Asking, project: &ProjectId) -> Result<Found, Failure> {
    let start = Start {
        id: "start-1".try_into().unwrap(),
        against: Revision::FIRST,
        how: How::Create {
            key: "a-create-key".try_into().unwrap(),
        },
    };
    asking.ask(&OfStart {
        task: &task(project),
        start: &start,
    })
}
fn after(why: Failure) -> Failure {
    Failure::After(Box::new(why))
}
/// Waits for a file that an adapter writes whole.
fn written(file: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(text) = fs::read_to_string(file)
            && text.ends_with('\n')
        {
            return text;
        }
        assert!(Instant::now() < deadline, "nobody wrote {}", file.display());
        thread::sleep(Duration::from_millis(2));
    }
}
fn is_alive(pid: &str) -> bool {
    let pid: libc::pid_t = pid.trim().parse().unwrap();
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 }
}
/// What was killed is gone once its new parent has noticed.
fn until_gone(pid: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while is_alive(pid) {
        assert!(Instant::now() < deadline, "{pid} still runs");
        thread::sleep(Duration::from_millis(2));
    }
}

// ─── What it gets ────────────────────────────────────────────────────────────

#[test]
fn one_run_answers_every_question_of_a_call_and_says_whose_answers_they_are() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let runs = dir.0.join("runs");
    let answers = saying(r#""matches""#, r#"["started"]"#, r#""over""#);
    let script = format!("echo $$ >> '{}'\n{answers}", runs.display());
    let sha256 = setup.set(&p, &script);

    let mut asking = setup.asking(&p);
    assert_eq!(asking.by(), None);
    assert!(!runs.exists(), "it runs only once something is asked");
    for _ in 0..3 {
        assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    }
    let begun = Found::Evidence(vec![Evidence::Started]);
    assert_eq!(started(&mut asking, &p), Ok(begun));
    let by = asking.by().unwrap();
    assert_eq!((&by.sha256, by.at), (&sha256, APPROVED_AT));
    asking.end();
    assert!(asking.notes().is_empty(), "{:?}", asking.notes());
    // That is over.
    assert_eq!(content(&mut asking, &p), Err(Failure::Ended));
    let runs = fs::read_to_string(runs).unwrap();
    assert_eq!(runs.lines().count(), 1);
    assert!(!is_alive(&runs));
}

#[test]
fn it_gets_three_files_three_variables_and_a_folder_of_its_own() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("P.1"));
    let found = dir.0.join("found");
    // The shell adds some variables itself, but exports only those that it has been given.
    let look = format!(
        "{{ /usr/bin/env; echo \"cwd=$(pwd -P)\"; echo \"files=$(ls /dev/fd | tr '\\n' ' ')\"; echo \"group=$(ps -o pgid= -p $$ | tr -d ' ') $$\"; }} > '{}'\n",
        found.display()
    );
    setup.set(&p, &(look + &saying(r#""matches""#, "[]", r#""open""#)));
    // As a library could open one: it stays open in every program that is started.
    let folder = fs::File::open(&dir.0).unwrap();
    // SAFETY: the file is open, and nobody else has the new one.
    let forgotten =
        unsafe { OwnedFd::from_raw_fd(libc::fcntl(folder.as_raw_fd(), libc::F_DUPFD, 60)) };
    let number = forgotten.as_raw_fd().to_string();
    let has_it = |files: &str| files.split_whitespace().any(|file| file == number);
    let other = Command::new("ls").arg("/dev/fd").output().unwrap();
    let other = String::from_utf8(other.stdout).unwrap();
    assert!(has_it(&other), "otherwise this shows nothing: {other}");

    let mut asking = setup.asking(&p);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    asking.end();
    let found = fs::read_to_string(found).unwrap();
    let value = |name: &str| {
        let line = found.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap_or_else(|| panic!("no {name} in {found}"))
    };
    assert_eq!(value("PATH="), "/usr/bin:/bin:/usr/sbin:/sbin");
    let home = std::env::home_dir().unwrap();
    assert_eq!(value("HOME="), home.to_str().unwrap());
    assert_eq!(value("LANG="), "C.UTF-8");
    // `PWD`, `SHLVL`, `OLDPWD` and `_` are the shell's own.
    let own = ["PATH", "HOME", "LANG", "PWD", "OLDPWD", "SHLVL", "_"];
    let more = found.lines().take_while(|line| !line.starts_with("cwd="));
    // macOS gives this one to every program.
    let more = more.filter(|line| !line.starts_with("__CF_USER_TEXT_ENCODING="));
    for line in more {
        let name = line.split('=').next().unwrap();
        assert!(own.contains(&name), "{line}");
    }
    let folder = setup.state.join("adapters/%50%2e1").canonicalize();
    assert_eq!(value("cwd="), folder.unwrap().to_str().unwrap());
    let files = value("files=");
    assert!(files.starts_with("0 1 2 ") && !has_it(files), "{files}");
    let (group, pid) = value("group=").split_once(' ').unwrap();
    assert_eq!(group, pid, "it leads a group");
}

// ─── What is no answer ───────────────────────────────────────────────────────

#[test]
fn whatever_is_no_answer_ends_the_run_and_leaves_the_rest_unanswered() {
    let dir = Directory::create();
    // Only the ones that wait for a limit need it.
    let setup = Setup::new(&dir.0).with_limits(1_500, 20_000);
    let good = r#"say '"matches"'"#;
    let cases = [
        ("ends at once", "exit 0".to_owned(), Failure::Ended),
        (
            "ends after the question",
            "read -r line; exit 3".into(),
            Failure::Ended,
        ),
        (
            "ends in the middle of its answer",
            answering("printf '{\"id\":\"%s\",\"answer\":\"mat' \"$id\"; exit"),
            Failure::Ended,
        ),
        (
            "crashes",
            "read -r line; kill -SEGV $$".into(),
            Failure::Ended,
        ),
        ("is silent", answering(":"), Failure::TooSlow),
        ("does not read", "sleep 60".into(), Failure::TooSlow),
        (
            "begins and does not go on",
            answering("printf '{\"id\":'"),
            Failure::TooSlow,
        ),
        (
            "numbers its answers",
            answering("id=1; say '\"matches\"'"),
            Failure::AnotherId,
        ),
        (
            "greets",
            format!("echo '{{\"id\":\"hello\"}}'\n{}", answering(good)),
            Failure::AnotherId,
        ),
        ("writes prose", answering("echo fine"), Failure::Unreadable),
        (
            "writes an empty line",
            answering("echo"),
            Failure::Unreadable,
        ),
        (
            "says another word",
            answering("say '\"perhaps\"'"),
            Failure::Unreadable,
        ),
        (
            "answers another kind of question",
            answering("say '\"over\"'"),
            Failure::Unreadable,
        ),
        (
            "adds a field",
            answering("printf '{\"id\":\"%s\",\"answer\":\"matches\",\"at\":5}\\n' \"$id\""),
            Failure::Unreadable,
        ),
        (
            "writes without an end",
            answering("cat /dev/zero"),
            Failure::TooLong,
        ),
        (
            "writes a long answer",
            answering("printf '%0100000d\\n' 0"),
            Failure::TooLong,
        ),
    ];
    for (what, script, expected) in cases {
        let p = project("p");
        let pid = dir.0.join("pid");
        let _ = fs::remove_file(&pid);
        setup.set(&p, &format!("echo $$ > '{}'\n{script}", pid.display()));
        let mut asking = setup.asking(&p);
        let began = Instant::now();
        assert_eq!(content(&mut asking, &p), Err(expected.clone()), "{what}");
        assert!(began.elapsed() < Duration::from_secs(10), "{what}");
        // It is gone before anybody is told, and nobody asks a new one.
        assert!(!is_alive(&written(&pid)), "{what}");
        let _ = fs::remove_file(&pid);
        for _ in 0..2 {
            let next = content(&mut asking, &p);
            assert_eq!(next, Err(after(expected.clone())), "{what}");
        }
        assert!(!pid.exists(), "{what}");
        assert!(asking.by().is_some(), "{what}");
        let notes = asking.notes();
        assert!(
            notes[0].contains(&expected.to_string()),
            "{what}: {notes:?}"
        );
    }
}

#[test]
fn a_second_answer_is_none_to_the_next_question() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    for twice in [
        "say '\"matches\"'; say '\"matches\"'",
        // As if it knew what comes next.
        "say '\"matches\"'; id=next; say '\"matches\"'",
    ] {
        setup.set(&p, &answering(twice));
        let mut asking = setup.asking(&p);
        // Nobody looks for more once the last question is answered.
        assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
        let next = content(&mut asking, &p);
        assert_eq!(next, Err(Failure::AnotherId), "{twice}");
    }
}

#[test]
fn a_long_question_arrives_whole_and_one_that_nobody_reads_keeps_nobody() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let setup = setup.with_limits(5_000, 20_000);
    // Far more than a pipe takes at once.
    let many = 5_000;
    let fields: Vec<_> = (0..many).map(|n| text(&format!("notes/{n}.md"))).collect();
    let record = {
        use ono_handoff::record::{Contents, Record};
        let contents = Contents {
            owner: ono_handoff::names::Role::Orchestrator,
            decision: text("notes/decision.md"),
            acceptance: text("notes/acceptance.md"),
            evidence: fields,
            starts: vec![],
        };
        Record::new(task(&p), Revision::FIRST, None, contents).unwrap()
    };
    let question = ono_handoff::adapter::OfWork { record: &record };
    let last = format!("notes/{}.md", many - 1);
    let script = answering(&format!(
        "case $line in *'{last}'*) say '\"over\"';; *) say '\"open\"';; esac"
    ));
    setup.set(&p, &script);
    let mut asking = setup.asking(&p);
    let over = ono_handoff::facts::WorkFact::Over;
    assert_eq!(asking.ask(&question), Ok(over));
    drop(asking);

    let setup = setup.with_limits(300, 20_000);
    setup.set(&p, "sleep 60");
    let mut asking = setup.asking(&p);
    assert_eq!(asking.ask(&question), Err(Failure::TooSlow));
}

#[test]
fn the_time_of_a_call_counts_for_all_of_its_questions() {
    let dir = Directory::create();
    let setup = Setup::new(&dir.0).with_limits(10_000, 1_000);
    let p = project("p");
    setup.set(&p, &answering("sleep 0.3; say '\"matches\"'"));
    let mut asking = setup.asking(&p);
    let began = Instant::now();
    let failure = (0..20).find_map(|_| content(&mut asking, &p).err());
    assert_eq!(failure, Some(Failure::OutOfTime));
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(990), "{took:?}");
    assert!(took < Duration::from_secs(8), "{took:?}");
}

// ─── Its error output, and what it leaves behind ─────────────────────────────

#[test]
fn the_error_output_never_blocks_it_and_only_its_end_is_kept() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    // Before and after its answer, and with what would move a cursor.
    let flood = "head -c 300000 /dev/zero | tr '\\0' x >&2";
    let body = format!("{flood}; printf '\\033[2Jthe end\\n' >&2; say '\"matches\"'");
    setup.set(&p, &answering(&body));
    let mut asking = setup.asking(&p);
    for _ in 0..2 {
        assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    }
    asking.end();
    let notes = asking.notes();
    let [note] = &notes[..] else {
        panic!("{} notes", notes.len());
    };
    assert!(note.ends_with("the end") && note.contains("adapter of p"));
    assert!(note.len() > 4_000 && note.len() < 4_300, "{}", note.len());
    assert!(!note.contains(char::is_control));
}

#[test]
fn its_children_end_with_it_and_one_with_a_session_of_its_own_keeps_nobody() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let (child, other) = (dir.0.join("child"), dir.0.join("other"));
    // Both have its output and its error output.
    let script = format!(
        "sleep 60 & echo $! > '{}'\nperl -MPOSIX -e 'setsid; print STDERR \"I stay\\n\"; open F, \">\", $ARGV[0]; print F \"$$\\n\"; close F; sleep 60' '{}' &\n{}",
        child.display(),
        other.display(),
        saying(r#""matches""#, "[]", r#""open""#)
    );
    setup.set(&p, &script);
    let mut asking = setup.asking(&p);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    let (child, other) = (written(&child), written(&other));
    let began = Instant::now();
    asking.end();
    let took = began.elapsed();
    let has_stayed = is_alive(&other);
    if has_stayed {
        let pid: libc::pid_t = other.trim().parse().unwrap();
        // SAFETY: this test has started it.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    assert!(has_stayed, "otherwise this shows nothing");
    assert!(took < Duration::from_secs(5), "{took:?}");
    until_gone(&child);
    assert!(asking.notes()[0].contains("I stay"), "{:?}", asking.notes());
    // The next call has the project to itself again.
    setup.set(&p, &saying(r#""differs""#, "[]", r#""open""#));
    assert_eq!(content(&mut setup.asking(&p), &p), Ok(ContentFact::Differs));
}

#[test]
fn a_call_that_is_dropped_leaves_no_program() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let pid = dir.0.join("pid");
    let answers = saying(r#""matches""#, "[]", r#""open""#);
    setup.set(&p, &format!("echo $$ > '{}'\n{answers}", pid.display()));
    let mut asking = setup.asking(&p);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    let pid = written(&pid);
    assert!(is_alive(&pid));
    drop(asking);
    assert!(!is_alive(&pid));
}

// ─── Which program ───────────────────────────────────────────────────────────

#[test]
fn only_a_whole_copy_that_was_approved_for_this_project_is_run() {
    let dir = Directory::create();
    let (setup, p, q) = (Setup::new(&dir.0), project("p"), project("q"));
    let says = |word: &str| saying(&format!("\"{word}\""), "[]", r#""open""#);
    let answer = |project: &ProjectId| content(&mut setup.asking(project), project);
    assert_eq!(answer(&p), Err(Failure::NoAdapter));

    // A copy alone is no approval, and neither is one for another project.
    let program = dir.0.join("mine");
    fs::write(&program, format!("#!/bin/sh\n{}\n", says("matches"))).unwrap();
    adapter::keep(&setup.state, &p, &program).unwrap();
    assert_eq!(answer(&p), Err(Failure::NoAdapter));
    let first = setup.set_file(&q, &program);
    assert_eq!(answer(&q), Ok(ContentFact::Matches));
    assert_eq!(answer(&p), Err(Failure::NoAdapter));
    // Not even if its file has the name that this project's would have.
    fs::copy(setup.adapters.file(&q), setup.adapters.file(&p)).unwrap();
    assert!(matches!(answer(&p), Err(Failure::Approval(_))));

    // What is at the path does not matter.
    setup.set_file(&p, &program);
    fs::write(&program, format!("#!/bin/sh\n{}\n", says("differs"))).unwrap();
    assert_eq!(answer(&p), Ok(ContentFact::Matches));
    fs::remove_file(&program).unwrap();
    assert_eq!(answer(&p), Ok(ContentFact::Matches));

    // A copy that somebody has changed since, and looks at once more before each run.
    let copy = setup.copy(&p, &first);
    let whole = fs::read(&copy).unwrap();
    fs::set_permissions(&copy, Permissions::from_mode(0o700)).unwrap();
    fs::write(&copy, format!("#!/bin/sh\n{}\n", says("missing"))).unwrap();
    assert_eq!(answer(&p), Err(Failure::Damaged));
    let aside = dir.0.join("aside");
    fs::write(&aside, &whole).unwrap();
    fs::remove_file(&copy).unwrap();
    assert_eq!(answer(&p), Err(Failure::Gone));
    std::os::unix::fs::symlink(&aside, &copy).unwrap();
    assert_eq!(
        answer(&p),
        Err(Failure::Damaged),
        "a link can lead elsewhere"
    );
    // To set it again mends it.
    assert_eq!(adapter::keep(&setup.state, &p, &aside).unwrap(), first);
    assert_eq!(answer(&p), Ok(ContentFact::Matches));
    let mode = fs::symlink_metadata(&copy).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o500);

    // A person takes it back.
    setup.approve(&p, None);
    assert_eq!(answer(&p), Err(Failure::NoAdapter));
    assert_eq!(answer(&q), Ok(ContentFact::Matches));
}

#[test]
fn an_approval_that_others_could_write_counts_for_nothing() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    setup.set(&p, &saying(r#""matches""#, "[]", r#""open""#));
    let file = setup.adapters.file(&p);
    let refused = || {
        let answer = content(&mut setup.asking(&p), &p);
        assert!(matches!(answer, Err(Failure::Approval(_))), "{answer:?}");
    };
    fs::set_permissions(&file, Permissions::from_mode(0o666)).unwrap();
    refused();
    fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    assert!(content(&mut setup.asking(&p), &p).is_ok());
    fs::write(&file, "{").unwrap();
    refused();
}

#[test]
fn a_program_that_does_not_start_is_no_answer_and_no_link_is_copied() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let program = dir.0.join("odd");
    fs::write(&program, "#!/no/such/shell\n").unwrap();
    setup.set_file(&p, &program);
    let mut asking = setup.asking(&p);
    let first = content(&mut asking, &p);
    assert!(matches!(first, Err(Failure::NotRun(_))), "{first:?}");
    assert_eq!(content(&mut asking, &p), first);
    assert_eq!(asking.by(), None);

    let link = dir.0.join("link");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    let folder = setup.state.join("adapters/p");
    let count = || fs::read_dir(&folder).unwrap().count();
    let before = count();
    let refused = adapter::keep(&setup.state, &p, &link).unwrap_err();
    assert!(refused.to_string().contains("link"), "{refused}");
    for bad in [&dir.0, &dir.0.join("nothing"), Path::new("/dev/null")] {
        assert!(adapter::keep(&setup.state, &p, bad).is_err(), "{bad:?}");
    }
    assert_eq!(count(), before);
}

#[test]
fn a_run_goes_on_with_the_copy_that_was_approved_as_it_began() {
    let dir = Directory::create();
    let (setup, p) = (Setup::new(&dir.0), project("p"));
    let first = setup.set(&p, &saying(r#""matches""#, "[]", r#""open""#));
    let mut asking = setup.asking(&p);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    let second = setup.set(&p, &saying(r#""differs""#, "[]", r#""open""#));
    assert_ne!(first, second);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Matches));
    assert_eq!(asking.by().unwrap().sha256, first);
    drop(asking);
    let mut asking = setup.asking(&p);
    assert_eq!(content(&mut asking, &p), Ok(ContentFact::Differs));
    assert_eq!(asking.by().unwrap().sha256, second);
}

/// An older onod must not take a later form for none, and what is approved is written as this.
#[test]
fn an_approval_names_the_project_the_path_the_digest_and_the_time() {
    let approval = Approval {
        project: project("p"),
        adapter: Some(Approved {
            path: "/a/b".into(),
            sha256: Digest::of(b""),
            at: 5,
        }),
    };
    let text = serde_json::to_string(&approval).unwrap();
    let digest = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(
        text,
        format!(r#"{{"project":"p","adapter":{{"path":"/a/b","sha256":"{digest}","at":5}}}}"#)
    );
    let later = text.replace(r#""at":5"#, r#""at":5,"until":6"#);
    assert!(serde_json::from_str::<Approval>(&later).is_err());
}

// ─── One at a time ───────────────────────────────────────────────────────────

#[test]
fn a_project_has_one_run_at_a_time_and_waits_for_no_other_project() {
    let dir = Directory::create();
    let (setup, p, q) = (Setup::new(&dir.0), project("p"), project("q"));
    let log = dir.0.join("log");
    let answers = |name: &str| {
        let log = log.display();
        answering(&format!(
            "echo '{name} begins' >> '{log}'; sleep 0.2; echo '{name} ends' >> '{log}'; say '\"matches\"'"
        ))
    };
    setup.set(&p, &answers("p"));
    setup.set(&q, &saying(r#""differs""#, "[]", r#""open""#));
    let mut hangs = setup.asking(&p);
    assert_eq!(content(&mut hangs, &p), Ok(ContentFact::Matches));
    thread::scope(|scope| {
        let waiting: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| content(&mut setup.asking(&p), &p)))
            .collect();
        // While all of those wait, for as long as this one has the project.
        assert_eq!(content(&mut setup.asking(&q), &q), Ok(ContentFact::Differs));
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
        hangs.end();
        for one in waiting {
            assert_eq!(one.join().unwrap(), Ok(ContentFact::Matches));
        }
    });
    let log = fs::read_to_string(&log).unwrap();
    let lines: Vec<_> = log.lines().collect();
    assert_eq!(lines, ["p begins", "p ends"].repeat(4));
}

#[test]
fn whoever_waits_too_long_gets_no_answer_and_leaves_the_line() {
    let dir = Directory::create();
    let setup = Setup::new(&dir.0).with_limits(20_000, 20_000);
    let p = project("p");
    setup.set(&p, &saying(r#""matches""#, "[]", r#""open""#));
    let mut has_it = setup.asking(&p);
    assert_eq!(content(&mut has_it, &p), Ok(ContentFact::Matches));
    let short = setup.adapters.clone().with_limits(adapter::Limits {
        question: Duration::from_secs(20),
        call: Duration::from_millis(200),
    });
    let mut waits = Asking::new(&short, &setup.state, &p, &setup.turns);
    let began = Instant::now();
    assert_eq!(content(&mut waits, &p), Err(Failure::NoTurn));
    assert!(began.elapsed() >= Duration::from_millis(190));
    assert_eq!(content(&mut waits, &p), Err(Failure::NoTurn));
    // The one that has it is not disturbed, and the next one does not wait for whoever has left.
    assert_eq!(content(&mut has_it, &p), Ok(ContentFact::Matches));
    has_it.end();
    let mut next = setup.asking(&p);
    assert_eq!(content(&mut next, &p), Ok(ContentFact::Matches));
}
