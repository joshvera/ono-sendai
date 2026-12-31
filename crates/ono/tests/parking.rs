//! A tab of a finished worker that is closed and later resumed (RFD 0014, sections 4 and 13),
//! with a real Claude Code, Rex and onod. Needs what `first_idle.rs` needs. Nothing asks for
//! a park yet, so the test does, in the place of the worker.
//!
//!     cargo test -p ono --test parking -- --ignored
#![cfg(unix)]
mod support;

use ono_harnesses::event::{Effort, Harness, HostReport, HostResult, Role};
use onod::{
    delivery::Session,
    engine::{Action, HostCommand},
    ipc::{OpenTab, Placement},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path, thread, time::Duration};
use support::{App, Rig, until};

const NO_ENTRY: &str = "a wakeup or a cron can be set: no stop of its last turn says that none is";
/// In the middle between the two looks, which are a second apart.
const BETWEEN_THE_LOOKS: Duration = Duration::from_millis(500);

/// For so long after a prompt onod does not take a tab for one at rest.
const AFTER_A_PROMPT: Duration = Duration::from_secs(5);

/// Claude Code asks nobody about what these tests have it do.
fn rig() -> Rig {
    let rig = Rig::start(Harness::Claude);
    // `ono link` notes it, and without it no resume could start an agent.
    let path = std::env::var("PATH").unwrap();
    change(&rig.settings().state.join("config.json"), |config| {
        config["path"] = json!(path);
    });
    settings(&rig, |settings| {
        settings["permissions"] = json!({
            "defaultMode": "default", "disableAutoMode": "disable",
            "allow": ["Bash(sleep:*)", "Agent", "ToolSearch", "CronCreate", "ScheduleWakeup"],
        });
    });
    rig
}

fn settings(rig: &Rig, to: impl FnOnce(&mut Value)) {
    change(&rig.config().join("settings.json"), to);
}
fn change(file: &Path, to: impl FnOnce(&mut Value)) {
    let mut value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    to(&mut value);
    fs::write(file, value.to_string()).unwrap();
}

fn tab() -> (Rig, String) {
    let rig = rig();
    let id = rig.open();
    rig.until_ready(&id);
    (rig, id)
}

fn command(rig: &Rig, session: &str, action: Action) -> HostResult {
    let command = HostCommand {
        request: format!("r-{session}"),
        session: session.into(),
        action,
    };
    let HostReport::HostResult { result, .. } = rig.command_from_worker(&command) else {
        panic!("no result");
    };
    result
}

/// As the worker asks for it once it has heard of everything until now.
fn park(rig: &Rig, id: &str) -> HostResult {
    let after = rig.session(id, Session::sequence);
    command(rig, id, Action::Park { after })
}

fn refusal(rig: &Rig, id: &str) -> String {
    match park(rig, id) {
        HostResult::Failed { reason } => {
            assert!(!rig.session(id, Session::ended));
            reason
        }
        HostResult::Ok => panic!("it was closed\n{}", rig.explain(id)),
    }
}

fn until_ended(rig: &Rig, id: &str) {
    rig.wait(id, "the end", || {
        rig.session(id, Session::ended).then_some(())
    });
}

fn until_rested(rig: &Rig, id: &str) {
    rig.wait(id, "rest", || {
        let is_done = rig.status(id) == "done";
        rig.session(id, |s| is_done && s.gate_open() && s.turn().is_none())
            .then_some(())
    });
    thread::sleep(AFTER_A_PROMPT);
}

fn ask(rig: &Rig, id: &str, prompt: &str) {
    rig.say(id, prompt);
    rig.wait(id, "the model to be asked", || {
        rig.received(prompt).then_some(())
    });
    until_rested(rig, id);
}

fn find(tools: &str) -> Value {
    json!({"name": "ToolSearch", "arguments": {
        "query": format!("select:{tools}"), "max_results": 5,
    }})
}
fn cron(durable: bool) -> Value {
    json!({"name": "CronCreate", "arguments": {
        "cron": "7 3 * * *", "prompt": "Later.", "recurring": true, "durable": durable,
    }})
}
fn wakeup() -> Value {
    json!({"name": "ScheduleWakeup", "arguments": {
        "delaySeconds": 3000, "reason": "a test", "prompt": "Later.", "noop": false,
    }})
}

