//! Runs the full readers over all transcripts of this machine, and says how many lines they
//! do not understand. It prints counts and the names of types, and no text.
//!
//! cargo run --release -p ono-harnesses --example read_transcripts [claude|codex|agy|pi]
use ono_harnesses::{
    event::Harness,
    history::full::{Reader, What},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

/// As `recalld` will do it: a longer line is stored without its text.
const LINE: usize = 16 * 1024 * 1024;
const THREADS: usize = 6;

type Counts = BTreeMap<String, u64>;

fn main() -> io::Result<()> {
    let home = PathBuf::from(env::var_os("HOME").ok_or_else(|| io::Error::other("no HOME"))?);
    let only = env::args().nth(1);
    for (name, harness, folders) in [
        ("claude", Harness::Claude, &[".claude/projects"][..]),
        (
            "codex",
            Harness::Codex,
            &[".codex/sessions", ".codex/archived_sessions"],
        ),
        ("agy", Harness::Agy, &[".gemini/antigravity-cli/brain"]),
        ("pi", Harness::Pi, &[".pi/agent/sessions"]),
    ] {
        if only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let mut files = vec![];
        for folder in folders {
            // The folder itself can be a link. Below it none is followed.
            if let Ok(folder) = fs::canonicalize(home.join(folder)) {
                find(&folder, &mut files)?;
            }
        }
        let begun = Instant::now();
        let counts = read_all(harness, &files);
        println!("{name}, {:.1?}", begun.elapsed());
        for (what, count) in counts {
            println!("  {count:>12} {what}");
        }
    }
    Ok(())
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            find(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn read_all(harness: Harness, files: &[PathBuf]) -> Counts {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut counts = Counts::new();
        while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            if let Err(error) = read(harness, path, &mut counts) {
                add(
                    &mut counts,
                    format!("files not read: {:?}", error.kind()),
                    1,
                );
            }
        }
        counts
    };
    thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|_| scope.spawn(work)).collect();
        let mut all = Counts::new();
        for thread in threads {
            for (what, count) in thread.join().expect("a reader panicked") {
                add(&mut all, what, count);
            }
        }
        all
    })
}

fn add(counts: &mut Counts, what: impl Into<String>, count: u64) {
    *counts.entry(what.into()).or_default() += count;
}

fn read(harness: Harness, path: &Path, counts: &mut Counts) -> io::Result<()> {
    let is_short = path.ends_with("logs/transcript.jsonl");
    if is_short && path.with_file_name("transcript_full.jsonl").exists() {
        add(counts, "files beside a full one", 1);
        return Ok(());
    }
    let Some(mut reader) = Reader::new(harness, path) else {
        add(counts, "files that are no transcript", 1);
        return Ok(());
    };
    if path.extension().is_some_and(|kind| kind == "zst") {
        let mut command = Command::new("zstd");
        let mut child = command
            .arg("-dcq")
            .arg(path)
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(unpacked) = child.stdout.take() {
            read_lines(&mut reader, BufReader::new(unpacked), counts)?;
        }
        child.wait()?;
    } else {
        read_lines(&mut reader, BufReader::new(File::open(path)?), counts)?;
    }
    add(counts, "files", 1);
    match reader.about() {
        None => add(counts, "about: no session", 1),
        Some(about) => {
            add(
                counts,
                "about: with a parent",
                about.parent.is_some().into(),
            );
            add(counts, "about: no folder", about.folder.is_none().into());
            add(
                counts,
                "about: no beginning",
                about.started.is_none().into(),
            );
        }
    }
    Ok(())
}

fn read_lines(reader: &mut Reader, mut file: impl BufRead, counts: &mut Counts) -> io::Result<()> {
    let mut line = vec![];
    loop {
        line.clear();
        let length = file.read_until(b'\n', &mut line)?;
        if line.pop_if(|last| *last == b'\n').is_none() {
            // Not finished yet, or the end.
            return Ok(());
        }
        add(counts, "lines", 1);
        add(counts, "bytes", length as u64);
        let text = str::from_utf8(&line).ok().filter(|text| text.len() <= LINE);
        let Some(text) = text else {
            add(counts, "lines too long or not UTF-8", 1);
            reader.read("");
            continue;
        };
        let events = reader.read(text);
        let mut is_unknown = false;
        for event in &events {
            let (kind, size) = match &event.what {
                What::Text(text) => ("text", text.len()),
                What::Reasoning(text) => ("reasoning", text.len()),
                What::Call { input, .. } => ("call", input.len()),
                What::Result { text, long, .. } => {
                    add(
                        counts,
                        "results with a long file",
                        (!long.is_empty()).into(),
                    );
                    add(counts, "long files that a result names", long.len() as u64);
                    ("result", text.len())
                }
                What::Rewound { .. } => ("rewound", 0),
                What::Unknown(texts) => {
                    is_unknown = true;
                    ("unknown", texts.iter().map(String::len).sum())
                }
            };
            add(counts, format!("events: {kind}, {:?}", event.source), 1);
            add(counts, format!("bytes of text: {kind}"), size as u64);
        }
        if is_unknown {
            add(counts, "lines not understood", 1);
            add(counts, format!("not understood: {}", shape(text)), 1);
        } else if events.is_empty() && serde_json::from_str::<Value>(text).is_err() {
            add(counts, "lines that are no JSON", 1);
        }
    }
}

/// The names of the types in it.
fn shape(line: &str) -> String {
    let line: Value = serde_json::from_str(line).unwrap_or_default();
    let mut names = vec![];
    for place in ["", "/payload", "/payload/item", "/attachment", "/message"] {
        let value = line.pointer(place);
        for name in ["type", "subtype", "role"] {
            let name = value.and_then(|value| value.get(name)?.as_str());
            names.extend(name.map(|name| name.chars().take(40).collect::<String>()));
        }
    }
    let blocks = line.pointer("/message/content").and_then(Value::as_array);
    for block in blocks.into_iter().flatten() {
        let name = block.get("type").and_then(Value::as_str);
        names.extend(name.map(|name| format!("[{}]", name.chars().take(40).collect::<String>())));
    }
    names.join(" ")
}
