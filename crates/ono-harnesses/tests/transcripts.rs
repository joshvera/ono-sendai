//! The full readers. The lines are invented, in the shapes that Claude Code 2.1.358, Codex
//! 0.180.0, agy 1.6.6 and Pi 1.10.0 write. Only the rewinds are recordings, those of
//! `history.rs`.
use Source::{Agent, System, User};
use ono_harnesses::{
    assignment_text,
    event::{Assignment, Harness, Role},
    history::full::{About, Event, Reader, Source, Timestamp, What},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

const TIME: &str = "2026-01-02T03:04:05.678Z";
const HARNESSES: [Harness; 4] = [Harness::Claude, Harness::Codex, Harness::Agy, Harness::Pi];

fn path(harness: Harness) -> &'static Path {
    Path::new(match harness {
        Harness::Claude => "/h/.claude/projects/-work/s1.jsonl",
        Harness::Codex => "/h/.codex/sessions/2026/01/02/rollout-s1.jsonl",
        Harness::Agy => "/h/brain/s1/.system_generated/logs/transcript_full.jsonl",
        Harness::Pi => "/h/.pi/agent/sessions/--work--/x_s1.jsonl",
    })
}
fn reader(harness: Harness) -> Reader {
    Reader::new(harness, path(harness)).unwrap()
}
fn read(harness: Harness, lines: &[Value]) -> Vec<Event> {
    let mut reader = reader(harness);
    let lines = lines.iter().map(Value::to_string);
    lines.flat_map(|line| reader.read(&line)).collect()
}
/// Without the time, which has tests of its own.
fn told(harness: Harness, lines: &[Value]) -> Vec<(u64, Source, What)> {
    let events = read(harness, lines).into_iter();
    events.map(|e| (e.line, e.source, e.what)).collect()
}
fn about(harness: Harness, at: &str, lines: &[Value]) -> Option<About> {
    let mut reader = Reader::new(harness, Path::new(at))?;
    for line in lines {
        reader.read(&line.to_string());
    }
    reader.about().cloned()
}

fn text(text: &str) -> What {
    What::Text(text.into())
}
fn thought(text: &str) -> What {
    What::Reasoning(text.into())
}
fn call(id: impl Into<Option<&'static str>>, tool: &str, input: impl ToString) -> What {
    What::Call {
        id: id.into().map(Into::into),
        tool: tool.into(),
        input: input.to_string(),
    }
}
fn result(
    of: impl Into<Option<&'static str>>,
    tool: impl Into<Option<&'static str>>,
    text: &str,
    is_error: impl Into<Option<bool>>,
) -> What {
    What::Result {
        of: of.into().map(Into::into),
        tool: tool.into().map(Into::into),
        text: text.into(),
        is_error: is_error.into(),
        long: vec![],
    }
}
fn unknown(texts: &[&str]) -> What {
    What::Unknown(texts.iter().map(|text| text.to_string()).collect())
}

// Lines of Claude Code. Each entry goes on from the one that `parent` names.