fn opening(rig: &Rig, resumed_from: Option<&str>) -> OpenTab {
    OpenTab {
        harness: Harness::Claude,
        cwd: rig.file(""),
        config_dir: rig.config(),
        placement: Placement::Group("workers".into()),
        prompt: None,
        model: Some("claude-opus-5-6".into()),
        effort: Some(Effort::Low),
        resumed_from: resumed_from.map(Into::into),
        label: Some("worker".into()),
        role: Some(Role::Worker),
        program: None,
        env: BTreeMap::new(),
    }
}

fn open(rig: &Rig, id: &str, resumed_from: Option<&str>) -> HostResult {
    let tab = Box::new(opening(rig, resumed_from));
    command(rig, id, Action::Open(tab))
}

fn conversation(rig: &Rig, id: &str) -> String {
    rig.session(id, |s| s.conversation().unwrap().id.clone())
}

/// What the model is told besides the conversation.
fn told(rig: &Rig, prompt: &str) -> (Value, Value) {
    let request: Value = serde_json::from_str(&rig.request_of(prompt)).unwrap();
    let effort = request["output_config"]["effort"].clone();
    (request["model"].clone(), effort)
}

#[test]
#[ignore = "needs rex, node and claude"]
fn a_finished_worker_is_parked_and_resumed_as_it_was() {
    let rig = rig();
    assert_eq!(open(&rig, "one", None), HostResult::Ok);
    rig.until_ready("one");
    let role = rig.assign("one", 1);
    ask(&rig, "one", "The first prompt.");
    let first = told(&rig, "The first prompt.");
    assert_eq!(first, (json!("claude-opus-5-6"), json!("low")));
    assert_eq!(rig.in_request_of("The first prompt.", &role), 1);

    assert_eq!(park(&rig, "one"), HostResult::Ok, "{}", rig.explain("one"));
    until_ended(&rig, "one");
    assert_eq!(open(&rig, "two", Some("one")), HostResult::Ok);
    rig.until_ready("two");
    let role = rig.assign("two", 1);
    ask(&rig, "two", "The second prompt.");

    assert_eq!(conversation(&rig, "two"), conversation(&rig, "one"));
    assert_eq!(told(&rig, "The second prompt."), first);
    assert_eq!(rig.in_request_of("The second prompt.", &role), 1);
    assert_eq!(
        rig.in_request_of("The second prompt.", "The first prompt."),
        1
    );
    // The resumed tab can be parked like the first.
    assert_eq!(park(&rig, "two"), HostResult::Ok, "{}", rig.explain("two"));
}

/// The answer to the close came, and then onod was started again before the ten seconds
/// after which it believes that the tab is gone. Then it waits for as long as for any tab
/// that it cannot find.
#[test]
#[ignore = "takes two minutes, and needs rex, node and claude"]
fn a_restart_between_the_close_and_the_end_loses_nothing() {
    let (mut rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    assert_eq!(park(&rig, &id), HostResult::Ok, "{}", rig.explain(&id));
    assert!(!rig.session(&id, Session::ended));
    rig.stop_daemon();
    rig.start_daemon();
    // The worker has not heard the answer and asks again.
    assert_eq!(park(&rig, &id), HostResult::Ok, "{}", rig.explain(&id));
    until_ended(&rig, &id);
    assert_eq!(open(&rig, "two", Some(&id)), HostResult::Ok);
    rig.until_ready("two");
    ask(&rig, "two", "The next prompt.");
    assert_eq!(rig.in_request_of("The next prompt.", "The only prompt."), 1);
}

/// `ono-otp` can have been told to resume it while a person has done so by hand.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_parked_conversation_that_a_person_has_open_is_not_opened_twice() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    assert_eq!(park(&rig, &id), HostResult::Ok, "{}", rig.explain(&id));
    until_ended(&rig, &id);
    let by_hand = rig.shell();
    let own = rig.start_in(&by_hand, &format!("--resume {}", conversation(&rig, &id)));
    rig.until_ready(&own);
    let HostResult::Failed { reason } = open(&rig, "two", Some(&id)) else {
        panic!("it is open twice");
    };
    assert!(
        reason.starts_with("its conversation is open in another Claude Code (pid "),
        "{reason}"
    );
    rig.signal_agent(&own, "-HUP");
    until_ended(&rig, &own);
    assert_eq!(open(&rig, "three", Some(&id)), HostResult::Ok);
}

