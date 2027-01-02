//! Replay specs/nested-hooks.spock against the kernel paths of live processes.
//! Rename two copies of this example, never the programs they stand for.
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/family.rs"]
mod family;

use common::Directory;
use family::{Family, Terminal, hook_of, kin, run_as_kin};
use onod::{
    caller::{Caller, Refusal, Roots, session_of},
    process::ProcessIdentity,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
};

#[derive(Clone, Copy, Deserialize, Serialize)]
enum File {
    Agy,
    Old,
    Older,
    Empty,
    Text,
    Numerals,
    Prefix,
    Tail,
    Claude,
    ClaudeOld,
    Codex,
    CodexOld,
    Pi,
    PiOld,
    Node,
    Tool,
}

impl File {
    fn name(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Old => "agy.7.old",
            Self::Older => "agy.184467440737095516160.old",
            Self::Empty => "agy..old",
            Self::Text => "agy.7x.old",
            Self::Numerals => "agy.７.old",
            Self::Prefix => "agy-helper.7.old",
            Self::Tail => "agy.7.old.bak",
            Self::Claude => "claude",
            Self::ClaudeOld => "claude.7.old",
            Self::Codex => "codex",
            Self::CodexOld => "codex.7.old",
            Self::Pi => "pi",
            Self::PiOld => "pi.7.old",
            Self::Node => "node",
            Self::Tool => "tool",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String, args: [File; 1] },
    Quit,
}

#[derive(Serialize)]
enum Verdict {
    Own,
    Nested,
    OtherCodex,
}

#[derive(Serialize)]
struct State {
    outer: File,
    verdict: Verdict,
}

#[derive(Serialize)]
struct Answer {
    outcome: &'static str,
    state: State,
}

fn rename(process: ProcessIdentity, root: &Path, place: &str, file: File) -> io::Result<()> {
    let current = process
        .program()
        .filter(|path| path.starts_with(root))
        .ok_or(io::ErrorKind::NotFound)?;
    let next = root.join(place).join(file.name());
    fs::rename(current, &next)?;
    if process.program().as_ref() != Some(&next) {
        return Err(io::Error::other("kernel did not report the renamed file"));
    }
    Ok(())
}

fn main() -> io::Result<()> {
    if run_as_kin() {
        return Ok(());
    }
    let dir = Directory::create();
    let root = dir.0.canonicalize()?;
    fs::create_dir(root.join("inner"))?;
    fs::create_dir(root.join("outer"))?;
    let inner = kin(
        "inner",
        "script",
        Terminal::Inherited,
        vec![hook_of("inner")],
    );
    let shell = kin("shell", "zsh", Terminal::Inherited, vec![inner]);
    let tab = kin("tab", "claude", Terminal::None, vec![shell]);
    let family = Family::start(&dir.0, vec![tab], &[]);
    let process = |name| ProcessIdentity::of(family.pid(name)).ok_or(io::ErrorKind::NotFound);
    let inner = process("inner")?;
    let outer = process("tab")?;
    let hook = process("inner's hook")?;
    let roots = Roots::from([("tab".into(), outer)]);
    let mut previous = File::Agy;
    for line in io::stdin().lock().lines() {
        let verdict = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                previous = File::Agy;
                Verdict::Own
            }
            Request::Step { action, args } if action.rsplit("::").next() == Some("compare") => {
                let [first] = args;
                rename(inner, &root, "inner", first)?;
                rename(outer, &root, "outer", previous)?;
                previous = first;
                match session_of(&Caller::of(hook), &roots) {
                    Ok("tab") => Verdict::Own,
                    Err(Refusal::Nested) => Verdict::Nested,
                    Err(Refusal::OtherCodex) => Verdict::OtherCodex,
                    other => {
                        return Err(io::Error::other(format!("unexpected session: {other:?}")));
                    }
                }
            }
            Request::Step { action, .. } => return Err(io::Error::other(action)),
        };
        let answer = Answer {
            outcome: "took",
            state: State {
                outer: previous,
                verdict,
            },
        };
        println!("{}", serde_json::to_string(&answer)?);
    }
    Ok(())
}