fn entry(kind: &str, uuid: &str, parent: Option<&str>, more: Value) -> Value {
    let mut line = json!({
        "parentUuid": parent, "isSidechain": false, "type": kind, "uuid": uuid,
        "timestamp": TIME, "cwd": "/work", "sessionId": "s1", "gitBranch": "main",
    });
    let fields = more.as_object().unwrap().clone();
    line.as_object_mut().unwrap().extend(fields);
    line
}
fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    let message = json!({ "role": "user", "content": text });
    let more = json!({ "message": message, "origin": { "kind": "human" } });
    entry("user", uuid, parent, more)
}
fn answer(uuid: &str, parent: &str, block: Value) -> Value {
    let message = json!({ "role": "assistant", "model": "claude-x", "content": [block] });
    entry(
        "assistant",
        uuid,
        Some(parent),
        json!({ "message": message }),
    )
}
fn returned(uuid: &str, parent: &str, of: &str, content: Value) -> Value {
    let block = json!({ "tool_use_id": of, "type": "tool_result", "content": content });
    let message = json!({ "role": "user", "content": [block] });
    entry("user", uuid, Some(parent), json!({ "message": message }))
}
fn uses(id: &str, tool: &str, input: Value) -> Value {
    json!({ "type": "tool_use", "id": id, "name": tool, "input": input })
}
fn says(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

// Lines of Codex.

fn codex(kind: &str, payload: Value) -> Value {
    json!({ "timestamp": TIME, "ordinal": 1, "type": kind, "payload": payload })
}
fn response(item: Value) -> Value {
    codex("response_item", item)
}
fn completed(item: Value) -> Value {
    let event = json!({
        "type": "item_completed", "thread_id": "s1", "turn_id": "t1", "item": item,
    });
    codex("event_msg", event)
}
fn agent_item(id: &str, words: &str) -> Value {
    let content = json!([{ "type": "Text", "text": words }]);
    completed(json!({ "type": "AgentMessage", "id": id, "content": content }))
}
fn user_item(words: &str) -> Value {
    let content = json!([{ "type": "text", "text": words, "text_elements": [] }]);
    completed(json!({ "type": "UserMessage", "id": "u", "content": content }))
}
fn message(role: &str, words: &str) -> Value {
    let kind = if role == "assistant" {
        "output_text"
    } else {
        "input_text"
    };
    let content = json!([{ "type": kind, "text": words }]);
    response(json!({ "type": "message", "id": "m", "role": role, "content": content }))
}

// Lines of agy and Pi.

fn step(index: u64, kind: &str, more: Value) -> Value {
    let mut line = json!({
        "step_index": index, "source": "MODEL", "type": kind, "status": "DONE",
        "created_at": "2026-01-02T03:04:05Z",
    });
    let fields = more.as_object().unwrap().clone();
    line.as_object_mut().unwrap().extend(fields);
    line
}
fn request(index: u64, words: &str) -> Value {
    let content = format!("<USER_REQUEST>\n{words}\n</USER_REQUEST>");
    step(index, "USER_INPUT", json!({ "content": content }))
}
fn sent(sender: &str, words: &str) -> String {
    format!(
        "The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n\
         <SYSTEM_MESSAGE>\n[Message] timestamp=2026-01-02T03:04:05Z sender={sender} \
         priority=MESSAGE_PRIORITY_HIGH content={words}\n</SYSTEM_MESSAGE>"
    )
}
fn pi(id: &str, parent: Option<&str>, message: Value) -> Value {
    json!({
        "type": "message", "id": id, "parentId": parent, "timestamp": TIME, "message": message,
    })
}
fn pi_says(id: &str, parent: Option<&str>, role: &str, words: &str) -> Value {
    pi(
        id,
        parent,
        json!({ "role": role, "content": [says(words)] }),
    )
}
fn pi_header() -> Value {
    json!({ "type": "session", "version": 3, "id": "s1", "timestamp": TIME, "cwd": "/work" })
}

#[test]
fn claude_a_turn_comes_out_whole_and_in_order() {
    let reminder = json!([{ "content": "<system-reminder>\nToday\n</system-reminder>" }]);
    let attached = json!({ "attachment": { "type": "date", "date": "x" }, "rendered": reminder });
    let mut failed = returned("r2", "a4", "c2", json!([says("no such"), says("file")]));
    failed["message"]["content"][0]["is_error"] = json!(true);
    let thinking = json!({ "type": "thinking", "thinking": "Hm.", "signature": "zzz" });
    let empty = json!({ "type": "thinking", "thinking": "", "signature": "zzz" });
    let lines = [
        json!({ "type": "mode", "mode": "normal", "sessionId": "s1" }),
        prompt("u1", None, "Look at it"),
        entry("attachment", "x1", Some("u1"), attached),
        answer("a1", "x1", thinking),
        answer("a2", "a1", empty),
        answer(
            "a3",
            "a2",
            uses("c1", "Bash", json!({ "command": "ls", "n": 1.0 })),
        ),
        answer("a4", "a3", uses("c2", "mcp__box__open", json!({}))),
        returned("r1", "a3", "c1", json!("a\nb")),
        failed,
        answer("a5", "r2", says("Done.")),
        entry(
            "system",
            "y1",
            Some("a5"),
            json!({ "subtype": "turn_duration" }),
        ),
    ];
    let reminder = "<system-reminder>\nToday\n</system-reminder>";
    assert_eq!(
        told(Harness::Claude, &lines),
        [
            (2, User, text("Look at it")),
            (3, System, text(reminder)),
            (4, Agent, thought("Hm.")),
            (6, Agent, call("c1", "Bash", r#"{"command":"ls","n":1.0}"#)),
            (7, Agent, call("c2", "mcp__box__open", "{}")),
            (8, Agent, result("c1", "Bash", "a\nb", false)),
            (
                9,
                Agent,
                result("c2", "mcp__box__open", "no such\nfile", true)
            ),
            (10, Agent, text("Done.")),
        ]
    );
}

#[test]
fn claude_only_a_prompt_beside_an_older_one_is_a_rewind() {
    let lines = [
        prompt("u1", None, "one"),
        answer("a1", "u1", uses("c1", "Read", json!({}))),
        answer("a2", "a1", uses("c2", "Read", json!({}))),
        // Both go on from their own call, and the next answer from the last of them.
        returned("r1", "a1", "c1", json!("1")),
        returned("r2", "a2", "c2", json!("2")),
        answer("a3", "r2", says("ok")),
        prompt("u2", Some("a3"), "two"),
        answer("a4", "u2", says("no")),
        prompt("u3", Some("a3"), "two, better"),
        answer("a5", "u3", says("yes")),
        // Before the first prompt.
        prompt("u4", None, "all anew"),
        // Written again under the same ID, and one whose parent is not in the file.
        prompt("u4", None, "all anew, in other words"),
        prompt("u5", Some("elsewhere"), "three"),
    ];
    let rewinds: Vec<_> = told(Harness::Claude, &lines)
        .into_iter()
        .filter(|(_, _, what)| matches!(what, What::Rewound { .. }))
        .collect();
    assert_eq!(
        rewinds,
        [
            (9, User, What::Rewound { from: 7 }),
            (11, User, What::Rewound { from: 1 }),
        ]
    );
}

/// The model sees nothing of such a result, so it is beside the message.
#[test]
fn claude_a_call_from_a_script_has_its_result() {
    let mut virtual_call = answer("a1", "u1", uses("v1", "Read", json!({ "file_path": "/f" })));
    virtual_call["isVirtual"] = json!(true);
    let mut empty = returned("r1", "a1", "v1", json!(""));
    empty["hostContent"] = json!([
        { "type": "tool_result", "tool_use_id": "other", "content": "not mine" },
        { "type": "tool_result", "tool_use_id": "v1", "content": "mine" },
    ]);
    let polled = json!({ "attachment": { "type": "poll_events", "envelopes": [
        "<event nonce=\"n\" kind=\"repl-eval\" at=\"x\">42</event>",
        "<event nonce=\"n\" kind=\"message\" at=\"x\">hi</event>",
    ] } });
    let lines = [
        virtual_call,
        empty,
        entry("attachment", "x", Some("r1"), polled),
    ];
    let eval = "<event nonce=\"n\" kind=\"repl-eval\" at=\"x\">42</event>";
    let other = "<event nonce=\"n\" kind=\"message\" at=\"x\">hi</event>";
    assert_eq!(
        told(Harness::Claude, &lines),
        [
            (1, Agent, call("v1", "Read", r#"{"file_path":"/f"}"#)),
            (2, Agent, result("v1", "Read", "mine", false)),
            (3, Agent, result(None, "REPL", eval, None)),
            (3, System, text(other)),
        ]
    );
}

/// The long files of each result in a line of Claude Code.
fn long(line: Value) -> Vec<Vec<String>> {
    let events = read(Harness::Claude, &[line]).into_iter();
    let long = events.filter_map(|event| match event.what {
        What::Result { long, .. } => Some(long),
        _ => None,
    });
    long.collect()
}

#[test]
fn claude_a_long_result_is_named_and_never_by_its_path() {
    let said = |path: &str| {
        let words = format!(
            "<persisted-output>\nOutput too large (31.5KB). Full output saved to: {path}\n\nPreview"
        );
        returned("r", "a", "c", json!(words))
    };
    let named = |path: &str| {
        let mut line = returned("r", "a", "c", json!("the beginning"));
        line["toolUseResult"] = json!({ "stdout": "", "persistedOutputPath": path });
        line
    };
    let cut = |path: &str| {
        let words = format!(
            "<system>x</system>\n<log>Part of this output was cut. The uncut text is saved to: \
             {path}</log>\n<result>1</result>"
        );
        returned("r", "a", "c", json!(words))
    };
    // What a script gives back from a call of its own is written so that its tags are none.
    let escaped = |path: &str| {
        let words = format!(
            "<event>\n&lt;persisted-output&gt;\nOutput too large (1MB). Full output saved to: \
             {path}\n\nPreview\n</event>"
        );
        returned("r", "a", "c", json!(words))
    };
    let escaped_cut = |path: &str| {
        let words = format!(
            "<event>\n&lt;log&gt;Part of this output was cut. The uncut text is saved to: \
             {path}&lt;/log&gt;\n</event>"
        );
        returned("r", "a", "c", json!([says(&words)]))
    };
    for line in [said, named, cut, escaped, escaped_cut] as [fn(&str) -> Value; 5] {
        let path = "/h/.claude/projects/-work/s1/tool-results/b1x-2_c.txt";
        assert_eq!(long(line(path)), [["b1x-2_c.txt"]], "{}", line(path));
        for path in [
            "/etc/passwd",
            "/a/../.txt",
            "/a/..",
            "",
            "/a/b.txt/",
            "/a/é.txt",
            "a b.txt",
        ] {
            assert_eq!(long(line(path)), [[""; 0]], "{path}");
        }
    }
    // Only quoted, or cut off.
    for words in [
        "<persisted-output>",
        "<persisted-output>\n",
        "Output too large (1KB). Full output saved to: /a/b.txt",
        "x\nOutput too large (1KB). Full output saved to: /a/b.txt",
        "<persisted-output>\n\"Output too large (1KB). Full output saved to: /a/b.txt\"",
        "<log>Part of this output was cut. The uncut text is saved to: /a/b.txt",
        "it says <log>Part of this output was cut. The uncut text is saved to: /a/b.txt</log>",
        "Part of this output was cut. The uncut text is saved to: /a/b.txt",
    ] {
        let line = returned("r", "a", "c", json!(words));
        assert_eq!(long(line), [[""; 0]], "{words}");
    }
}

/// What a script printed after its call was over comes as an event.
#[test]
fn claude_an_event_of_a_script_names_its_long_result() {
    let event = |kind: &str, name: &str| {
        format!(
            "<event kind=\"{kind}\">\n<log>Part of this output was cut. The uncut text is saved \
             to: /t/{name}.txt</log>\n</event>"
        )
    };
    let polled = json!({ "attachment": { "type": "poll_events", "envelopes": [
        event("repl-output", "a"), event("message", "b"), event("repl-result", "c"),
    ] } });
    let line = entry("attachment", "x", None, polled);
    assert_eq!(long(line), [["a.txt"], ["c.txt"]]);
}

/// A script got a long result, and what it returned of that was too long as well.
#[test]
fn claude_a_result_names_all_its_long_results() {
    let words = "<event>\n&lt;persisted-output&gt;\nOutput too large (1MB). Full output saved to: \
        /t/a.txt\n\nPreview\n&lt;log&gt;Part of this output was cut. The uncut text is saved to: \
        /t/b.txt&lt;/log&gt;\n</event>";
    let mut line = returned("r", "a", "c", json!(words));
    assert_eq!(long(line.clone()), [["a.txt", "b.txt"]]);
    // The field can say the same as the text, or something else.
    line["toolUseResult"] = json!({ "persistedOutputPath": "/t/a.txt" });
    assert_eq!(long(line.clone()), [["a.txt", "b.txt"]]);
    line["toolUseResult"] = json!({ "persistedOutputPath": "/t/c.txt" });
    assert_eq!(long(line), [["c.txt", "a.txt", "b.txt"]]);
}

/// The path beside the message does not say which of them it is for.
#[test]
fn claude_two_results_do_not_share_a_long_one() {
    let mut line = returned("r", "a", "c1", json!("one"));
    let words = "<persisted-output>\nOutput too large (1KB). Full output saved to: /t/own.txt\n";
    let second = json!({ "type": "tool_result", "tool_use_id": "c2", "content": words });
    let blocks = line["message"]["content"].as_array_mut().unwrap();
    blocks.push(second);
    line["toolUseResult"] = json!({ "persistedOutputPath": "/t/whose.txt" });
    assert_eq!(long(line), [vec![], vec!["own.txt".to_owned()]]);
}

#[test]
fn claude_each_text_has_the_one_who_said_it() {
    let origin = |kind: Option<&str>, is_meta: bool, words: &str| {
        let mut line = prompt("u", None, words);
        line["origin"] = kind.map_or(Value::Null, |kind| json!({ "kind": kind }));
        line["isMeta"] = json!(is_meta);
        line
    };
    let queued = |kind: &str, words: &str| {
        let queued = json!({
            "type": "queued_command", "prompt": words, "origin": { "kind": kind }, "isMeta": true,
        });
        entry("attachment", "x", None, json!({ "attachment": queued }))
    };
    let mut summary = origin(None, false, "Earlier: …");
    summary["isCompactSummary"] = json!(true);
    let mut interrupted = origin(None, false, "[Request interrupted by user]");
    interrupted["interruptedMessageId"] = json!("m1");
    let mut api_error = answer("a", "u", says("API Error"));
    api_error["message"]["model"] = json!("<synthetic>");
    for (line, source) in [
        (origin(Some("human"), false, "hi"), User),
        (origin(None, false, "a subagent's task"), User),
        (origin(Some("peer"), true, "from another agent"), User),
        (origin(Some("coordinator"), true, "from the parent"), User),
        (origin(None, false, "<command-name>/x</command-name>"), User),
        (origin(None, true, "the text of a skill"), System),
        (origin(Some("plugin"), false, "x"), System),
        (origin(None, false, "<local-command-stdout>x"), System),
        (
            origin(Some("task-notification"), false, "<task-notification>\nx"),
            System,
        ),
        (
            origin(Some("task-notification"), false, "<relay from=\"a\">x"),
            User,
        ),
        (queued("human", "and this"), User),
        (queued("unclassified", "and that"), User),
        (queued("task-notification", "<task-notification>x"), System),
        (summary, System),
        (interrupted, System),
        (api_error, System),
        (
            entry(
                "system",
                "y",
                None,
                json!({ "subtype": "new", "content": "x" }),
            ),
            System,
        ),
        (answer("a", "u", says("x")), Agent),
    ] {
        let events = read(Harness::Claude, std::slice::from_ref(&line));
        assert_eq!(events.len(), 1, "{line}");
        assert!(matches!(events[0].what, What::Text(_)), "{line}");
        assert_eq!(events[0].source, source, "{line}");
    }
}

/// Claude Code puts its own texts into blocks beside the person's.
#[test]
fn claude_a_notice_beside_a_prompt_is_not_the_persons() {
    let reminder = "<system-reminder>\nNote\n</system-reminder>";
    let asks = |texts: &[&str]| {
        let mut line = prompt("u", None, "");
        line["message"]["content"] = texts.iter().map(|text| says(text)).collect();
        told(Harness::Claude, &[line])
    };
    let note = || (1, System, text(reminder));
    let user = |words: &str| (1, User, text(words));
    assert_eq!(asks(&[reminder, "Fix it"]), [note(), user("Fix it")]);
    assert_eq!(asks(&["Fix it", reminder]), [user("Fix it"), note()]);
    assert_eq!(asks(&["Fix", "", "it"]), [user("Fix\nit")]);
    assert_eq!(
        asks(&["Fix", reminder, "it"]),
        [user("Fix"), note(), user("it")]
    );
    let pasted = "<pasted_content id=\"41ba\">\nlong\n</pasted_content id=\"41ba\">";
    assert_eq!(asks(&[reminder, pasted]), [note(), user("long")]);
    // A person may paste one.
    let pasted = format!("<pasted_content id=\"41ba\">\n{reminder}\n</pasted_content id=\"41ba\">");
    assert_eq!(asks(&[&pasted]), [user(reminder)]);

    let blocks = json!([says(reminder), says("and this")]);
    let queued =
        json!({ "type": "queued_command", "prompt": blocks, "origin": { "kind": "human" } });
    let line = entry("attachment", "x", None, json!({ "attachment": queued }));
    assert_eq!(told(Harness::Claude, &[line]), [note(), user("and this")]);
}

#[test]
fn claude_only_a_prompt_goes_back() {
    let mut plugin = prompt("n", Some("a1"), "from a plugin");
    plugin["origin"] = json!({ "kind": "plugin" });
    let mut interrupted = prompt("n", Some("a1"), "[Request interrupted by user]");
    interrupted["interruptedMessageId"] = json!("m1");
    let notice = prompt(
        "n",
        Some("a1"),
        "<task-notification>done</task-notification>",
    );
    let mut image = prompt("n", Some("a1"), "");
    image["message"]["content"] = json!([{ "type": "image", "source": {} }]);
    let mut noted = prompt("n", Some("a1"), "");
    noted["message"]["content"] = json!([says("<system-reminder>x"), says("better")]);
    let rewound = What::Rewound { from: 3 };
    for (line, is_rewind) in [
        (plugin, false),
        (interrupted, false),
        (notice, false),
        (image, true),
        (noted, true),
        (prompt("n", Some("a1"), "better"), true),
    ] {
        let lines = [
            prompt("u1", None, "one"),
            answer("a1", "u1", says("1")),
            prompt("u2", Some("a1"), "two"),
            answer("a2", "u2", says("2")),
            line.clone(),
        ];
        let events = told(Harness::Claude, &lines);
        let has = events.contains(&(5, User, rewound.clone()));
        assert_eq!(has, is_rewind, "{line}");
    }
}

#[test]
fn claude_a_paste_is_without_its_tag_and_a_server_error_is_one() {
    let error = json!({ "type": "advisor_tool_result_error", "error_code": "overloaded" });
    let error = json!({ "type": "advisor_tool_result", "tool_use_id": "c", "content": error });
    let secret = json!({ "type": "advisor_redacted_result", "encrypted_content": "zz" });
    let secret = json!({ "type": "advisor_tool_result", "tool_use_id": "c", "content": secret });
    let found = json!([{ "type": "web_search_result", "title": "T", "url": "u", "page_age": "1" }]);
    let found = json!({ "type": "web_search_tool_result", "tool_use_id": "c", "content": found });
    let lines = [
        prompt(
            "u",
            None,
            "\n\n<pasted_content id=\"41ba\">\nlong\n</pasted_content id=\"41ba\">",
        ),
        answer("a", "u", error),
        answer("b", "a", secret),
        answer("c", "b", found),
    ];
    assert_eq!(
        told(Harness::Claude, &lines),
        [
            (1, User, text("long")),
            (2, Agent, result("c", None, "overloaded", true)),
            (3, Agent, result("c", None, "", false)),
            (4, Agent, result("c", None, "T\nu", false)),
        ]
    );
}

#[test]
fn claude_the_path_says_whose_a_transcript_is() {
    let lines = [
        json!({ "type": "mode", "sessionId": "another" }),
        prompt("u", None, "x"),
        entry(
            "system",
            "y",
            None,
            json!({ "content": "x", "cwd": "/later", "gitBranch": "b" }),
        ),
    ];
    let main = About {
        session: "s1".into(),
        parent: None,
        folder: Some("/work".into()),
        branch: Some("main".into()),
        started: Timestamp::parse(TIME),
    };
    let at = |at: &str| about(Harness::Claude, at, &lines);
    assert_eq!(at("/p/-work/s1.jsonl"), Some(main.clone()));
    let agent = About {
        session: "s1.close-review-a1".into(),
        parent: Some("s1".into()),
        ..main
    };
    assert_eq!(
        at("/p/-work/s1/subagents/agent-close-review-a1.jsonl"),
        Some(agent)
    );
    for none in [
        "/p/-work/s1/subagents/agent-a1.meta.json",
        "/p/-work/s1/subagents/a1.jsonl",
        "/p/-work/s1/subagents/agent-.jsonl",
        "/p/-work/s1/subagents/model-calls/calls.jsonl",
        "/p/-work/s1/subagents/model-calls/calls.jsonl.record",
        "/p/-work/s1/subagents/a/b/c.jsonl",
        "/p/-work/s1/subagents/a/agent-a1.jsonl",
        "/p/-work/s1/tool-results/b1.txt",
        "/p/-work/s1/tool-results/b1.jsonl",
        "/p/-work/s1/notes.jsonl",
        "/p/-work/memory/notes.jsonl",
        "/p/-work/a.b.jsonl",
        "/p/-work/a b.jsonl",
        "/p/-work/.jsonl",
        "agent-a1.jsonl/..",
        "/",
        "",
    ] {
        assert_eq!(at(none), None, "{none}");
    }
}

#[test]
fn codex_a_message_that_is_written_twice_comes_out_once() {
    let lines = [
        // The model's side comes first for a prompt, and last for an answer.
        message("user", "Look"),
        user_item("Look"),
        agent_item("m1", "Yes."),
        message("assistant", "Yes."),
        // Said twice, and really meant so.
        agent_item("m2", "Yes."),
        message("assistant", "Yes."),
        message("assistant", "Older versions have it first"),
        agent_item("m3", "Older versions have it first"),
        // Only on one side.
        message("assistant", "for the model"),
        agent_item("m4", "for the person"),
    ];
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, User, text("Look")),
            (3, Agent, text("Yes.")),
            (5, Agent, text("Yes.")),
            (7, Agent, text("Older versions have it first")),
            (9, Agent, text("for the model")),
            (10, Agent, text("for the person")),
        ]
    );
}

/// What `/compact` has the model write looks like an answer.
#[test]
fn codex_a_summary_is_not_the_agents() {
    let mut summary = message("assistant", "In short");
    summary["metadata"] = json!({ "compaction_output": true });
    let mut answer = message("assistant", "In short");
    answer["metadata"] = json!({ "compaction_output": false });
    let lines = [
        summary,
        // The agent says the same, and it is no copy.
        agent_item("m", "In short"),
        answer,
    ];
    assert_eq!(
        told(Harness::Codex, &lines),
        [(1, System, text("In short")), (2, Agent, text("In short"))]
    );
}

#[test]
fn codex_reasoning_and_searches_come_out_once_too() {
    let summary = json!([{ "type": "summary_text", "text": "Hm." }]);
    let results = json!([{ "type": "text_result", "title": "T", "url": "u", "snippet": "s" }]);
    let lines = [
        completed(json!({ "type": "Reasoning", "summary_text": ["Hm."], "raw_content": [] })),
        response(json!({ "type": "reasoning", "summary": summary, "encrypted_content": "zz" })),
        response(json!({ "type": "reasoning", "summary": [], "encrypted_content": "zz" })),
        response(json!({
            "type": "web_search_call", "status": "completed",
            "action": { "type": "search", "query": "q" },
        })),
        completed(json!({
            "type": "WebSearch", "id": "w", "query": "q", "results": results,
            "action": { "type": "search", "query": "q", "queries": null },
        })),
        completed(json!({
            "type": "Extension", "kind": "web.search", "id": "e", "query": "p",
            "action": { "type": "openPage", "url": "u" }, "results": [],
        })),
    ];
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, Agent, thought("Hm.")),
            (
                4,
                Agent,
                call(None, "web_search", r#"{"type":"search","query":"q"}"#)
            ),
            (5, Agent, result("w", "web_search", "T\nu\ns", None)),
            (
                6,
                Agent,
                call("e", "web_search", r#"{"type":"openPage","url":"u"}"#)
            ),
        ]
    );
}

#[test]
fn codex_calls_of_a_script_come_out_beside_the_script() {
    let output = json!([
        { "type": "input_text", "text": "Script completed\nWall time 0.1 seconds\nOutput:\n" },
        { "type": "input_text", "text": "found" },
    ]);
    let lines = [
        response(json!({
            "type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": "await x()",
        })),
        completed(json!({
            "type": "McpToolCall", "id": "exec-1", "server": "box", "tool": "find",
            "arguments": { "q": 1 }, "status": "completed",
            "result": { "content": [says("found")], "structuredContent": { "n": 1 } },
        })),
        completed(json!({
            "type": "McpToolCall", "id": "exec-2", "server": "box", "tool": "find",
            "arguments": {}, "status": "failed", "error": { "message": "gone" },
        })),
        completed(json!({
            "type": "CommandExecution", "id": "exec-3", "command": ["zsh", "-lc", "ls"],
            "cwd": "/work", "status": "completed", "exit_code": 2, "aggregated_output": "all of it",
        })),
        completed(json!({
            "type": "FileChange", "id": "exec-4", "status": "completed", "stdout": "ok",
            "stderr": "", "changes": { "/f": { "type": "update", "unified_diff": "+a" } },
        })),
        response(json!({ "type": "custom_tool_call_output", "call_id": "c1", "output": output })),
        // The script goes on, and tells more.
        response(json!({ "type": "custom_tool_call_output", "call_id": "c1", "output": "more" })),
    ];
    let shell = r#"{"command":["zsh","-lc","ls"],"cwd":"/work"}"#;
    let change = r#"{"/f":{"type":"update","unified_diff":"+a"}}"#;
    let script = "Script completed\nWall time 0.1 seconds\nOutput:\nfound";
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, Agent, call("c1", "exec", "await x()")),
            (2, Agent, call("exec-1", "mcp__box__find", r#"{"q":1}"#)),
            (2, Agent, result("exec-1", "mcp__box__find", "found", false)),
            (3, Agent, call("exec-2", "mcp__box__find", "{}")),
            (3, Agent, result("exec-2", "mcp__box__find", "gone", true)),
            (4, Agent, call("exec-3", "shell", shell)),
            (4, Agent, result("exec-3", "shell", "all of it", true)),
            (5, Agent, call("exec-4", "apply_patch", change)),
            (5, Agent, result("exec-4", "apply_patch", "ok", false)),
            (6, Agent, result("c1", "exec", script, false)),
            (7, Agent, result("c1", "exec", "more", None)),
        ]
    );
}