/// Something happens to the tab between the two looks.
fn parked_while(rig: &Rig, id: &str, meanwhile: impl FnOnce() + Send) -> HostResult {
    let after = rig.session(id, Session::sequence);
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(BETWEEN_THE_LOOKS);
            meanwhile();
        });
        command(rig, id, Action::Park { after })
    })
}

fn happened_since() -> HostResult {
    HostResult::Failed {
        reason: "something has happened in the tab since".into(),
    }
}

#[test]
#[ignore = "needs rex, node and claude"]
fn a_tab_that_a_person_closes_and_brings_back_stays_open() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    let (mut app, pane) = (App::attached_to(&rig, &id), rig.pane(&id));
    let result = parked_while(&rig, &id, move || {
        app.close(&pane);
        thread::sleep(Duration::from_secs(4));
        app.undo();
        // Rex forgets the tab with the client that closed it.
        thread::sleep(Duration::from_secs(2));
    });
    assert_eq!(result, happened_since(), "{}", rig.explain(&id));
    assert!(!rig.session(&id, Session::ended));
    ask(&rig, &id, "The next prompt.");
}

/// Rex keeps it for a minute.
#[test]
#[ignore = "takes a minute, and needs rex, node and claude"]
fn a_tab_that_a_person_closes_for_good_is_parked() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    let (mut app, pane) = (App::attached_to(&rig, &id), rig.pane(&id));
    let result = parked_while(&rig, &id, || app.close(&pane));
    assert_eq!(result, HostResult::Ok, "{}", rig.explain(&id));
    until_ended(&rig, &id);
}

#[test]
#[ignore = "needs rex, node and claude"]
fn a_tab_that_moves_to_another_session_of_rex_stays_open() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    let (session, block) = rig.pane(&id);
    let (other, _) = rig.shell();
    let blocks = rig.rex(&["block", "ls", "-s", &session, "--json"]).stdout;
    let blocks: Value = serde_json::from_slice(&blocks).unwrap();
    let mut blocks = blocks["blocks"].as_array().unwrap().iter();
    let own = blocks.find(|b| b["block_id"] == *block).unwrap();
    let window = own["window_id"].as_str().unwrap().to_owned();
    let server = format!("unix://{}", rig.settings().rex.display());
    let result = parked_while(&rig, &id, || {
        let moved = std::process::Command::new("rex")
            .args(["--autostart=false", "-S", &server])
            .args(["window", "move", &window, "-s", &session, "--to", &other])
            .output()
            .unwrap();
        assert!(moved.status.success(), "{moved:?}");
    });
    assert_eq!(result, happened_since(), "{}", rig.explain(&id));
    assert!(!rig.session(&id, Session::ended));
}

/// Rex holds its connections and says nothing for longer than onod waits for an answer.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_tab_whose_rex_falls_silent_stays_open() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    let rex = rig.rex_pid().to_string();
    let result = parked_while(&rig, &id, || {
        for (signal, wait) in [("-STOP", 20), ("-CONT", 0)] {
            let kill = std::process::Command::new("/bin/kill")
                .args([signal, &rex])
                .status();
            assert!(kill.unwrap().success());
            thread::sleep(Duration::from_secs(wait));
        }
    });
    assert_eq!(result, happened_since(), "{}", rig.explain(&id));
    assert!(!rig.session(&id, Session::ended));
}

/// What the agent does in its only turn, and why the tab then stays open.
fn refused_after(calls: &Value, why: &str) {
    let (rig, id) = tab();
    rig.call_tool(calls);
    ask(&rig, &id, "Do it.");
    let reason = refusal(&rig, &id);
    assert!(reason.starts_with(why), "{reason}\n{}", rig.explain(&id));
}

