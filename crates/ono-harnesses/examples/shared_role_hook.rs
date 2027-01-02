//! Feed the assignments received over the Worker socket to the real Claude hook.
use ono_harnesses::{
    Claude, HarnessAdapter,
    event::{Assignment, Harness},
    report,
};
use serde::Deserialize;
use serde_json::Value;
use std::{error::Error, io};

#[derive(Deserialize)]
struct Recorded {
    event: String,
    payload: Value,
}

fn main() -> Result<(), Box<dyn Error>> {
    let claude = Claude::default();
    let startup = include_str!("../tests/fixtures/hooks-claude.jsonl")
        .lines()
        .next()
        .ok_or("missing Claude startup fixture")?;
    let recorded: Recorded = serde_json::from_str(startup)?;
    let hook = claude.parse_hook(&recorded.event, &serde_json::to_vec(&recorded.payload)?)?;
    let delivered: Vec<Assignment> = serde_json::from_reader(io::stdin().lock())?;
    for assignment in delivered {
        let reply = claude.project_context(&hook, &assignment, report::tool(Harness::Claude))?;
        println!("{}", std::str::from_utf8(&reply)?.trim());
    }
    Ok(())
}
