use ono_harnesses::{
    Agy, Claude, Codex, Conversation, HarnessAdapter, HarnessError, LaunchRequest,
    ORCHESTRATOR_AUTOCOMPACT_TOKENS, Pi, event::Effort,
};
use ono_rex::Launch;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

fn request(prompt: Option<&str>) -> LaunchRequest<'_> {
    LaunchRequest {
        cwd: Path::new("/work"),
        prompt,
        model: Some("m"),
        effort: None,
        conversation_id: None,
        config_dir: Path::new("/config"),
        autocompact_tokens: None,
        reporter: None,
    }
}

fn conversation() -> Conversation {
    Conversation {
        id: "c1".into(),
        transcript: Some("/t/c1.jsonl".into()),
    }
}

fn args(launch: &Launch) -> Vec<&str> {
    assert_eq!(launch.cwd, Path::new("/work"));
    launch
        .args
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect()
}

fn env(launch: &Launch) -> Vec<(&str, &str)> {
    launch
        .env
        .iter()
        .map(|(name, value)| (name.to_str().unwrap(), value.to_str().unwrap()))
        .collect()
}

#[test]
fn claude_takes_the_chosen_id_or_resumes() {
    let adapter = Claude::default();
    let launch = adapter
        .launch(LaunchRequest {
            conversation_id: Some("c0"),
            ..request(Some("-hi"))
        })
        .unwrap();
    assert_eq!(launch.program, "claude");
    assert_eq!(
        args(&launch),
        ["--session-id", "c0", "--model", "m", "--", "-hi"]
    );
    assert_eq!(env(&launch), [("CLAUDE_CONFIG_DIR", "/config")]);
    let launch = adapter.resume(request(None), &conversation()).unwrap();
    assert_eq!(args(&launch), ["--resume", "c1", "--model", "m"]);
}

#[test]
fn codex_never_uses_the_shared_daemon() {
    let adapter = Codex::default();
    let launch = adapter.launch(request(Some("resume"))).unwrap();
    assert_eq!(
        args(&launch),
        ["--no-daemon", "--model", "m", "--", "resume"]
    );
    assert_eq!(env(&launch), [("CODEX_HOME", "/config")]);
    let launch = adapter
        .resume(request(Some("hi")), &conversation())
        .unwrap();
    assert_eq!(
        args(&launch),
        ["--no-daemon", "resume", "--model", "m", "c1", "--", "hi"]
    );
}

#[test]
fn agy_runs_under_its_own_home() {
    let adapter = Agy::default();
    let launch = adapter.launch(request(Some("-hi"))).unwrap();
    assert_eq!(
        args(&launch),
        ["--model", "m", "--prompt-interactive", "-hi"]
    );
    assert_eq!(env(&launch), [("HOME", "/config")]);
    let launch = adapter.resume(request(None), &conversation()).unwrap();
    assert_eq!(args(&launch), ["--model", "m", "--conversation", "c1"]);
}

#[test]
fn pi_resumes_the_file_and_reads_no_prompt_as_one() {
    let adapter = Pi::default();
    let launch = adapter.launch(request(Some("@hi"))).unwrap();
    assert_eq!(args(&launch), ["--model", "m", "--", " @hi"]);
    assert_eq!(
        env(&launch),
        [
            ("HOME", "/config"),
            ("PI_CODING_AGENT_DIR", "/config/.pi/agent")
        ]
    );
    let launch = adapter
        .resume(request(Some("hi")), &conversation())
        .unwrap();
    assert_eq!(
        args(&launch),
        ["--model", "m", "--session", "/t/c1.jsonl", "--", "hi"]
    );
    let unsaved = Conversation {
        transcript: None,
        ..conversation()
    };
    let launch = adapter.resume(request(None), &unsaved).unwrap();
    assert_eq!(args(&launch), ["--model", "m", "--session", "c1"]);
}

/// The arguments of a start and of a resume, both with a prompt.
fn both<A: HarnessAdapter>(
    adapter: &A,
    (config_dir, old): (&Path, &Conversation),
    model: Option<&str>,
    effort: Option<Effort>,
) -> [String; 2] {
    let request = || LaunchRequest {
        model,
        effort,
        config_dir,
        ..request(Some("hi"))
    };
    let start = adapter.launch(request()).unwrap();
    let resume = adapter.resume(request(), old).unwrap();
    [args(&start).join(" "), args(&resume).join(" ")]
}