#[test]
#[ignore = "needs rex, node and claude"]
fn a_cron_a_wakeup_and_a_durable_cron_keep_the_tab_open() {
    thread::scope(|scope| {
        let tools = "CronCreate,ScheduleWakeup";
        scope.spawn(|| refused_after(&json!([[find(tools)], [cron(false)]]), NO_ENTRY));
        scope.spawn(|| refused_after(&json!([[find(tools)], [wakeup()]]), NO_ENTRY));
        let calls = json!([[find(tools)], [cron(true)]]);
        scope.spawn(move || refused_after(&calls, "a durable cron is set in "));
    });
}

/// What a person did in the tab still counts after a turn that has left nothing behind.
/// (Before that turn there is another reason: Rex shows such a command as work, and no
/// `Stop` follows it.)
fn refused_since(act: impl FnOnce(&Rig, &str), entry: &str, why: &str) {
    let (rig, id) = tab();
    ask(&rig, &id, "The first prompt.");
    act(&rig, &id);
    let transcript = rig.session(&id, |s| s.conversation().unwrap().transcript.clone());
    let transcript = transcript.unwrap();
    rig.wait(&id, entry, || {
        let text = fs::read_to_string(&transcript).unwrap();
        text.contains(entry).then_some(())
    });
    ask(&rig, &id, "The next prompt.");
    let reason = refusal(&rig, &id);
    assert_eq!(reason, format!("{why}, which a resume would lose"));
}

/// Claude Code does not take a key that comes as soon as its question is there.
fn answer(rig: &Rig, id: &str, question: &str, keys: &[&str]) {
    until_shown(rig, id, question);
    thread::sleep(Duration::from_secs(1));
    for key in keys {
        rig.press(id, key);
        thread::sleep(Duration::from_millis(200));
    }
}

fn until_shown(rig: &Rig, id: &str, words: &str) {
    rig.wait(id, words, || rig.screen(id).contains(words).then_some(()));
}

#[test]
#[ignore = "needs rex, node and claude"]
fn what_a_person_chose_in_the_tab_keeps_it_open() {
    thread::scope(|scope| {
        scope.spawn(|| {
            let change = |rig: &Rig, id: &str| {
                rig.say(id, "/model haiku");
                answer(rig, id, "Yes, switch", &["enter"]);
            };
            let why = "the model was changed in the tab with /model";
            refused_since(change, "<command-name>/model", why);
        });
        scope.spawn(|| {
            let change = |rig: &Rig, id: &str| rig.say(id, "/effort low");
            let why = "the effort was changed in the tab with /effort";
            refused_since(change, "<command-name>/effort", why);
        });
        scope.spawn(|| {
            let add = |rig: &Rig, id: &str| {
                let other = rig.settings().rex.with_file_name("other");
                fs::create_dir(&other).unwrap();
                rig.say(id, &format!("/add-dir {}", other.display()));
                answer(rig, id, "Yes, add it", &["down", "enter"]);
                answer(rig, id, "Yes, for this session", &["enter"]);
            };
            let why = "a directory was added in the tab with /add-dir";
            refused_since(add, "<command-name>/add-dir", why);
        });
    });
}

#[test]
#[ignore = "needs rex, node and claude"]
fn a_permission_for_the_session_keeps_the_tab_open() {
    let grant = |rig: &Rig, id: &str| {
        let file = rig.settings().rex.with_file_name("elsewhere.txt");
        fs::write(&file, "text").unwrap();
        rig.call_tool(&json!({"name": "Read", "arguments": {"file_path": file}}));
        rig.say(id, "Read it.");
        answer(rig, id, "during this session", &["2"]);
        until_rested(rig, id);
    };
    let entry = "\"grantScope\":\"session\"";
    refused_since(grant, entry, "a permission was granted for the session");
}

/// Claude Code makes one from 200,000 tokens on. Here the test writes the file.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_summary_made_in_advance_keeps_the_tab_open() {
    let (rig, id) = tab();
    ask(&rig, &id, "The only prompt.");
    let transcript = rig.session(&id, |s| s.conversation().unwrap().transcript.clone());
    let folder = transcript.unwrap().with_extension("");
    fs::create_dir_all(&folder).unwrap();
    let summary = folder.join("precompact.json");
    fs::write(&summary, "{}").unwrap();
    let reason = refusal(&rig, &id);
    assert!(
        reason.starts_with("Claude Code has made a summary in advance"),
        "{reason}"
    );
    fs::remove_file(summary).unwrap();
    assert_eq!(park(&rig, &id), HostResult::Ok);
}