#[test]
fn codex_a_call_of_the_model_itself_has_one_result() {
    let direct = |id: &str, namespace: Option<&str>, name: &str| {
        response(json!({
            "type": "function_call", "call_id": id, "namespace": namespace, "name": name,
            "arguments": "{\"q\":1}",
        }))
    };
    let output = |id: &str, words: &str| {
        response(json!({ "type": "function_call_output", "call_id": id, "output": words }))
    };
    let lines = [
        direct("c1", Some("mcp__box"), "find"),
        completed(json!({
            "type": "McpToolCall", "id": "c1", "server": "box", "tool": "find",
            "arguments": { "q": 1 }, "status": "completed", "result": { "content": [says("x")] },
        })),
        output("c1", "Wall time: 1 s\nOutput:\nx"),
        // The command went on when the call was over.
        direct("c2", None, "exec_command"),
        output("c2", "Chunk ID: 1\nProcess running\nOutput:\nbegin"),
        completed(json!({
            "type": "CommandExecution", "id": "c2", "command": ["ls"], "cwd": "/",
            "status": "completed", "exit_code": 0, "aggregated_output": "begin and end",
        })),
        direct("c3", Some("collaboration"), "send_message"),
        completed(json!({ "type": "SubAgentActivity", "id": "c3", "kind": "interacted" })),
        // One that Codex put in by itself.
        response(json!({
            "type": "function_call_output", "id": "o", "name": "note", "namespace": "app",
            "output": "x",
        })),
        completed(json!({ "type": "FunctionCallOutput", "id": "o", "output": "x" })),
    ];
    let begin = "Chunk ID: 1\nProcess running\nOutput:\nbegin";
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, Agent, call("c1", "mcp__box__find", r#"{"q":1}"#)),
            (2, Agent, result("c1", "mcp__box__find", "x", false)),
            (4, Agent, call("c2", "exec_command", r#"{"q":1}"#)),
            (5, Agent, result("c2", "exec_command", begin, None)),
            (
                6,
                Agent,
                result("c2", "exec_command", "begin and end", false)
            ),
            (7, Agent, call("c3", "send_message", r#"{"q":1}"#)),
            (9, Agent, result(None, "note", "x", None)),
        ]
    );
}

#[test]
fn codex_says_ahead_of_a_result_whether_it_failed() {
    for (output, words, failed) in [
        ("Exit code: 0\nOutput:\nx", None, Some(false)),
        ("Exit code: 1\nOutput:\nx", None, Some(true)),
        (
            "Chunk ID: a\nWall time: 1\nProcess exited with code 3\nOutput:\n",
            None,
            Some(true),
        ),
        ("Script failed\nOutput:\n", None, Some(true)),
        (
            "Script running with cell ID 1\nOutput:\nScript failed",
            None,
            None,
        ),
        ("Output:\nExit code: 1", None, None),
        ("Exit code: many", None, None),
        ("", None, None),
        (
            r#"{"output":"a\nb","metadata":{"exit_code":1}}"#,
            Some("a\nb"),
            Some(true),
        ),
        (r#"{"output":"a"}"#, Some("a"), None),
        (r#"{"output":"cut o"#, None, None),
        (r#"{"output":7}"#, None, None),
    ] {
        let line = json!({ "type": "function_call_output", "call_id": "c", "output": output });
        assert_eq!(
            told(Harness::Codex, &[response(line)]),
            [(1, Agent, result("c", None, words.unwrap_or(output), failed))],
        );
    }
}

#[test]
fn codex_texts_of_its_own_are_no_prompts() {
    let provenance = |kinds: &[&str]| {
        let items = kinds
            .iter()
            .map(|kind| json!({ "provenance": { "type": kind } }));
        json!({ "content_item_metadata": items.collect::<Vec<_>>() })
    };
    let mut mixed = message("user", "rules");
    mixed["payload"]["content"] = json!([
        { "type": "input_text", "text": "rules" },
        { "type": "input_text", "text": "<skill> is a tag, says a person" },
        { "type": "input_text", "text": "<image name=[Image #1]>" },
        { "type": "input_image", "image_url": "data:" },
        { "type": "input_text", "text": "</image>" },
    ]);
    mixed["payload"]["internal_chat_message_metadata_passthrough"] =
        provenance(&["agents_md", "user", "user", "user", "user"]);
    let letter = json!([
        { "type": "input_text", "text": "to you" },
        { "type": "encrypted_content", "encrypted_content": "zz" },
    ]);
    let lines = [
        mixed,
        message("user", "# AGENTS.md instructions for /work\nx"),
        message("user", "<environment_context>\nx"),
        message("developer", "Be good."),
        codex(
            "compacted",
            json!({ "message": "In short", "replacement_history": ["copy"] }),
        ),
        response(json!({ "type": "agent_message", "author": "/root/a", "content": letter })),
        codex(
            "world_state",
            json!({ "state": { "agents_md": { "text": "copy" } } }),
        ),
        codex(
            "event_msg",
            json!({ "type": "task_complete", "last_agent_message": "copy" }),
        ),
    ];
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, System, text("rules")),
            (1, User, text("<skill> is a tag, says a person")),
            (2, System, text("# AGENTS.md instructions for /work\nx")),
            (3, System, text("<environment_context>\nx")),
            (4, System, text("Be good.")),
            (5, System, text("In short")),
            (6, User, text("to you")),
        ]
    );
}

#[test]
fn codex_the_first_line_says_whose_a_transcript_is() {
    let meta = |id: &str, more: Value| {
        let mut meta = json!({
            "id": id, "session_id": "root", "timestamp": "2026-01-01T00:00:00Z", "cwd": "/work",
            "git": { "branch": "main" }, "base_instructions": { "text": "You are" },
        });
        meta.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        codex("session_meta", meta)
    };
    let expected = |parent: Option<&str>| About {
        session: "s1".into(),
        parent: parent.map(Into::into),
        folder: Some("/work".into()),
        branch: Some("main".into()),
        started: Timestamp::parse("2026-01-01T00:00:00Z"),
    };
    let spawned =
        json!({ "source": { "subagent": { "thread_spawn": { "parent_thread_id": "p" } } } });
    let guardian =
        json!({ "source": { "subagent": { "other": "guardian" } }, "parent_thread_id": "p" });
    let fork = json!({ "source": "cli", "forked_from_id": "f" });
    for (more, parent) in [(spawned, Some("p")), (guardian, Some("p")), (fork, None)] {
        for at in ["/c/rollout-x.jsonl", "/c/rollout-x.jsonl.zst"] {
            // A fork has the lines of the other session behind its own first one.
            let lines = [
                meta("s1", more.clone()),
                meta("other", json!({ "cwd": "/no" })),
            ];
            let about = about(Harness::Codex, at, &lines);
            assert_eq!(about, Some(expected(parent)));
        }
    }
    for id in ["", "../x", "a/b", "a b", "é", &"a".repeat(201)] {
        let about = about(Harness::Codex, "/c/x.jsonl", &[meta(id, json!({}))]);
        assert_eq!(about, None, "{id}");
    }
    assert!(Reader::new(Harness::Codex, Path::new("/c/x.json")).is_none());
    assert_eq!(
        told(Harness::Codex, &[meta("s1", json!({}))]),
        [(1, System, text("You are"))]
    );
}

/// Codex 0.180.0 has the time only beside what it says of the session.
#[test]
fn codex_the_first_line_has_a_time_wherever_it_stands() {
    let meta = json!({ "id": "s1", "base_instructions": { "text": "Rules" } });
    let mut soon = meta.clone();
    soon["timestamp"] = json!("soon");
    for meta in [meta, soon] {
        let mut reader = reader(Harness::Codex);
        let events = reader.read(&codex("session_meta", meta).to_string());
        assert!(events[0].time.is_some());
        assert_eq!(events[0].time, Timestamp::parse(TIME));
        assert_eq!(reader.about().unwrap().started, Timestamp::parse(TIME));
    }
}

#[test]
fn what_is_no_id_or_is_empty_is_left_out() {
    let codex_meta = |id: &str, parent: &str| {
        codex(
            "session_meta",
            json!({ "id": id, "parent_thread_id": parent, "cwd": "", "git": { "branch": "" } }),
        )
    };
    let pi_meta = |id: &str| json!({ "type": "session", "id": id, "cwd": "" });
    for dots in [".", "..", "..."] {
        for (harness, line) in [
            (Harness::Codex, codex_meta(dots, "p")),
            (Harness::Pi, pi_meta(dots)),
        ] {
            assert_eq!(about(harness, "/c/x.jsonl", &[line]), None, "{dots}");
        }
        let child = about(Harness::Codex, "/c/x.jsonl", &[codex_meta("s1", dots)]);
        assert_eq!(child.unwrap().parent, None, "{dots}");
        let agy = step(0, "SYSTEM_MESSAGE", json!({ "content": sent(dots, "x") }));
        let agy = [agy, request(1, "x")];
        let child = about(Harness::Agy, path(Harness::Agy).to_str().unwrap(), &agy);
        assert_eq!(child.unwrap().parent, None, "{dots}");
    }
    for (harness, line) in [
        (Harness::Codex, codex_meta("s.1", "p")),
        (Harness::Pi, pi_meta("s.1")),
    ] {
        let about = about(harness, "/c/x.jsonl", &[line]).unwrap();
        assert_eq!((about.folder, about.branch), (None, None), "{harness:?}");
        assert_eq!(about.session, "s.1");
    }
}

/// Recorded: the person went back to before the second turn, and Codex left the first file
/// as it was.
#[test]
fn codex_numbers_its_lines_through_all_files_of_a_session() {
    let numbers = |file: &str| {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history");
        let lines = fs::read_to_string(folder.join(file)).unwrap();
        let mut reader = reader(Harness::Codex);
        assert_eq!(reader.number(), None);
        let read = lines.lines().map(|line| {
            let events = reader.read(line);
            let said = events.into_iter().find_map(|event| match event.what {
                What::Text(text) if event.source == Agent => Some(text),
                _ => None,
            });
            (reader.number().unwrap(), said)
        });
        let numbers: Vec<_> = read.collect();
        (numbers, reader.about().unwrap().clone())
    };
    let (first, about) = numbers("codex-rewound-0.jsonl");
    let (second, again) = numbers("codex-rewound-1.jsonl");
    assert_eq!(about.session, again.session);
    assert!(about.started < again.started);
    let back_to = second[0].0;
    let (stays, given_up): (Vec<_>, Vec<_>) = first.iter().partition(|(nth, _)| *nth < back_to);
    let said = |lines: Vec<&(u64, Option<String>)>| -> Vec<String> {
        lines
            .into_iter()
            .filter_map(|(_, said)| said.clone())
            .collect()
    };
    assert_eq!(said(stays).len(), 1);
    assert_eq!(said(given_up).len(), 1);
    // A line without one, and one that is no JSON.
    let mut reader = reader(Harness::Codex);
    for line in [r#"{"ordinal":7}"#, "{}", r#"{"ordinal":"8"}"#, "{"] {
        reader.read(line);
        let expected = line.contains(":7").then_some(7);
        assert_eq!(reader.number(), expected, "{line}");
    }
}

/// Until 2025 a line was the item itself, without a time.
#[test]
fn codex_lines_of_the_first_form_are_read() {
    let said = |role: &str, words: &str| {
        json!({ "type": "message", "id": null, "role": role,
            "content": [{ "type": "input_text", "text": words }] })
    };
    let lines = [
        json!({ "id": "s0", "timestamp": TIME, "instructions": "Rules", "git": { "branch": "b" } }),
        json!({ "record_type": "state" }),
        said("user", "Look"),
        json!({ "type": "function_call", "call_id": "c", "name": "shell", "arguments": "{}" }),
        json!({ "type": "function_call_output", "call_id": "c",
            "output": "{\"output\":\"x\",\"metadata\":{\"exit_code\":0}}" }),
        said("assistant", "Yes."),
    ];
    assert_eq!(
        told(Harness::Codex, &lines),
        [
            (1, System, text("Rules")),
            (3, User, text("Look")),
            (4, Agent, call("c", "shell", "{}")),
            (5, Agent, result("c", "shell", "x", false)),
            (6, Agent, text("Yes.")),
        ]
    );
    let about = about(Harness::Codex, "/c/x.jsonl", &lines).unwrap();
    assert_eq!((about.session.as_str(), about.folder), ("s0", None));
    assert_eq!(about.branch.as_deref(), Some("b"));
}

#[test]
fn agy_a_result_goes_to_the_next_call_in_order() {
    let args = json!({ "ServerName": "box", "ToolName": "find", "Arguments": { "q": 1 } });
    let calls = json!([
        { "name": "run_command", "args": { "CommandLine": "ls" } },
        { "name": "call_mcp_tool", "args": args },
        { "name": "call_mcp_tool", "args": { "ServerName": "box" } },
        { "name": "run_command", "args": {} },
    ]);
    let header = "Created At: 2026-01-02T03:04:05Z\nCompleted At: 2026-01-02T03:04:06Z\n";
    let generic = |index, status: &str, words: &str| {
        let content = format!("{header}{words}");
        step(
            index,
            "GENERIC",
            json!({ "status": status, "content": content }),
        )
    };
    let mut failed = generic(4, "DONE", "exit status 1");
    failed["exit_code"] = json!(1);
    let running = json!({ "status": "RUNNING", "content": "Created At: x\nTool is running" });
    let lines = [
        request(0, "Look"),
        step(
            1,
            "PLANNER_RESPONSE",
            json!({ "thinking": "Hm.", "content": "I look", "tool_calls": calls }),
        ),
        generic(2, "DONE", "a\nb"),
        generic(3, "DONE", "{\"n\":1}"),
        failed,
        step(5, "GENERIC", running),
        // No call is left for it.
        generic(6, "ERROR", "Encountered error"),
        step(7, "GENERIC", json!({ "status": "INVALID", "error": "bad" })),
    ];
    assert_eq!(
        told(Harness::Agy, &lines),
        [
            (1, User, text("Look")),
            (2, Agent, thought("Hm.")),
            (2, Agent, text("I look")),
            (
                2,
                Agent,
                call(None, "run_command", r#"{"CommandLine":"ls"}"#)
            ),
            (2, Agent, call(None, "mcp__box__find", r#"{"q":1}"#)),
            (
                2,
                Agent,
                call(None, "call_mcp_tool", r#"{"ServerName":"box"}"#)
            ),
            (2, Agent, call(None, "run_command", "{}")),
            (3, Agent, result(None, "run_command", "a\nb", false)),
            (4, Agent, result(None, "mcp__box__find", "{\"n\":1}", false)),
            (
                5,
                Agent,
                result(None, "call_mcp_tool", "exit status 1", true)
            ),
            (
                6,
                Agent,
                result(None, "run_command", "Tool is running", None)
            ),
            (7, Agent, result(None, None, "Encountered error", true)),
            (8, Agent, result(None, None, "bad", true)),
        ]
    );
}

#[test]
fn agy_a_rewind_begins_where_the_steps_begin_again() {
    let calls = json!({ "tool_calls": [{ "name": "old", "args": {} }] });
    let lines = [
        request(0, "one"),
        step(1, "PLANNER_RESPONSE", json!({ "content": "a" })),
        request(2, "two"),
        step(3, "PLANNER_RESPONSE", calls),
        request(2, "two, better"),
        // The call before the rewind waits for nothing any more.
        step(3, "GENERIC", json!({ "content": "x" })),
        request(0, "anew"),
    ];
    let events = told(Harness::Agy, &lines);
    let after: Vec<_> = events.into_iter().filter(|(line, ..)| *line > 4).collect();
    assert_eq!(
        after,
        [
            (5, User, What::Rewound { from: 3 }),
            (5, User, text("two, better")),
            (6, Agent, result(None, None, "x", false)),
            // Everything, also what an earlier rewind gave up.
            (7, User, What::Rewound { from: 1 }),
            (7, User, text("anew")),
        ]
    );
}

#[test]
fn agy_only_another_conversation_is_somebody() {
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let system =
        |index, content: String| step(index, "SYSTEM_MESSAGE", json!({ "content": content }));
    let task = sent(&format!("{id}/task-3"), "over");
    let hook =
        "<SYSTEM_MESSAGE>\nThe following system message was injected by a SessionStart hook:\nx";
    let added = "<USER_REQUEST>\nhi\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nx";
    let lines = [
        system(0, sent(id, "Do this.\nAnd content=that")),
        system(1, task.clone()),
        system(2, sent("system", "x")),
        system(3, hook.into()),
        step(4, "USER_INPUT", json!({ "content": added })),
        step(5, "CHECKPOINT", json!({ "content": "In short" })),
        step(6, "ERROR_MESSAGE", json!({ "error": "over quota" })),
        system(7, sent("89abcdef", "a report")),
    ];
    assert_eq!(
        told(Harness::Agy, &lines),
        [
            (1, User, text("Do this.\nAnd content=that")),
            (2, System, text(&task)),
            (3, System, text(&sent("system", "x"))),
            (4, System, text(hook)),
            (5, User, text("hi")),
            (5, System, text("<ADDITIONAL_METADATA>\nx")),
            (6, System, text("In short")),
            (7, System, text("over quota")),
            (8, User, text("a report")),
        ]
    );
    let at = "/b/s1/.system_generated/logs/transcript.jsonl";
    let child = about(Harness::Agy, at, &lines).unwrap();
    assert_eq!(
        (child.session.as_str(), child.parent.as_deref()),
        ("s1", Some(id))
    );
    assert_eq!(
        (child.folder, child.started),
        (None, Timestamp::parse("2026-01-02T03:04:05Z"))
    );
    // Whoever writes once the conversation has begun is not the parent.
    for lines in [&lines[1..], &lines[2..], &lines[4..]] {
        assert_eq!(about(Harness::Agy, at, lines).unwrap().parent, None);
    }
    for none in [
        "/b/s1/.system_generated/logs/chunks/transcript_full/00000001.jsonl",
        "/b/s1/logs/transcript_full.jsonl",
        "/.system_generated/logs/transcript_full.jsonl",
        "transcript_full.jsonl",
    ] {
        assert_eq!(about(Harness::Agy, none, &[]), None, "{none}");
    }
}

/// The lines of start hooks come ahead of the parent's message.
#[test]
fn agy_the_parent_is_named_behind_the_start_hooks() {
    let hook = "<SYSTEM_MESSAGE>\nThe following system message was injected by a SessionStart \
        hook:\nx\n</SYSTEM_MESSAGE>";
    let system = |index, content: &str| {
        let mut line = step(index, "SYSTEM_MESSAGE", json!({ "content": content }));
        line["created_at"] = json!(format!("2026-01-02T03:04:0{index}Z"));
        line
    };
    let at = path(Harness::Agy).to_str().unwrap();
    let hooks = [system(0, hook), system(1, hook)];
    // Until then nobody knows whether it has a parent, and so whether it was forgotten.
    assert_eq!(about(Harness::Agy, at, &hooks), None);

    let [first, second] = hooks;
    let lines = [
        first,
        second,
        system(2, &sent("parent1", "Do the task")),
        system(3, &sent("child1", "a report")),
        step(4, "PLANNER_RESPONSE", json!({ "content": "Yes." })),
        system(5, &sent("child2", "a report")),
    ];
    let child = |lines| about(Harness::Agy, at, lines).unwrap();
    for lines in [&lines[..3], &lines[..], &lines[1..], &lines[2..]] {
        assert_eq!(child(lines).parent.as_deref(), Some("parent1"));
    }
    assert_eq!(
        child(&lines).started,
        Timestamp::parse("2026-01-02T03:04:00Z")
    );
    assert_eq!(child(&lines[4..]).parent, None);
    let own = [lines[0].clone(), request(1, "hi"), lines[3].clone()];
    assert_eq!(child(&own).parent, None);
}

#[test]
fn pi_a_turn_comes_out_whole_and_in_order() {
    let sections = json!({ "preamble": "You are", "cwd": "/work", "skills": null });
    let nested = json!({ "complete": true, "calls": [
        { "id": "n1", "name": "mcp__box__find", "status": "ok", "arguments": { "q": 1 } },
    ] });
    let blocks = json!([
        { "type": "thinking", "thinking": "Hm.", "thinkingSignature": "zz" },
        says("I look"),
        { "type": "toolCall", "id": "c1", "name": "codemode", "arguments": { "code": "x" } },
    ]);
    let lines = [
        pi_header(),
        json!({ "type": "model_change", "id": "e0", "parentId": null, "modelId": "m" }),
        pi(
            "e1",
            Some("e0"),
            json!({ "role": "system", "content": "", "sections": sections }),
        ),
        pi(
            "e2",
            Some("e1"),
            json!({ "role": "user", "content": "Look" }),
        ),
        pi(
            "e3",
            Some("e2"),
            json!({ "role": "assistant", "content": blocks }),
        ),
        pi(
            "e4",
            Some("e3"),
            json!({
                "role": "toolResult", "toolCallId": "c1", "toolName": "codemode", "isError": true,
                "content": [says("a"), { "type": "image", "data": "zz" }, says("b")],
                "nestedCalls": nested,
            }),
        ),
        pi(
            "e5",
            Some("e4"),
            json!({
                "role": "bashExecution", "command": "ls", "output": "f", "exitCode": 0,
            }),
        ),
        json!({ "type": "custom_message", "id": "e6", "parentId": "e5", "content": "put in" }),
        json!({ "type": "compaction", "id": "e7", "parentId": "e6", "summary": "In short" }),
    ];
    assert_eq!(
        told(Harness::Pi, &lines),
        [
            (3, System, text("You are\n/work")),
            (4, User, text("Look")),
            (5, Agent, thought("Hm.")),
            (5, Agent, text("I look")),
            (5, Agent, call("c1", "codemode", r#"{"code":"x"}"#)),
            (6, Agent, call("n1", "mcp__box__find", r#"{"q":1}"#)),
            (6, Agent, result("c1", "codemode", "a\nb", true)),
            (7, User, call(None, "bash", r#"{"command":"ls"}"#)),
            (7, Agent, result(None, "bash", "f", false)),
            (8, System, text("put in")),
            (9, System, text("In short")),
        ]
    );
    let about = about(Harness::Pi, "/p/x_s1.jsonl", &lines).unwrap();
    assert_eq!((about.session.as_str(), about.parent), ("s1", None));
    assert_eq!(about.folder.as_deref(), Some(Path::new("/work")));
    assert_eq!(about.started, Timestamp::parse(TIME));
}

#[test]
fn pi_an_answer_that_failed_says_why() {
    let failed = |content: Value| {
        let error = json!({ "role": "assistant", "content": content, "stopReason": "error",
            "errorMessage": "429 Too Many Requests" });
        told(Harness::Pi, &[pi("a", None, error)])
    };
    let why = || (1, System, text("429 Too Many Requests"));
    assert_eq!(failed(json!([])), [why()]);
    assert_eq!(failed(json!([says("I")])), [(1, Agent, text("I")), why()]);
    let odd = json!({ "content": { "new": "x" }, "role": "assistant" });
    assert_eq!(
        told(Harness::Pi, &[pi("a", None, odd)]),
        [(1, System, unknown(&["x", "assistant"]))]
    );
    let system = json!({ "role": "system", "content": "Rules", "sections": {} });
    assert_eq!(
        told(Harness::Pi, &[pi("a", None, system)]),
        [(1, System, text("Rules"))]
    );
}

#[test]
fn pi_going_elsewhere_in_the_tree_gives_up_what_was_behind_it() {
    let lines = [
        pi_header(),
        pi_says("a", None, "user", "one"),
        pi_says("b", Some("a"), "assistant", "1"),
        pi_says("c", Some("b"), "user", "two"),
        json!({ "type": "branch_summary", "id": "d", "parentId": "a", "summary": "left" }),
        pi_says("e", Some("d"), "user", "other"),
        // Back to the branch that was left.
        pi_says("f", Some("c"), "user", "two again"),
        pi_says("g", None, "user", "from the beginning"),
        pi_says("h", Some("nowhere"), "user", "x"),
    ];
    let events = told(Harness::Pi, &lines).into_iter();
    let rewinds: Vec<_> = events
        .filter_map(|(line, _, what)| match what {
            What::Rewound { from } => Some((line, from)),
            _ => None,
        })
        .collect();
    assert_eq!(rewinds, [(5, 3), (7, 5), (8, 2)]);
}

/// Real rewinds, made by a person's keys and recorded.
#[test]
fn recorded_rewinds_are_found_at_their_lines() {
    let agy = "/b/s1/.system_generated/logs/transcript_full.jsonl";
    for (file, harness, at, expected) in [
        (
            "claude-rewound-0",
            Harness::Claude,
            "/p/-w/s1.jsonl",
            Some((13, 9)),
        ),
        ("agy-rewound-0", Harness::Agy, agy, Some((5, 3))),
        ("pi-rewound-0", Harness::Pi, "/p/s1.jsonl", Some((9, 7))),
        // It begins a new file.
        ("codex-rewound-0", Harness::Codex, "/p/s1.jsonl", None),
        ("codex-rewound-1", Harness::Codex, "/p/s1.jsonl", None),
    ] {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history");
        let lines = fs::read_to_string(folder.join(format!("{file}.jsonl"))).unwrap();
        let mut reader = Reader::new(harness, Path::new(at)).unwrap();
        let events: Vec<_> = lines.lines().flat_map(|line| reader.read(line)).collect();
        let rewinds = events.iter().filter_map(|event| match event.what {
            What::Rewound { from } => Some((event.line, from)),
            _ => None,
        });
        assert_eq!(
            rewinds.collect::<Vec<_>>(),
            Vec::from_iter(expected),
            "{file}"
        );
        let answers = events.iter().filter(|event| {
            event.source == Agent
                && matches!(&event.what, What::Text(text) if text.starts_with("ANSWER-"))
        });
        let count = if file == "codex-rewound-1" { 1 } else { 3 };
        let count = if file == "codex-rewound-0" { 2 } else { count };
        assert_eq!(answers.count(), count, "{file}");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.what, What::Unknown(_))),
            "{file}"
        );
    }
}

/// `onod` types it ahead of the message, between the lines that mark a delivery.
#[test]
fn an_assignment_ahead_of_a_prompt_is_not_the_persons() {
    let block = assignment_text(
        &Assignment {
            role: Role::Worker,
            project_id: Some("p1".into()),
            project_name: Some("Box".into()),
            instructions: "Be quick.".into(),
            revision: 3,
        },
        Some("mcp__ono_report__report_status"),
    );
    let marked = |inside: &str| format!("[ono 0123456789ab]\n{inside}\n[/ono 0123456789ab]");
    let typed = marked(&format!("{block}\nLook"));
    for harness in HARNESSES {
        let line = |words: &str| match harness {
            Harness::Claude => prompt("u", None, words),
            Harness::Codex => message("user", words),
            Harness::Agy => request(0, words),
            Harness::Pi => pi_says("a", None, "user", words),
        };
        let block = block.strip_suffix('\n').unwrap_or(&block);
        let events = told(harness, &[line(&typed)]);
        let [(1, System, What::Text(ahead)), rest] = events.as_slice() else {
            panic!("{harness:?}: {events:?}");
        };
        assert_eq!(ahead.trim_end(), block, "{harness:?}");
        assert_eq!(rest, &(1, User, text(&marked("Look"))), "{harness:?}");
        // A person who only quotes it said it.
        let quoted = format!("What is this?\n{block}");
        let events = told(harness, &[line(&quoted)]);
        assert_eq!(events, [(1, User, text(&quoted))], "{harness:?}");
    }
}

#[test]
fn each_event_has_the_time_of_its_line() {
    for harness in HARNESSES {
        let line = |nth: u64, time: &str| match harness {
            Harness::Claude => entry(
                "system",
                "y",
                None,
                json!({ "content": "x", "timestamp": time }),
            ),
            Harness::Codex => {
                let mut line = message("developer", "x");
                line["timestamp"] = json!(time);
                line
            }
            Harness::Agy => step(
                nth,
                "CHECKPOINT",
                json!({ "content": "x", "created_at": time }),
            ),
            Harness::Pi => json!({ "type": "custom_message", "content": "x", "timestamp": time }),
        };
        let events = read(harness, &[line(0, "2026-01-02T03:04:05Z"), line(1, "soon")]);
        let times: Vec<_> = events.iter().map(|event| event.time).collect();
        assert_eq!(
            times,
            [Timestamp::parse("2026-01-02T03:04:05Z"), None],
            "{harness:?}"
        );
        assert!(times[0].is_some());
    }
}

#[test]
fn what_no_reader_understands_is_kept_and_counted() {
    for harness in HARNESSES {
        let new = json!({ "type": "brand-new", "a": ["x", 1, { "b": "y" }], "c": null });
        assert_eq!(
            told(harness, &[new, json!(["z"]), json!(7)]),
            [
                (1, System, unknown(&["brand-new", "x", "y"])),
                (2, System, unknown(&["z"])),
                (3, System, unknown(&[])),
            ],
            "{harness:?}"
        );
    }
    // Only the part that is new, beside what is known.
    let new = json!({ "type": "hologram", "data": "x" });
    let blocks = json!([says("a"), new]);
    let mut claude = answer("a", "u", says("a"));
    claude["message"]["content"] = blocks.clone();
    let pi = pi("a", None, json!({ "role": "assistant", "content": blocks }));
    for (harness, line) in [(Harness::Claude, claude), (Harness::Pi, pi)] {
        let expected = [
            (1, Agent, text("a")),
            (1, System, unknown(&["hologram", "x"])),
        ];
        assert_eq!(told(harness, &[line]), expected);
    }
    let item = completed(json!({ "type": "Hologram", "id": "h" }));
    let events = told(Harness::Codex, &[item]);
    assert!(
        matches!(&events[..], [(1, System, What::Unknown(all))] if all.contains(&"Hologram".into()))
    );
}

/// A line keeps its number, whatever the ones before it were.
#[test]
fn a_line_without_events_still_counts() {
    let deep = "[".repeat(200_000);
    let nested = format!("{}{}", "[".repeat(5_000), "]".repeat(5_000));
    let gap = r#"{"recalld":{"gap":"too long","bytes":20000000}}"#;
    let odd = [
        "",
        " ",
        "{",
        "nul",
        "{\"type\":\"user\"",
        "\u{0}",
        "é",
        gap,
        &deep,
        &nested,
    ];
    for harness in HARNESSES {
        let mut reader = reader(harness);
        for line in odd {
            assert_eq!(reader.read(line), [], "{harness:?}");
        }
        let events = reader.read("[\"x\"]");
        assert_eq!(events[0].line, odd.len() as u64 + 1);
    }
}

/// Some lines of each harness, with all that a reader looks into.
fn samples(harness: Harness) -> Vec<Value> {
    match harness {
        Harness::Claude => {
            let mut result = returned("r", "a", "c", json!([says("x"), { "type": "image" }]));
            result["toolUseResult"] = json!({ "persistedOutputPath": "/a/b.txt" });
            result["hostContent"] = json!([{ "tool_use_id": "c", "content": "x" }]);
            let queued =
                json!({ "type": "queued_command", "prompt": "x", "origin": { "kind": "human" } });
            let polled =
                json!({ "type": "poll_events", "envelopes": ["<event kind=\"repl-eval\">x"] });
            let file = json!({ "attachment": { "type": "file", "content": "x" },
                "rendered": [{ "content": [says("x")] }] });
            vec![
                prompt("u", None, "x"),
                answer("a", "u", uses("c", "Bash", json!({ "command": "ls" }))),
                result,
                answer("b", "r", says("x")),
                entry(
                    "attachment",
                    "q",
                    Some("b"),
                    json!({ "attachment": queued }),
                ),
                entry(
                    "attachment",
                    "p",
                    Some("q"),
                    json!({ "attachment": polled }),
                ),
                entry("attachment", "f", Some("p"), file),
                entry(
                    "system",
                    "s",
                    Some("f"),
                    json!({ "subtype": "x", "content": "x" }),
                ),
                prompt("v", Some("u"), "y"),
            ]
        }
        Harness::Codex => vec![
            codex(
                "session_meta",
                json!({
                    "id": "s1", "timestamp": TIME, "cwd": "/w", "git": { "branch": "b" },
                    "source": { "subagent": { "thread_spawn": { "parent_thread_id": "p" } } },
                    "base_instructions": { "text": "x" },
                }),
            ),
            message("user", "x"),
            user_item("x"),
            response(
                json!({ "type": "function_call", "call_id": "c", "name": "n",
                "namespace": "mcp__a", "arguments": "{}" }),
            ),
            completed(
                json!({ "type": "McpToolCall", "id": "c", "server": "a", "tool": "n",
                "arguments": {}, "status": "completed",
                "result": { "content": [says("x")], "structuredContent": {} } }),
            ),
            response(json!({ "type": "function_call_output", "call_id": "c",
                "output": "{\"output\":\"x\",\"metadata\":{\"exit_code\":0}}" })),
            completed(
                json!({ "type": "CommandExecution", "id": "d", "command": ["ls"],
                "cwd": "/", "status": "failed", "exit_code": 1, "aggregated_output": "x" }),
            ),
            completed(
                json!({ "type": "WebSearch", "id": "w", "action": { "query": "q" },
                "results": [{ "title": "t" }] }),
            ),
            completed(json!({ "type": "Reasoning", "summary_text": ["x"], "raw_content": [] })),
            codex(
                "realtime_item",
                json!({ "type": "transcript_segment", "role": "user", "text": "x" }),
            ),
            codex("compacted", json!({ "message": "x" })),
        ],
        Harness::Agy => vec![
            step(0, "SYSTEM_MESSAGE", json!({ "content": sent("abc", "x") })),
            request(1, "x"),
            step(
                2,
                "PLANNER_RESPONSE",
                json!({ "content": "x", "thinking": "x", "tool_calls": [
                { "name": "call_mcp_tool",
                    "args": { "ServerName": "a", "ToolName": "b", "Arguments": {} } },
            ] }),
            ),
            step(
                3,
                "GENERIC",
                json!({ "content": "Created At: x\ny", "exit_code": 1 }),
            ),
            request(1, "y"),
            step(2, "ERROR_MESSAGE", json!({ "error": "x" })),
        ],
        Harness::Pi => vec![
            pi_header(),
            pi(
                "a",
                None,
                json!({ "role": "system", "content": "x", "sections": { "a": "x" } }),
            ),
            pi_says("b", Some("a"), "user", "x"),
            pi(
                "c",
                Some("b"),
                json!({ "role": "assistant", "content": [
                { "type": "toolCall", "id": "c", "name": "n", "arguments": {} },
                { "type": "thinking", "thinking": "x" },
            ] }),
            ),
            pi(
                "d",
                Some("c"),
                json!({ "role": "toolResult", "toolCallId": "c", "toolName": "n",
                "content": [says("x")], "nestedCalls": { "calls": [{ "id": "n", "name": "m" }] } }),
            ),
            pi(
                "e",
                Some("a"),
                json!({ "role": "bashExecution", "command": "x", "exitCode": 1 }),
            ),
            json!({ "type": "compaction", "id": "f", "parentId": "e", "summary": "x" }),
        ],
    }
}

/// Every place in a value, as a JSON pointer.
fn places(value: &Value, at: String, all: &mut Vec<String>) {
    let inner: Vec<_> = match value {
        Value::Array(values) => (0..values.len()).map(|nth| nth.to_string()).collect(),
        Value::Object(fields) => fields.keys().cloned().collect(),
        _ => vec![],
    };
    for name in inner {
        let place = format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"));
        if let Some(value) = value.pointer(&place[at.len()..]) {
            places(value, place, all);
        }
    }
    all.push(at);
}

/// Each value of each line is once each kind of JSON, among sound lines before and behind.
#[test]
fn a_value_of_another_type_is_never_more_than_not_understood() {
    let odd = [
        json!(null),
        json!(true),
        json!(-1),
        json!(1e300),
        json!(u64::MAX),
        json!(""),
        json!("é<\n"),
        json!([]),
        json!([[null, "x"], 3]),
        json!({}),
        json!({ "type": "x", "text": 5 }),
    ];
    for harness in HARNESSES {
        let lines = samples(harness);
        let last = lines.len() as u64 + 1;
        for (nth, line) in lines.iter().enumerate() {
            let mut all = vec![];
            places(line, String::new(), &mut all);
            for (place, value) in all.iter().flat_map(|p| odd.iter().map(move |v| (p, v))) {
                let mut lines = lines.clone();
                *lines[nth].pointer_mut(place).unwrap() = value.clone();
                lines.push(json!(["end"]));
                let events = read(harness, &lines);
                let numbers: Vec<_> = events.iter().map(|event| event.line).collect();
                assert!(numbers.is_sorted(), "{harness:?} {place} {value}");
                assert_eq!(numbers.last(), Some(&last), "{harness:?} {place} {value}");
                for event in &events {
                    if let What::Rewound { from } = event.what {
                        assert!(
                            (1..event.line).contains(&from),
                            "{harness:?} {place} {value}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_line_that_is_cut_off_gives_nothing_and_harms_nothing() {
    for harness in HARNESSES {
        let lines = samples(harness);
        let whole = read(harness, &lines);
        let sound: Vec<_> = lines.iter().map(Value::to_string).collect();
        assert!(!whole.is_empty());
        for (nth, line) in sound.iter().enumerate() {
            for (cut, _) in line.char_indices() {
                let mut reader = reader(harness);
                for before in &sound[..nth] {
                    reader.read(before);
                }
                assert_eq!(reader.read(&line[..cut]), [], "{harness:?} {nth} {cut}");
                // What comes behind it is still read.
                assert_eq!(reader.read("[\"x\"]")[0].line, nth as u64 + 2);
            }
        }
    }
}

/// Each of these would take minutes if a line had to look at all those before it.
#[test]
fn many_rewinds_and_copies_stay_cheap() {
    const MANY: u64 = 30_000;
    let last = |harness, first: Value, line: &dyn Fn(u64) -> Value| {
        let mut reader = reader(harness);
        reader.read(&first.to_string());
        let lines = (0..MANY).map(|nth| line(nth).to_string());
        lines.map(|line| reader.read(&line)).last().unwrap()
    };
    let rewound = |events: Vec<Event>| events[0].what.clone();
    let id = |nth: u64| format!("n{nth}");
    let claude = |nth| prompt(&id(nth), Some("u"), "x");
    let events = last(Harness::Claude, prompt("u", None, "x"), &claude);
    assert_eq!(rewound(events), What::Rewound { from: 2 });
    let tree = |nth| pi_says(&id(nth), Some("a"), "user", "x");
    let events = last(Harness::Pi, pi_says("a", None, "user", "x"), &tree);
    assert_eq!(rewound(events), What::Rewound { from: 2 });
    let events = last(Harness::Agy, request(0, "x"), &|nth| {
        request(1 + nth % 2, "x")
    });
    assert_eq!(rewound(events), text("x"));
    let events = last(Harness::Codex, user_item("x"), &|_| {
        message("assistant", "x")
    });
    assert_eq!(rewound(events), text("x"));
}

/// Fails if it takes longer than 20 seconds. What takes linear time is done in one or two,
/// also in a debug build.
fn soon<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    let thread = thread::spawn(move || done.send(work()));
    match wait.recv_timeout(Duration::from_secs(20)) {
        Ok(value) => value,
        Err(RecvTimeoutError::Timeout) => panic!("{what}: not done in 20 seconds"),
        Err(RecvTimeoutError::Disconnected) => panic!("{what}: {:?}", thread.join()),
    }
}

/// One line can have all that a line may have, so it must not look through itself for each
/// part of it.
#[test]
fn one_line_with_many_results_stays_cheap() {
    const MANY: usize = 30_000;
    let results = |of: &dyn Fn(usize) -> String| {
        let block = |nth| json!({ "type": "tool_result", "tool_use_id": of(nth), "content": "" });
        let mut line = returned("r", "a", "c", json!(""));
        line["message"]["content"] = (0..MANY).map(block).collect();
        line
    };
    let host = |nth: usize| json!({ "tool_use_id": format!("b{nth}"), "content": "x" });
    let mut unmatched = results(&|nth| format!("a{nth}"));
    unmatched["hostContent"] = (0..MANY).map(host).collect();
    let mut backwards = results(&|nth| format!("b{}", MANY - 1 - nth));
    backwards["hostContent"] = (0..MANY).map(host).collect();
    let mut long_path = results(&|nth| format!("a{nth}"));
    long_path["toolUseResult"] = json!({ "persistedOutputPath": "x".repeat(14 << 20) });
    for (what, line, text) in [
        ("results that are not beside the message", unmatched, ""),
        ("results in another order", backwards, "x"),
        ("many results and one long path", long_path, ""),
    ] {
        let line = line.to_string();
        let events = soon(what, move || reader(Harness::Claude).read(&line));
        assert_eq!(events.len(), MANY, "{what}");
        for event in events {
            assert!(
                matches!(&event.what, What::Result { text: all, .. } if all == text),
                "{what}: {event:?}"
            );
        }
    }
}

/// Or a small line would give an event for each of its parts, all of them with the same
/// long text.
#[test]
fn no_text_of_a_line_comes_out_many_times() {
    let size = |events: &[Event]| format!("{events:?}").len();
    let long = "x".repeat(100_000);
    let block = json!({ "type": "tool_result", "tool_use_id": "c", "content": "" });
    let many = vec![block; 100];
    let mut line = returned("r", "a", "c", json!(""));
    line["message"]["content"] = json!(many);
    line["hostContent"] = json!([{ "tool_use_id": "c", "content": long }]);
    let events = read(Harness::Claude, &[line]);
    assert_eq!(events.len(), 100);
    assert!(size(&events) < 2 * long.len());

    let mut line = answer("a", "u", uses("c", &long, json!({})));
    let blocks = line["message"]["content"].as_array_mut().unwrap();
    blocks.extend(many);
    let events = read(Harness::Claude, &[line]);
    assert_eq!(events.len(), 101);
    assert!(size(&events) < long.len());

    let call = json!({ "type": "function_call", "call_id": "c", "name": long, "arguments": "" });
    let output = json!({ "type": "function_call_output", "call_id": "c", "output": "x" });
    let mut lines = vec![response(call)];
    lines.extend(vec![response(output); 100]);
    let events = read(Harness::Codex, &lines);
    assert_eq!(events.len(), 101);
    assert!(size(&events) < long.len());
}