/// What Codex writes into a transcript for a turn, and for a change of the settings.
fn turn(model: &str) -> String {
    format!(
        r#"{{"ordinal":5,"type":"turn_context","payload":{{"turn_id":"t","model":"{model}"}}}}"#
    )
}
fn settings(conversation: &str, model: &str) -> String {
    format!(
        r#"{{"type":"event_msg","payload":{{"type":"thread_settings_applied","thread_id":"{conversation}","thread_settings":{{"model":"{model}"}}}}}}"#
    )
}
fn said(text: &str) -> String {
    format!(r#"{{"type":"response_item","payload":{{"type":"message","content":"{text}"}}}}"#)
}

/// The first line of every transcript.
fn about(conversation: &str) -> String {
    format!(
        r#"{{"ordinal":0,"type":"session_meta","payload":{{"id":"{conversation}","cwd":"/work"}}}}"#
    )
}

/// The transcript of `c1` in a Codex home of its own.
struct Transcript {
    home: PathBuf,
    path: PathBuf,
}
impl Transcript {
    fn of(lines: &[String]) -> Self {
        Self::new(&([&[about("c1")], lines].concat().join("\n") + "\n"))
    }
    fn new(text: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let home = std::env::temp_dir().join(format!(
            "ono-launch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(home.join("sessions")).unwrap();
        let path = home.join("sessions/rollout-c1.jsonl");
        fs::write(&path, text).unwrap();
        Self { home, path }
    }
    fn conversation(&self) -> Conversation {
        Conversation {
            id: "c1".into(),
            transcript: Some(self.path.clone()),
        }
    }
    /// The model that `c1` goes on with if it is given only an effort.
    fn model(&self) -> Option<String> {
        model_in(&self.home, self.conversation().transcript)
    }
}
impl Drop for Transcript {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn model_in(home: &Path, transcript: Option<PathBuf>) -> Option<String> {
    let request = LaunchRequest {
        model: None,
        effort: Some(Effort::High),
        config_dir: home,
        ..request(None)
    };
    let old = Conversation {
        id: "c1".into(),
        transcript,
    };
    match Codex::default().resume(request, &old) {
        Ok(launch) => Some(args(&launch)[3].to_owned()),
        Err(HarnessError::UnknownModel) => None,
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn an_effort_follows_the_model_on_a_start_and_a_resume() {
    let transcript = Transcript::of(&[turn("own")]);
    let elsewhere = (Path::new("/config"), &conversation());
    for (effort, word) in [
        (Effort::Low, "low"),
        (Effort::Medium, "medium"),
        (Effort::High, "high"),
        (Effort::Xhigh, "xhigh"),
        (Effort::Max, "max"),
    ] {
        assert_eq!(serde_json::to_value(effort).unwrap(), word);
        let codex = format!(r#"-c model_reasoning_effort="{word}""#);
        for (model, flag) in [(Some("m"), "--model m "), (None, "")] {
            assert_eq!(
                both(&Claude::default(), elsewhere, model, Some(effort)),
                [
                    format!("{flag}--effort {word} -- hi"),
                    format!("--resume c1 {flag}--effort {word} -- hi"),
                ]
            );
            assert_eq!(
                both(
                    &Codex::default(),
                    (&transcript.home, &transcript.conversation()),
                    model,
                    Some(effort)
                ),
                [
                    format!("--no-daemon {flag}{codex} -- hi"),
                    // It would forget the conversation's model.
                    format!(
                        "--no-daemon resume --model {} {codex} c1 -- hi",
                        model.unwrap_or("own")
                    ),
                ]
            );
            assert_eq!(
                both(&Agy::default(), elsewhere, model, Some(effort)),
                [
                    format!("{flag}--effort {word} --prompt-interactive hi"),
                    format!("{flag}--effort {word} --conversation c1 --prompt-interactive hi"),
                ]
            );
            assert_eq!(
                both(&Pi::default(), elsewhere, model, Some(effort)),
                [
                    format!("{flag}--thinking {word} -- hi"),
                    format!("{flag}--thinking {word} --session /t/c1.jsonl -- hi"),
                ]
            );
        }
    }
}

#[test]
fn codex_with_only_an_effort_goes_on_with_the_last_model_of_the_conversation() {
    let long = said(&"x".repeat(1024 * 1024));
    for (lines, expected) in [
        (vec![turn("a"), said("hi")], Some("a")),
        (vec![turn("a"), turn("b")], Some("b")),
        (
            vec![
                turn("a"),
                r#"{"type":"turn_context","payload":{"thread_id":"c1","model":"b"}}"#.into(),
            ],
            Some("b"),
        ),
        // Changed after the last turn.
        (vec![turn("a"), settings("c1", "b")], Some("b")),
        (vec![settings("c1", "b"), turn("a")], Some("a")),
        // Another conversation's settings, as those of a subagent.
        (vec![turn("a"), settings("c2", "b")], Some("a")),
        // Text that looks like it is not it.
        (vec![turn("a"), said("turn_context model b")], Some("a")),
        // More than is read at first, also where that begins inside a line.
        (vec![turn("a"), long.clone()], Some("a")),
        (vec![turn("a"), long.clone(), said("hi")], Some("a")),
        // Damage before the last one does not matter.
        (vec![turn("a")[..40].to_owned(), turn("b")], Some("b")),
        (vec![said("hi")], None),
        (vec![], None),
    ] {
        let model = Transcript::of(&lines).model();
        assert_eq!(model.as_deref(), expected, "{:.300}", lines.concat());
    }
}

#[test]
fn a_damaged_or_strange_line_after_the_last_model_leaves_it_unknown() {
    let event = |payload: &str| format!(r#"{{"type":"event_msg","payload":{payload}}}"#);
    let context = |payload: &str| format!(r#"{{"type":"turn_context","payload":{payload}}}"#);
    let mut strange = vec![
        turn("b")[..40].to_owned(),
        String::new(),
        "null".into(),
        r#"{"payload":{"model":"b"}}"#.into(),
        r#"{"type":7,"payload":{"model":"b"}}"#.into(),
        r#"{"type":"turn_context"}"#.into(),
        r#"{"type":"event_msg"}"#.into(),
        turn(""),
        turn(" "),
        // An array is no record, though its fields could be read by their position.
        r#"["turn_context",{"model":"b"}]"#.into(),
        r#"{"type":"","payload":{"model":"b"}}"#.into(),
        r#"{"type":" ","payload":{"model":"b"}}"#.into(),
        r#"{"type":" turn_context","payload":{"model":"b"}}"#.into(),
    ];
    strange.extend(
        [
            "{}",
            "null",
            r#"["b"]"#,
            r#"{"model":null}"#,
            r#"{"model":{"name":"b"}}"#,
            // A turn of another conversation has no place here.
            r#"{"thread_id":"c2","model":"b"}"#,
            r#"{"thread_id":" ","model":"b"}"#,
            r#"{"thread_id":7,"model":"b"}"#,
        ]
        .map(context),
    );
    strange.extend(
        [
            "{}",
            r#"["thread_settings_applied","c1",{"model":"b"}]"#,
            r#"{"type":["thread_settings_applied"]}"#,
            r#"{"type":" ","thread_id":"c1","thread_settings":{"model":"b"}}"#,
            r#"{"type":"thread_settings_applied","thread_id":"","thread_settings":{"model":"b"}}"#,
            r#"{"type":"thread_settings_applied","thread_id":" ","thread_settings":{"model":"b"}}"#,
            r#"{"type":"thread_settings_applied","thread_id":"c1","thread_settings":["b"]}"#,
            // Not even another conversation's are passed over if they are damaged.
            r#"{"type":"thread_settings_applied","thread_id":"c2","thread_settings":["b"]}"#,
            r#"{"type":"thread_settings_applied","thread_id":"c2"}"#,
            r#"{"type":"thread_settings_applied"}"#,
            r#"{"type":"thread_settings_applied","thread_settings":{"model":"b"}}"#,
            r#"{"type":"thread_settings_applied","thread_id":"c1"}"#,
            r#"{"type":"thread_settings_applied","thread_id":"c1","thread_settings":"b"}"#,
            r#"{"type":"thread_settings_applied","thread_id":"c1","thread_settings":{"model":["b"]}}"#,
        ]
        .map(event),
    );
    // It is not in what is read at first.
    let long = said(&"x".repeat(1024 * 1024));
    let lines = [turn("a"), turn("b")[..40].to_owned(), long];
    assert_eq!(Transcript::of(&lines).model(), None);
    let mut taken = vec![];
    for line in strange {
        for lines in [
            vec![turn("a"), line.clone()],
            vec![turn("a"), line.clone(), said("hi")],
        ] {
            if let Some(model) = Transcript::of(&lines).model() {
                taken.push(format!("{model} despite {line}"));
            }
        }
        // The next turn settles it.
        let lines = [turn("a"), line, turn("c")];
        assert_eq!(Transcript::of(&lines).model().as_deref(), Some("c"));
    }
    assert!(taken.is_empty(), "{taken:#?}");
    // Codex ends each line. This one may have been cut off where it still parses.
    let unfinished = [about("c1"), turn("a"), turn("b")].join("\n");
    assert_eq!(Transcript::new(&unfinished).model(), None);
}

#[test]
fn a_transcript_of_another_conversation_or_home_does_not_tell_the_model() {
    let text = |first: &str| format!("{first}\n{}\n", turn("a"));
    for first in [
        about("c2"),
        // A subagent's names the one that started it as well.
        r#"{"type":"session_meta","payload":{"id":"c2","parent_thread_id":"c1"}}"#.into(),
        r#"{"type":"session_meta","payload":{}}"#.into(),
        r#"{"type":"session_meta","payload":["c1"]}"#.into(),
        r#"["session_meta",{"id":"c1"}]"#.into(),
        r#"{"type":"session_meta"}"#.into(),
        r#"{"type":"response_item","payload":{"id":"c1"}}"#.into(),
        about("c1")[..40].into(),
        turn("a"),
    ] {
        assert_eq!(Transcript::new(&text(&first)).model(), None, "{first}");
    }

    let own = Transcript::of(&[turn("a")]);
    let other = Transcript::new(&text(&about("c2")));
    let linked = own.home.join("sessions/linked.jsonl");
    symlink(&other.path, &linked).unwrap();
    assert_eq!(model_in(&own.home, Some(linked)), None);
    // The same conversation, copied into another home.
    assert_eq!(model_in(&other.home, Some(own.path.clone())), None);
    // A person can keep the sessions elsewhere.
    let home = Transcript::of(&[]);
    fs::remove_dir_all(home.home.join("sessions")).unwrap();
    symlink(own.home.join("sessions"), home.home.join("sessions")).unwrap();
    let moved = home.home.join("sessions/rollout-c1.jsonl");
    assert_eq!(model_in(&home.home, Some(moved)).as_deref(), Some("a"));

    let directory = Some(own.home.join("sessions"));
    for transcript in [None, Some("/nowhere".into()), directory] {
        assert_eq!(model_in(&own.home, transcript.clone()), None);
        // Nothing has to be known if a model is given, or nothing is.
        for (model, effort) in [
            (Some("m"), Some(Effort::High)),
            (Some("m"), None),
            (None, None),
        ] {
            let request = LaunchRequest {
                model,
                effort,
                ..request(None)
            };
            let old = Conversation {
                id: "c1".into(),
                transcript: transcript.clone(),
            };
            assert!(Codex::default().resume(request, &old).is_ok());
        }
    }
}

#[test]
fn an_empty_prompt_is_no_prompt() {
    for prompt in [None, Some(""), Some(" \n")] {
        assert_eq!(
            args(&Claude::default().launch(request(prompt)).unwrap()),
            ["--model", "m"]
        );
        assert_eq!(
            args(&Agy::default().launch(request(prompt)).unwrap()),
            ["--model", "m"]
        );
    }
}

#[test]
fn an_id_that_cannot_be_honored_is_an_error() {
    let chosen = || LaunchRequest {
        conversation_id: Some("c0"),
        ..request(None)
    };
    for result in [
        Codex::default().launch(chosen()),
        Agy::default().launch(chosen()),
        Pi::default().launch(chosen()),
    ] {
        assert!(matches!(
            result,
            Err(HarnessError::ConversationIdNotSupported)
        ));
    }
    for id in ["", "--dangerously-skip-permissions", "a b"] {
        let flag = Conversation {
            id: id.into(),
            transcript: None,
        };
        for result in [
            Claude::default().resume(request(None), &flag),
            Codex::default().resume(request(None), &flag),
            Agy::default().resume(request(None), &flag),
            Pi::default().resume(request(None), &flag),
        ] {
            assert!(matches!(
                result,
                Err(HarnessError::InvalidConversationId(_))
            ));
        }
    }
}

#[test]
fn a_relative_configuration_directory_is_refused() {
    let relative = LaunchRequest {
        config_dir: Path::new("config"),
        ..request(None)
    };
    assert!(matches!(
        Claude::default().launch(relative),
        Err(HarnessError::ConfigDirNotAbsolute(_))
    ));
}

#[test]
fn claude_unsets_config_dir_for_default_and_symlink_and_exports_for_custom() {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "ono-claude-home-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let default_dir = root.join(".claude");
    let link_dir = root.join("claude-link");
    let custom_dir = root.join("custom-claude");
    fs::create_dir_all(&default_dir).unwrap();
    fs::create_dir_all(&custom_dir).unwrap();
    symlink(&default_dir, &link_dir).unwrap();

    let adapter = Claude::default().with_home(root.clone());
    let conv = conversation();

    fn make_req(config_dir: &Path) -> LaunchRequest<'_> {
        LaunchRequest {
            config_dir,
            ..request(Some("hi"))
        }
    }

    for dir in [&default_dir, &link_dir] {
        for launch in [
            adapter.launch(make_req(dir)).unwrap(),
            adapter.resume(make_req(dir), &conv).unwrap(),
        ] {
            assert!(
                !launch
                    .env
                    .contains_key(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR")),
                "should not export CLAUDE_CONFIG_DIR for {}",
                dir.display()
            );
            assert!(
                launch
                    .env_remove
                    .contains(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR")),
                "should unset CLAUDE_CONFIG_DIR for {}",
                dir.display()
            );
        }
    }

    for launch in [
        adapter.launch(make_req(&custom_dir)).unwrap(),
        adapter.resume(make_req(&custom_dir), &conv).unwrap(),
    ] {
        assert_eq!(
            launch
                .env
                .get(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR"))
                .map(|v| v.as_os_str()),
            Some(custom_dir.as_os_str())
        );
        assert!(
            !launch
                .env_remove
                .contains(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR"))
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn orchestrator_autocompact_emits_for_orchestrators_and_strips_for_others() {
    let conv = conversation();
    let orch = LaunchRequest {
        autocompact_tokens: Some(ORCHESTRATOR_AUTOCOMPACT_TOKENS),
        ..request(Some("go"))
    };
    let worker = request(Some("go"));

    // Claude Code: --autocompact 150000 on fresh + resume; omitted otherwise.
    let claude = Claude::default();
    for launch in [
        claude.launch(LaunchRequest { ..orch }).unwrap(),
        claude.resume(LaunchRequest { ..orch }, &conv).unwrap(),
    ] {
        let a = args(&launch);
        let idx = a.iter().position(|x| *x == "--autocompact").unwrap();
        assert_eq!(a[idx + 1], "150000");
    }
    for launch in [
        claude.launch(LaunchRequest { ..worker }).unwrap(),
        claude.resume(LaunchRequest { ..worker }, &conv).unwrap(),
    ] {
        assert!(!args(&launch).contains(&"--autocompact"));
    }

    // Codex: -c model_auto_compact_token_limit=150000 alongside effort on fresh + resume.
    let codex = Codex::default();
    let orch_codex = LaunchRequest {
        effort: Some(Effort::High),
        ..orch
    };
    let worker_codex = LaunchRequest {
        effort: Some(Effort::High),
        ..worker
    };
    assert_eq!(
        args(&codex.launch(orch_codex).unwrap()),
        [
            "--no-daemon",
            "--model",
            "m",
            "-c",
            "model_reasoning_effort=\"high\"",
            "-c",
            "model_auto_compact_token_limit=150000",
            "--",
            "go"
        ]
    );
    assert_eq!(
        args(
            &codex
                .resume(
                    LaunchRequest {
                        effort: Some(Effort::High),
                        ..orch
                    },
                    &conv
                )
                .unwrap()
        ),
        [
            "--no-daemon",
            "resume",
            "--model",
            "m",
            "-c",
            "model_reasoning_effort=\"high\"",
            "-c",
            "model_auto_compact_token_limit=150000",
            "c1",
            "--",
            "go"
        ]
    );
    for launch in [
        codex.launch(worker_codex).unwrap(),
        codex
            .resume(
                LaunchRequest {
                    effort: Some(Effort::High),
                    ..worker
                },
                &conv,
            )
            .unwrap(),
    ] {
        assert!(
            !args(&launch)
                .iter()
                .any(|x| x.contains("model_auto_compact_token_limit"))
        );
    }

    // agy: env AGY_CLI_AUTO_COMPACT_OVERRIDE=150000 for orchestrators; env_remove otherwise.
    let agy = Agy::default();
    for launch in [
        agy.launch(LaunchRequest { ..orch }).unwrap(),
        agy.resume(LaunchRequest { ..orch }, &conv).unwrap(),
    ] {
        assert_eq!(
            launch
                .env
                .get(std::ffi::OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE"))
                .and_then(|v| v.to_str()),
            Some("150000")
        );
        assert!(
            !launch
                .env_remove
                .contains(std::ffi::OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE"))
        );
    }
    for launch in [
        agy.launch(LaunchRequest { ..worker }).unwrap(),
        agy.resume(LaunchRequest { ..worker }, &conv).unwrap(),
    ] {
        assert!(
            !launch
                .env
                .contains_key(std::ffi::OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE"))
        );
        assert!(
            launch
                .env_remove
                .contains(std::ffi::OsStr::new("AGY_CLI_AUTO_COMPACT_OVERRIDE"))
        );
    }

    // Pi: env ONO_AUTO_COMPACT_TOKENS=150000 for orchestrators; env_remove otherwise.
    let pi = Pi::default();
    for launch in [
        pi.launch(LaunchRequest { ..orch }).unwrap(),
        pi.resume(LaunchRequest { ..orch }, &conv).unwrap(),
    ] {
        assert_eq!(
            launch
                .env
                .get(std::ffi::OsStr::new("ONO_AUTO_COMPACT_TOKENS"))
                .and_then(|v| v.to_str()),
            Some("150000")
        );
        assert!(
            !launch
                .env_remove
                .contains(std::ffi::OsStr::new("ONO_AUTO_COMPACT_TOKENS"))
        );
    }
    for launch in [
        pi.launch(LaunchRequest { ..worker }).unwrap(),
        pi.resume(LaunchRequest { ..worker }, &conv).unwrap(),
    ] {
        assert!(
            !launch
                .env
                .contains_key(std::ffi::OsStr::new("ONO_AUTO_COMPACT_TOKENS"))
        );
        assert!(
            launch
                .env_remove
                .contains(std::ffi::OsStr::new("ONO_AUTO_COMPACT_TOKENS"))
        );
    }
}

#[test]
fn agy_adds_git_common_dir_for_linked_worktrees_only() {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "ono-agy-add-dir-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let repo = root.join("repo");
    let common_git = repo.join(".git");
    let abs_wt_gitdir = common_git.join("worktrees/abs-wt");
    let abs_wt = root.join("worktrees/abs-wt");
    let rel_wt_gitdir = common_git.join("worktrees/rel-wt");
    let rel_wt = root.join("worktrees/rel-wt");
    let crafted_target = root.join("secret");
    let crafted_no_common = root.join("crafted-no-common");
    let missing_back_gitdir = common_git.join("worktrees/missing-back");
    let missing_back = root.join("worktrees/missing-back");
    let mismatched_back_gitdir = common_git.join("worktrees/mismatched-back");
    let mismatched_back = root.join("worktrees/mismatched-back");
    let forged_gitdir = root.join("forged-worktrees/forged");
    let forged = root.join("worktrees/forged");
    let non_git = root.join("plain");
    let bad_prefix = root.join("bad-prefix");
    let missing_target = root.join("missing-target");
    let bad_commondir = root.join("bad-commondir");
    let bad_commondir_gitdir = root.join("bad-commondir-gitdir");

    for dir in [
        &abs_wt_gitdir,
        &abs_wt,
        &rel_wt_gitdir,
        &rel_wt,
        &crafted_target,
        &crafted_no_common,
        &missing_back_gitdir,
        &missing_back,
        &mismatched_back_gitdir,
        &mismatched_back,
        &forged_gitdir,
        &forged,
        &non_git,
        &bad_prefix,
        &missing_target,
        &bad_commondir,
        &bad_commondir_gitdir,
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    let common_git = fs::canonicalize(&common_git).unwrap();
    let abs_wt = fs::canonicalize(&abs_wt).unwrap();
    let crafted_target = fs::canonicalize(&crafted_target).unwrap();

    // Linked worktree with absolute gitdir, absolute commondir, and gitdir back-pointer.
    fs::write(
        abs_wt.join(".git"),
        format!("gitdir: {}\n", abs_wt_gitdir.display()),
    )
    .unwrap();
    fs::write(
        abs_wt_gitdir.join("commondir"),
        format!("{}\n", common_git.display()),
    )
    .unwrap();
    fs::write(
        abs_wt_gitdir.join("gitdir"),
        format!("{}\n", abs_wt.join(".git").display()),
    )
    .unwrap();

    // Linked worktree with relative gitdir, relative commondir, and gitdir back-pointer.
    fs::write(
        rel_wt.join(".git"),
        "gitdir: ../../repo/.git/worktrees/rel-wt\n",
    )
    .unwrap();
    fs::write(rel_wt_gitdir.join("commondir"), "../..\n").unwrap();
    fs::write(
        rel_wt_gitdir.join("gitdir"),
        "../../../../worktrees/rel-wt/.git\n",
    )
    .unwrap();

    // Security regressions: crafted or unregistered .git files must never emit --add-dir.
    // 1. Points at an arbitrary directory with no commondir or gitdir back-pointer.
    fs::write(
        crafted_no_common.join(".git"),
        format!("gitdir: {}\n", crafted_target.display()),
    )
    .unwrap();
    // 2. Valid commondir under worktrees/, but missing gitdir back-pointer.
    fs::write(
        missing_back.join(".git"),
        format!("gitdir: {}\n", missing_back_gitdir.display()),
    )
    .unwrap();
    fs::write(
        missing_back_gitdir.join("commondir"),
        format!("{}\n", common_git.display()),
    )
    .unwrap();
    // 3. Valid commondir under worktrees/, but gitdir back-pointer targets another worktree.
    fs::write(
        mismatched_back.join(".git"),
        format!("gitdir: {}\n", mismatched_back_gitdir.display()),
    )
    .unwrap();
    fs::write(
        mismatched_back_gitdir.join("commondir"),
        format!("{}\n", common_git.display()),
    )
    .unwrap();
    fs::write(
        mismatched_back_gitdir.join("gitdir"),
        format!("{}\n", abs_wt.join(".git").display()),
    )
    .unwrap();
    // 4. Both commondir and gitdir back-pointer exist, but registration is outside <common>/worktrees.
    fs::write(
        forged.join(".git"),
        format!("gitdir: {}\n", forged_gitdir.display()),
    )
    .unwrap();
    fs::write(
        forged_gitdir.join("commondir"),
        format!("{}\n", common_git.display()),
    )
    .unwrap();
    fs::write(
        forged_gitdir.join("gitdir"),
        format!("{}\n", forged.join(".git").display()),
    )
    .unwrap();

    // Malformed .git files fail safe.
    fs::write(bad_prefix.join(".git"), "not a gitdir pointer\n").unwrap();
    fs::write(
        missing_target.join(".git"),
        format!("gitdir: {}\n", root.join("does-not-exist").display()),
    )
    .unwrap();
    fs::write(
        bad_commondir.join(".git"),
        format!("gitdir: {}\n", bad_commondir_gitdir.display()),
    )
    .unwrap();
    fs::write(
        bad_commondir_gitdir.join("commondir"),
        format!("{}\n", root.join("missing-common").display()),
    )
    .unwrap();

    let adapter = Agy::default();
    let conv = conversation();
    let check = |cwd: &Path, expected_add_dir: Option<&Path>| {
        let req = || LaunchRequest {
            cwd,
            prompt: Some("hi"),
            model: Some("m"),
            effort: None,
            conversation_id: None,
            config_dir: Path::new("/config"),
            autocompact_tokens: None,
            reporter: None,
        };
        for launch in [
            adapter.launch(req()).unwrap(),
            adapter.resume(req(), &conv).unwrap(),
        ] {
            let argv: Vec<&std::ffi::OsStr> =
                launch.args.iter().map(|arg| arg.as_os_str()).collect();
            let pos = argv.iter().position(|arg| *arg == "--add-dir");
            match expected_add_dir {
                Some(dir) => {
                    let idx = pos.unwrap_or_else(|| {
                        panic!("expected --add-dir for {}, got {argv:?}", cwd.display())
                    });
                    assert_eq!(argv[idx + 1], dir.as_os_str());
                }
                None => assert_eq!(
                    pos,
                    None,
                    "unexpected --add-dir for {}, got {argv:?}",
                    cwd.display()
                ),
            }
        }
    };

    check(&abs_wt, Some(&common_git));
    check(&rel_wt, Some(&common_git));
    check(&crafted_no_common, None);
    check(&missing_back, None);
    check(&mismatched_back, None);
    check(&forged, None);
    check(&repo, None);
    check(&non_git, None);
    check(&bad_prefix, None);
    check(&missing_target, None);
    check(&bad_commondir, None);

    let _ = fs::remove_dir_all(&root);
}

/// Without the permission it would ask a person. `--mcp-config` takes all that follows it up
/// to the next flag, so the prompt may not be next to it.
#[test]
fn claude_gets_the_tool_for_reports_with_its_permission_at_a_start_and_a_resume() {
    let claude = Claude::default();
    let with = |prompt| LaunchRequest {
        reporter: Some("/a \"b\"/ono"),
        ..request(prompt)
    };
    for prompt in [Some("go"), None] {
        for launch in [
            claude.launch(with(prompt)).unwrap(),
            claude.resume(with(prompt), &conversation()).unwrap(),
        ] {
            let args = args(&launch);
            let at = args.iter().position(|arg| *arg == "--mcp-config").unwrap();
            let json = |at: usize| serde_json::from_str::<serde_json::Value>(args[at]).unwrap();
            assert_eq!(
                json(at + 1),
                serde_json::json!({"mcpServers": {
                    "ono_handoff": {"command": "/a \"b\"/ono", "args": ["mcp", "handoff"]},
                    "ono_report": {
                    "command": "/a \"b\"/ono", "args": ["mcp", "report"],
                }}})
            );
            assert_eq!(args[at + 2], "--settings");
            assert_eq!(
                {
                    let mut settings = json(at + 3);
                    let hooks = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
                    let handoff = hooks.pop().unwrap();
                    assert_eq!(handoff["hooks"][0]["command"], "/a \"b\"/ono");
                    assert_eq!(
                        handoff["hooks"][0]["args"],
                        serde_json::json!(["hook", "--harness", "claude", "--event", "PreToolUse"])
                    );
                    assert!(handoff["matcher"].as_str().unwrap().contains("record"));
                    settings
                },
                serde_json::json!({
                    "permissions": {"allow": ["mcp__ono_report__report_status"]},
                    "hooks": {"PreToolUse": [{
                        "matcher": "mcp__ono_report__report_status",
                        "hooks": [{
                            "type": "command",
                            "command": "/a \"b\"/ono",
                            "args": ["mcp", "report", "--check-caller"],
                            "timeout": 10,
                            "onFailure": "block",
                        }],
                    }]},
                })
            );
            let rest: &[&str] = prompt.map_or(&[], |_| &["--", "go"]);
            assert_eq!(&args[at + 4..], rest);
        }
    }
}

/// Its server hears the same from both, and `done` of a subagent would count as the worker's.
#[test]
fn only_the_main_agent_of_claude_may_report() {
    let check = |payload: serde_json::Value| {
        ono_harnesses::report::check_caller(payload.to_string().as_bytes())
    };
    let call = |more: serde_json::Value| {
        let mut call = serde_json::json!({
            "hook_event_name": "PreToolUse", "session_id": "s", "tool_use_id": "t",
            "tool_name": "mcp__ono_report__report_status",
            "tool_input": {"state": "done", "summary": "\"agent_id\": \"a\""},
        });
        let all = call.as_object_mut().unwrap();
        all.extend(more.as_object().unwrap().clone());
        check(call)
    };
    assert_eq!(call(serde_json::json!({})), Ok(None));
    // A main agent can be started as one of the person's agents.
    assert_eq!(call(serde_json::json!({"agent_type": "worker"})), Ok(None));
    let refused = call(serde_json::json!({"agent_type": "Explore", "agent_id": "a1"}));
    let refused: serde_json::Value = serde_json::from_str(&refused.unwrap().unwrap()).unwrap();
    let answer = &refused["hookSpecificOutput"];
    assert_eq!(answer["hookEventName"], "PreToolUse");
    assert_eq!(answer["permissionDecision"], "deny");
    // Whatever cannot be judged is an error, which blocks the call.
    call(serde_json::json!({"agent_id": 1})).unwrap_err();
    call(serde_json::json!({"tool_name": "Bash"})).unwrap_err();
    check(serde_json::json!({})).unwrap_err();
    ono_harnesses::report::check_caller(b"").unwrap_err();
}

/// `agy` has it in its own files. Its flag would replace the person's rules.
#[test]
fn agy_and_pi_launch_unchanged_and_codex_gets_only_handoff() {
    fn compare(adapter: &impl HarnessAdapter<Error = HarnessError>) {
        let with = LaunchRequest {
            reporter: Some("/bin/ono"),
            ..request(Some("go"))
        };
        assert_eq!(
            args(&adapter.launch(with).unwrap()),
            args(&adapter.launch(request(Some("go"))).unwrap())
        );
    }
    let codex = Codex::default()
        .launch(LaunchRequest {
            reporter: Some("/bin/ono"),
            ..request(Some("go"))
        })
        .unwrap();
    assert_eq!(
        args(&codex),
        [
            "--no-daemon",
            "-c",
            r#"mcp_servers.ono_handoff={command="/bin/ono",args=["mcp","handoff"],env_vars=["ONO_SOCKET"]}"#,
            "--model",
            "m",
            "--",
            "go"
        ]
    );
    compare(&Agy::default());
    compare(&Pi::default());
}
