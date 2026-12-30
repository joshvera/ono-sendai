//! What a full reader keeps in memory. It is a test of its own, since it counts all that the
//! program allocates.
use ono_harnesses::{event::Harness, history::full::Reader};
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Counts;
static HELD: AtomicUsize = AtomicUsize::new(0);

// Sound, since it only passes on what `System` does. The provided `realloc` uses these two.
unsafe impl GlobalAlloc for Counts {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counts = Counts;

/// The model and the tools choose them, and a reader goes through a whole transcript.
#[test]
fn a_reader_does_not_keep_long_ids_and_names() {
    let long = "x".repeat(100_000);
    let claude = |nth: usize| {
        let call = json!({ "type": "tool_use", "id": format!("{nth}{long}"), "name": long });
        json!({ "type": "assistant", "uuid": format!("{nth}{long}"),
            "message": { "role": "assistant", "content": [call] } })
    };
    let codex = |nth: usize| {
        json!({ "type": "response_item", "payload": { "type": "function_call",
            "call_id": format!("{nth}{long}"), "name": long, "arguments": "{}" } })
    };
    let agy = |nth: usize| {
        let calls = [json!({ "name": long, "args": {} })];
        json!({ "type": "PLANNER_RESPONSE", "step_index": nth, "tool_calls": calls })
    };
    let pi = |nth: usize| {
        let call = json!({ "type": "toolCall", "id": format!("{nth}{long}"), "name": long });
        json!({ "type": "message", "id": format!("{nth}{long}"), "parentId": null,
            "message": { "role": "assistant", "content": [call] } })
    };
    let mut kept = vec![];
    for (harness, at, line) in [
        (
            Harness::Claude,
            "/p/-w/s1.jsonl",
            &claude as &dyn Fn(usize) -> _,
        ),
        (Harness::Codex, "/c/x.jsonl", &codex),
        (
            Harness::Agy,
            "/b/s1/.system_generated/logs/transcript_full.jsonl",
            &agy,
        ),
        (Harness::Pi, "/p/x.jsonl", &pi),
    ] {
        let mut reader = Reader::new(harness, Path::new(at)).unwrap();
        let before = HELD.load(Relaxed);
        for nth in 0..50 {
            assert!(!reader.read(&line(nth).to_string()).is_empty());
        }
        kept.push((harness, HELD.load(Relaxed).saturating_sub(before)));
    }
    let is_little = |(_, bytes): &(Harness, usize)| *bytes < 1_000_000;
    assert!(kept.iter().all(is_little), "in bytes: {kept:?}");
}
