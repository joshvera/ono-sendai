// Freeze byte ranges from the two unmodified redactors for shallow checkouts.
// Run under heavy from the repository root. Review the resulting fixture in
// target/redaction-baselines before copying it beside monotonic.rs.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve("target/redaction-baselines");
const src = "crates/ono-harnesses/src/history/redact";
const put = (file, data) => writeFileSync(resolve(root, file), data);
for (const [name, rev, files] of [
  ["shipped", "8b17a2fec87873540a66d157eb0ab0f5540e999d", ["more"]],
  ["reviewed", "1e81ebe51ab6cd9bddde8ff3039f5db0aeaf00c6", ["more", "known", "line"]],
]) {
  const read = path => execFileSync("git", ["show", rev + ":" + path], { encoding: "utf8" });
  mkdirSync(resolve(root, "src", name), { recursive: true });
  for (const file of files) put("src/" + name + "/" + file + ".rs", read(src + "/" + file + ".rs"));
  const observer = name === "shipped" ? `
pub fn text_mask(t: &str) -> Vec<bool> {
    let mut hidden = vec![false; t.len()];
    for s in spans(t) { hidden[s.from..s.to].fill(true); }
    hidden
}` : "pub mod monotonic;";
  put("src/" + name + ".rs", read(src + ".rs") + "\n" + observer + "\n");
}
put("src/reviewed/monotonic.rs", readFileSync(src + "/monotonic.rs"));
put("src/corpus.rs", readFileSync(src + "/corpus.rs"));
put("Cargo.lock", readFileSync("Cargo.lock"));
put("Cargo.toml", `[package]
name = "redaction-baselines"
version = "0.0.0"
edition = "2024"
[workspace]
[dependencies]
serde = "1"
serde_json = { version = "1", features = ["float_roundtrip", "preserve_order"] }
`);
put("src/main.rs", String.raw`
#![allow(dead_code)]
mod shipped;
mod reviewed;
mod corpus;
use corpus::Input;
use reviewed::monotonic;

fn ranges(mask: Vec<bool>) -> String {
    let mut from = None;
    let mut ranges = Vec::new();
    for (i, hidden) in mask.into_iter().chain([false]).enumerate() {
        if hidden {
            from.get_or_insert(i);
        } else if let Some(start) = from.take() {
            ranges.push(format!("{start}-{i}"));
        }
    }
    ranges.join(",")
}

fn main() {
    for case in corpus::corpus() {
        let (old, prior) = match case {
            Input::Text(t) => (shipped::text_mask(&t), monotonic::text_mask(&t)),
            Input::Lines(lines) => (vec![], monotonic::session_mask(&lines)),
        };
        println!("{}|{}", ranges(old), ranges(prior));
    }
}
`);
const output = execFileSync("cargo", ["run", "--quiet", "--offline"], {cwd: root, encoding: "utf8"});
const rows = [];
for (const ranges of output.trimEnd().split("\n")) {
  if (rows.at(-1)?.ranges === ranges) rows.at(-1).n++;
  else rows.push({ n: 1, ranges });
}
put("baselines.txt", rows.map(({ n, ranges }) => n + " " + ranges + "\n").join(""));
