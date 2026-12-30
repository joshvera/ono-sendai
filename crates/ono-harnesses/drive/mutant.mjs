// Compile an isolated copy of ono-harnesses with one fault in it, and run its adapter for
// specs/assignment-block.spock. The checkout stays as it is.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";

const files = {
  context: "crates/ono-harnesses/src/context.rs",
  history: "crates/ono-harnesses/src/history/mod.rs",
  agy: "crates/ono-harnesses/src/agy.rs",
};
// [module, unique expression, replacement]
const rules = {
  // The escape.
  a_close_is_not_escaped: ["context", "let name = name.strip_prefix('/').unwrap_or(name).trim_start();", ""],
  an_open_is_not_escaped: ["context", "let is_ours = name\n", "let is_ours = after.trim_start().starts_with('/') && name\n"],
  capitals_are_not_escaped: ["context", "name.eq_ignore_ascii_case(NAME)", "name == NAME"],
  spaces_are_not_escaped: ["context", ".unwrap_or(name).trim_start();", ".unwrap_or(name);"],
  // History.
  a_quote_is_cut_out_anywhere: ["context", "None => prompt.to_owned(),", "None => prompt.match_indices('<').find_map(|(at, _)| Some(format!(\"{}{}\", &prompt[..at], behind_block(&prompt[at..])?))).unwrap_or_else(|| prompt.to_owned()),"],
  a_quote_behind_the_block_goes_too: ["context", "Some(message) => format!(\"{marker}{message}\"),", "Some(message) => format!(\"{marker}{}\", without_assignment(message)),"],
  the_marker_hides_the_block: ["context", "let (marker, text) = split_marker(prompt);\n    match", "let (marker, text) = (\"\", prompt);\n    match"],
  an_unclosed_quote_takes_the_rest: ["context", "body.split_once(&close)?", "body.split_once(&close).unwrap_or_default()"],
  any_tag_closes: ["context", "let (_, rest) = body.split_once(&close)?;", "let (_, rest) = body.split_once(&close[..close.find(' ').unwrap_or(close.len() - 1)])?;\n    let (_, rest) = rest.split_once('>')?;"],
  an_old_block_is_shown: ["context", "None => (format!(\"\\n</{NAME}>\"), rest),", "None => return None,"],
  an_answer_loses_its_quote: ["history", "self.said(at, nth, &text, |text|", "self.said(at, nth, &without_assignment(&text), |text|"],
  an_aside_keeps_its_block: ["history", "self.said(at, 0, &without_assignment(&text), |text|", "self.said(at, 0, &text, |text|"],
  // `agy`.
  a_mention_counts: ["agy", "is_typed_with_assignment(prompt)", "prompt.contains(\"<ono-assignment\")"],
  a_prompt_without_the_marker_counts: ["context", "!marker.is_empty() && behind_block(text).is_some()", "marker.len() < usize::MAX && behind_block(text).is_some()"],
  any_system_message_counts: ["agy", "added_by_hook(content).is_some_and(is_assignment)", "added_by_hook(content).is_some_and(is_assignment) || content.contains(\"<ono-assignment\")"],
};

process.chdir(resolve(import.meta.dirname, "../../.."));
const fault = process.argv[2];
if (!Object.hasOwn(rules, fault)) throw new Error("unknown fault: " + fault);
const [moduleName, before, after] = rules[fault];
// Cargo tells workspace members apart by their relative paths, so each copy needs a name of its own.
const root = resolve("target/ono-harnesses-drive/isolated", fault);
const name = "harnesses-" + fault;
const example = "block_" + fault;
const crate = "crates/ono-harnesses";
const read = path => readFileSync(path, "utf8");
function put(path, data) {
  const to = resolve(root, path);
  mkdirSync(dirname(to), { recursive: true });
  if (!existsSync(to) || read(to) !== data) writeFileSync(to, data);
}
put("Cargo.toml", read("Cargo.toml").replace(/^members = .*$/m, `members = ["${crate}"]`));
put("Cargo.lock", read("Cargo.lock"));
put(crate + "/Cargo.toml", read(crate + "/Cargo.toml")
  .replace('name = "ono-harnesses"', `name = "${name}"`)
  .replaceAll('"../ono-', '"' + resolve("crates") + "/ono-") + '\n[lib]\nname = "ono_harnesses"\n');
for (const entry of readdirSync(crate + "/src", { recursive: true, withFileTypes: true })) {
  if (!entry.isFile()) continue;
  const path = entry.parentPath + "/" + entry.name;
  let source = read(path);
  if (path === files[moduleName]) {
    if (source.split(before).length !== 2) throw new Error("stale mutation: " + fault);
    source = source.replace(before, () => after);
  }
  put(path, source);
}
put(`${crate}/examples/${example}.rs`, read(crate + "/examples/assignment_block.rs"));
const run = spawnSync("cargo", ["run", "-q", "--offline", "--manifest-path", root + "/Cargo.toml",
  "--target-dir", resolve("target/ono-harnesses-drive/build"), "-p", name, "--example", example],
  { stdio: "inherit", env: { ...process.env, RUSTFLAGS: "-Awarnings" } });
process.exitCode = run.status ?? 1;