/// The first `Stop` came while the shell ran. The next one, which lists the wakeup, never
/// reaches onod.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_wakeup_made_after_a_rest_beside_a_shell_keeps_the_tab_open() {
    let (rig, id) = tab();
    rig.call_tool(
        &json!([[find("ScheduleWakeup")], [{"name": "Bash", "arguments": {
            "command": "sleep 6", "run_in_background": true, "description": "wait",
        }}]]),
    );
    rig.say(&id, "Start something.");
    until_shown(&rig, &id, "1 shell still running");
    rig.wait(&id, "the rest", || {
        rig.session(&id, |s| s.gate_open()).then_some(())
    });
    rig.call_tool(&json!([[wakeup()]]));
    rig.out_of_reach(|| until_rested(&rig, &id));
    assert_eq!(refusal(&rig, &id), NO_ENTRY);
}

/// onod has heard the `Stop` that said that nothing is set, and not the one after it.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_wakeup_made_after_a_stop_hook_said_to_go_on_keeps_the_tab_open() {
    let rig = rig();
    let once = rig.file("go-on");
    settings(&rig, |settings| {
        // ono's own is done by then.
        let go_on = format!(
            "test -e {0} || exit 0; sleep 1; rm {0}; echo 'Do go on.' >&2; exit 2",
            once.display()
        );
        let own = json!({"hooks": [{"type": "command", "command": go_on}]});
        settings["hooks"]["Stop"].as_array_mut().unwrap().push(own);
    });
    let id = rig.open();
    rig.until_ready(&id);
    rig.call_tool(&json!([[find("ScheduleWakeup")]]));
    ask(&rig, &id, "Find it.");
    fs::write(&once, "").unwrap();
    rig.hold_model_for("Do go on.");
    rig.say(&id, "Do something.");
    rig.wait_for_model("Do go on.");
    assert!(rig.session(&id, |s| s.clean_stop().is_some()));
    rig.call_tool(&json!([[wakeup()]]));
    rig.out_of_reach(|| {
        rig.release_model();
        until_rested(&rig, &id);
    });
    assert_eq!(refusal(&rig, &id), NO_ENTRY);
}

/// Of the subagents that Claude Code has, only a fork can set one. Returns once the turn that
/// started it is over.
fn have_a_subagent_make_a_cron(rig: &Rig, id: &str) {
    let prompt = "Work of the subagent.";
    rig.call_tool(&json!({"name": "Agent", "arguments": {
        "description": "side job", "prompt": prompt, "subagent_type": "fork",
    }}));
    let made = rig.subagent_calls(prompt, &json!([[find("CronCreate")], [cron(false)]]));
    rig.say(id, "Start one.");
    until("the subagent's cron", Duration::from_secs(30), || {
        made.exists().then_some(())
    });
    until_rested(rig, id);
}

/// The tab's own `Stop` of the last turn lists it.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_cron_that_a_subagent_made_in_an_earlier_turn_keeps_the_tab_open() {
    let (rig, id) = tab();
    have_a_subagent_make_a_cron(&rig, &id);
    for prompt in ["A second turn.", "A third turn."] {
        ask(&rig, &id, prompt);
        assert_eq!(refusal(&rig, &id), NO_ENTRY);
    }
}

/// Claude Code goes on when a hook fails. What the turn before said is no permission.
#[test]
#[ignore = "needs rex, node and claude"]
fn a_subagents_cron_keeps_the_tab_open_if_no_hook_of_its_turn_is_heard() {
    let (rig, id) = tab();
    ask(&rig, &id, "The first prompt.");
    assert!(rig.session(&id, |s| s.clean_stop().is_some()));
    rig.out_of_reach(|| have_a_subagent_make_a_cron(&rig, &id));
    assert_eq!(refusal(&rig, &id), NO_ENTRY);
}
