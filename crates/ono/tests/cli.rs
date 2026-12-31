//! What `ono` does without a daemon.
#[allow(dead_code)]
#[path = "../src/admin.rs"]
mod admin;

use onod::{
    config::HistoryExport,
    ipc::Request,
    worker::link::{HostName, Link, Token, WorkerUrl},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

fn ono(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ono"))
        .args(args)
        .env("ONO_STATE", "/nonexistent/ono")
        .env_remove("ONO_SOCKET")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

struct TempEnv {
    root: PathBuf,
    home: PathBuf,
    state: PathBuf,
}

impl TempEnv {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "ono-cli-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let home = root.join("home");
        let state = root.join("state");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&state).unwrap();
        Self { root, home, state }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ono"))
            .args(args)
            .env("HOME", &self.home)
            .env("ONO_STATE", &self.state)
            .env_remove("ONO_SOCKET")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Ask for the approval command without running it.
    fn link(&self) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ono"))
            .args(["link", "--worker", "https://ono.test", "--host", "mac"])
            .arg("--no-sudo")
            .env("HOME", &self.home)
            .env("ONO_STATE", &self.state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let token = "t".repeat(43);
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(token.as_bytes()).unwrap();
        drop(stdin);
        child.wait_with_output().unwrap()
    }

    fn config(&self) -> PathBuf {
        self.state.join("config.json")
    }

    fn default_rex_socket(&self) -> PathBuf {
        let default = if cfg!(target_vendor = "apple") {
            "Library/Application Support/rex/server.sock"
        } else {
            ".local/state/rex/server.sock"
        };
        self.home.join(default)
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_hook_without_onod_stays_silent_and_only_pi_is_told() {
    for (harness, code) in [("claude", 0), ("codex", 0), ("agy", 0), ("pi", 1)] {
        let output = ono(&["hook", "--harness", harness, "--event", "SessionStart"]);
        assert_eq!(output.status.code(), Some(code), "{harness}");
        assert_eq!(
            (output.stdout, output.stderr),
            (vec![], vec![]),
            "{harness}"
        );
    }
    assert!(ono(&["hook", "--help"]).status.success());
}

/// onod gets to it only after that, and has to know that the agent went on.
#[test]
fn a_hook_that_waits_no_longer_says_so() {
    // A socket's path must be short.
    let socket = PathBuf::from(format!("/tmp/ono-hook-{}.sock", std::process::id()));
    let listener = UnixListener::bind(&socket).unwrap();
    let hook = Command::new(env!("CARGO_BIN_EXE_ono"))
        .args(["hook", "--harness", "claude", "--event", "Stop"])
        .env("ONO_SOCKET", &socket)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (stream, _) = listener.accept().unwrap();
    fs::remove_file(&socket).unwrap();
    let mut said = BufReader::new(&stream);
    let mut request = String::new();
    said.read_line(&mut request).unwrap();
    let request: Request = serde_json::from_str(&request).unwrap();
    assert!(matches!(request, Request::Hook { .. }), "{request:?}");
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success() && output.stdout.is_empty());
    let mut last = String::new();
    said.read_to_string(&mut last).unwrap();
    assert_eq!(last, "{\"type\":\"gave_up\"}\n", "it left without a word");
}

#[test]
fn commands_that_need_onod_say_that_it_is_missing() {
    for args in [
        &["ls"][..],
        &["watch"],
        &["open", "some-session"],
        &["settle", "some-session", "--no-tab"],
        &["settle", "some-session", "--read"],
        &["settle", "some-session", "--retry", "--attempt", "a"],
        &["settle", "some-session", "--release", "--no-sudo"],
    ] {
        let output = ono(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("onod does not answer"), "{args:?}: {error}");
    }
}

#[test]
fn a_settle_needs_one_session_and_one_decision() {
    for args in [
        &["settle"][..],
        &["settle", "s"],
        &["settle", "--read"],
        &["settle", "s", "t", "--read"],
        &["settle", "s", "--read", "--release"],
        &["settle", "s", "--read", "--no-tab"],
        &["settle", "s", "--no-tab", "--attempt", "a"],
        &["settle", "s", "--no-tab", "--no-sudo"],
        &["settle", "s", "--attempt", "a"],
    ] {
        let output = ono(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.starts_with("usage: ono settle"), "{args:?}: {error}");
    }
    // Nothing skips the password, and nothing discards a prompt.
    for (args, unknown) in [
        (&["settle", "s", "--read", "--yes"][..], "--yes"),
        (&["settle", "s", "--drop"], "--drop"),
    ] {
        let output = ono(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(&format!("unknown option {unknown}")),
            "{error}"
        );
    }
}

/// None of these gets as far as the password, or to the files of this machine.
#[test]
fn a_passkey_that_was_not_copied_whole_is_refused() {
    let env = TempEnv::new();
    for (args, expected) in [
        (&["laptop", "47800:ES256:abc"][..], "Copy the whole line"),
        (&["laptop", "47800:ES256:YWJj:YWJj"], "Copy the whole line"),
        (&["lap top", "47800:ES256:YWJj:YWJj"], "a name is up to 64"),
        (&["laptop"], "usage: ono local allow NAME PASSKEY"),
    ] {
        let output = env.run(&[&["local", "allow"], args].concat());
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(expected), "{args:?}: {error}");
    }
    assert!(!env.state.join("local").exists());
}

#[test]
fn the_default_rex_server_is_refused() {
    let home = std::env::home_dir().unwrap();
    let default = if cfg!(target_vendor = "apple") {
        "Library/Application Support/rex/server.sock"
    } else {
        ".local/state/rex/server.sock"
    };
    let socket = format!("unix://{}", home.join(Path::new(default)).display());
    let output = ono(&["daemon", "run", "--rex", &socket]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("default Rex server"), "{error}");
}

#[test]
fn remembered_default_rex_without_opt_in_is_refused() {
    let env = TempEnv::new();
    let socket = env.default_rex_socket();
    let config = serde_json::json!({ "rex": socket });
    fs::write(
        env.state.join("config.json"),
        serde_json::to_vec_pretty(&config).unwrap(),
    )
    .unwrap();

    let output = env.run(&["daemon", "run"]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("default Rex server"), "{error}");
}

#[test]
fn conflicting_default_flags_are_refused() {
    let env = TempEnv::new();

    let output = env.run(&[
        "daemon",
        "run",
        "--default-rex",
        "--rex",
        "/tmp/custom.sock",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("not both"), "{error}");

    let output = env.run(&[
        "hooks",
        "install",
        "--harness",
        "claude",
        "--default",
        "--config-dir",
        "/tmp/claude",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("not both"), "{error}");
}

#[test]
fn rejected_daemon_command_leaves_config_unchanged() {
    let env = TempEnv::new();
    let config_path = env.state.join("config.json");

    for args in [
        &["daemon", "run", "--default-rex", "--bogus"][..],
        &["daemon", "run", "--rex", "/tmp/custom.sock", "--bogus"],
    ] {
        let output = env.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(
            !config_path.exists(),
            "rejected command {args:?} should not create config.json"
        );
    }
}

#[test]
fn hooks_say_how_to_recover_when_saving_the_config_fails() {
    let env = TempEnv::new();
    let lock = fs::File::create(env.state.join("config.json.lock")).unwrap();
    for args in [
        &["hooks", "install", "--harness", "claude", "--default"][..],
        &["hooks", "remove", "--harness", "claude"],
    ] {
        lock.lock().unwrap();
        let failed = env.run(args);
        lock.unlock().unwrap();
        assert!(!failed.status.success());
        let error = String::from_utf8(failed.stderr).unwrap();
        assert!(error.contains("run the same command again"), "{error}");
        let recovered = env.run(args);
        assert!(recovered.status.success(), "{recovered:?}");
        let config = onod::config::Config::load(&env.state).unwrap();
        assert_eq!(
            config.harnesses.contains_key("claude"),
            args[1] == "install"
        );
    }
}

#[test]
fn hooks_install_default_and_remove_round_trip() {
    let env = TempEnv::new();

    let install = env.run(&["hooks", "install", "--harness", "claude", "--default"]);
    assert!(
        install.status.success(),
        "install failed: {}",
        String::from_utf8_lossy(&install.stderr)
    );
    assert!(env.home.join(".claude/settings.json").exists());

    let remove = env.run(&["hooks", "remove", "--harness", "claude"]);
    assert!(
        remove.status.success(),
        "remove failed: {}",
        String::from_utf8_lossy(&remove.stderr)
    );
}

/// There will be a server for each job, so none is meant without its name.
#[test]
fn mcp_wants_the_name_of_a_server_that_there_is() {
    let env = TempEnv::new();
    for args in [
        &["mcp"][..],
        &["mcp", "ono_report"],
        &["mcp", "--check-caller"],
    ] {
        let output = env.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("usage: ono mcp report"), "{error}");
    }
}

/// An `agy` without them would stop at a question when it is done.
#[test]
fn hooks_status_says_whether_agy_can_report() {
    let env = TempEnv::new();
    let agys = env.home.join("agys");
    let hooks = ["--harness", "agy", "--config-dir", agys.to_str().unwrap()];
    let install = || {
        let install = env.run(&[&["hooks", "install"][..], &hooks].concat());
        assert!(install.status.success(), "{install:?}");
    };
    let status = |expected: &str| {
        let status = env.run(&["hooks", "status"]);
        let said = String::from_utf8(status.stdout).unwrap();
        assert!(said.contains(expected), "{said}");
        status.status.success()
    };
    let settings = agys.join(".gemini/antigravity-cli/settings.json");
    let allowed = || {
        let text = fs::read_to_string(&settings).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["permissions"]["allow"].clone()
    };

    install();
    assert!(status("agy: can report"));
    fs::write(
        &settings,
        json!({"permissions": {"allow": ["command(ls)"]}}).to_string(),
    )
    .unwrap();
    assert!(!status("agy: cannot report how a turn went, since `mcp("));
    install();
    assert!(status("agy: can report"));
    assert_eq!(
        allowed(),
        json!(["command(ls)", "mcp(ono_report/report_status)"])
    );

    let remove = env.run(&["hooks", "remove", "--harness", "agy"]);
    assert!(remove.status.success(), "{remove:?}");
    assert_eq!(allowed(), json!(["command(ls)"]));
}

#[test]
fn a_no_to_a_reader_of_transcripts_outlives_each_command_that_writes_the_config() {
    for (said, viewer, mcp) in [
        (json!({"viewer": false, "mcp": false}), false, false),
        (json!({"mcp": false}), true, false),
        (json!({"viewer": false}), false, true),
    ] {
        let env = TempEnv::new();
        fs::write(env.config(), json!({ "history": said }).to_string()).unwrap();
        let home = env.home.to_str().unwrap();
        let check = |after: &str| {
            let text = fs::read_to_string(env.config()).unwrap();
            let config: Value = serde_json::from_str(&text).unwrap();
            let expected = json!({"viewer": viewer, "mcp": mcp});
            assert_eq!(config["history"], expected, "{said} after {after}");
            let export = HistoryExport::load(&env.state);
            assert_eq!(export, HistoryExport { viewer, mcp }, "{said}");
        };
        for command in [
            &["hooks", "install", "--harness", "claude", "--default"][..],
            &["trust", "add", home],
            &["trust", "remove", home],
            &["hooks", "remove", "--harness", "claude"],
        ] {
            let output = env.run(command);
            assert!(output.status.success(), "{command:?}: {output:?}");
            check(&command.join(" "));
        }
    }
}

// CI may grant passwordless sudo. Exercise both policies deterministically in link.rs.
#[test]
fn link_only_prints_the_approval_where_sudo_asks_for_a_password() {
    let env = TempEnv::new();
    let output = env.link();
    let asks = admin::sudo_asks().unwrap();
    assert_eq!(output.status.success(), asks, "{output:?}");
    if asks {
        let said = String::from_utf8(output.stdout).unwrap();
        assert!(said.contains("sudo -k /bin/sh"), "{said}");
        assert!(!said.contains(&"t".repeat(43)));
        assert!(Link::load(&env.state).unwrap().is_some());
    } else {
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("asks for no password"), "{error}");
        assert!(output.stdout.is_empty());
        assert_eq!(Link::load(&env.state).unwrap(), None);
        assert!(!env.config().exists());
    }
}

/// What `ono doctor` says of this state, a line each. It fails here for want of onod.
fn doctor(env: &TempEnv) -> String {
    let output = env.run(&["doctor"]);
    assert!(!output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn doctor_flags_a_harness_with_hooks_and_no_ono_mcp_server() {
    let env = TempEnv::new();
    let config_dirs = [
        ("claude", env.home.join(".claude")),
        ("codex", env.home.join(".codex")),
        ("agy", env.home.clone()),
        ("pi", env.home.clone()),
    ];
    let harnesses: serde_json::Map<String, Value> = config_dirs
        .iter()
        .map(|(name, dir)| {
            let hooks = env.home.join(format!("{name}-hooks"));
            (
                (*name).to_owned(),
                json!({ "config_dir": dir, "hooks": hooks }),
            )
        })
        .collect();
    let configure = || {
        let config = json!({ "harnesses": harnesses });
        fs::write(env.config(), config.to_string()).unwrap();
    };
    configure();
    // Without a worker there is nothing for an agent to reach.
    let output = doctor(&env);
    assert!(!output.contains("MCP"), "{output}");

    Link {
        worker: WorkerUrl::try_from("https://ono.test".to_owned()).unwrap(),
        host: HostName::try_from("mac".to_owned()).unwrap(),
        token: Token::try_from("t".repeat(43)).unwrap(),
    }
    .save(&env.state)
    .unwrap();
    configure();
    let output = doctor(&env);
    for (name, _) in &config_dirs {
        let line = format!("FAIL {name}: has no ono MCP server");
        assert!(output.contains(&line), "{output}");
    }

    let server = json!({ "mcpServers": { "ono": { "url": "https://ono.test/mcp" } } }).to_string();
    let files = [
        (".claude.json", server.clone()),
        (
            ".codex/config.toml",
            "[mcp_servers.ono]\nurl = \"https://ono.test/mcp\"\n".to_owned(),
        ),
        (".gemini/config/mcp_config.json", server.clone()),
        (".pi/agent/mcp.json", server),
    ];
    for (file, text) in &files {
        let file = env.home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let output = doctor(&env);
    for (name, _) in &config_dirs {
        let line = format!("ok   {name}: has ono's MCP server");
        assert!(output.contains(&line), "{output}");
    }
    // It only reads.
    for (file, text) in &files {
        assert_eq!(&fs::read_to_string(env.home.join(file)).unwrap(), text);
    }

    let codex = env.home.join(".codex/config.toml");
    let elsewhere = r#"mcp_servers.ono = { url = "https://old.test/mcp", env = { EXAMPLE = "https://ono.test/mcp" } }"#;
    fs::write(&codex, elsewhere).unwrap();
    let output = doctor(&env);
    assert!(
        output.contains("FAIL codex: the MCP server `ono` in"),
        "{output}"
    );
    let here = r#"mcp_servers = { ono = { args = ["a\"b", "https://ono.test/mcp"] } }"#;
    fs::write(&codex, here).unwrap();
    let output = doctor(&env);
    assert!(
        output.contains("ok   codex: has ono's MCP server"),
        "{output}"
    );
    assert_eq!(fs::read_to_string(codex).unwrap(), here);
}

#[test]
fn doctor_says_who_may_read_transcripts_and_takes_no_for_an_answer() {
    let env = TempEnv::new();
    for (history, viewer, mcp) in [
        (json!({}), "on", "on"),
        (json!({ "mcp": false }), "on", "off"),
        (json!({ "viewer": false }), "off", "on"),
        (json!({ "viewer": false, "mcp": false }), "off", "off"),
    ] {
        let config = json!({ "harnesses": {}, "history": history }).to_string();
        fs::write(env.config(), &config).unwrap();
        let output = doctor(&env);
        for (reader, word) in [("viewer", viewer), ("mcp", mcp)] {
            let line = format!("ok   transcripts for {reader}: {word}\n");
            assert!(output.contains(&line), "{history}: {output}");
        }
        assert_eq!(fs::read_to_string(env.config()).unwrap(), config);
    }
}
