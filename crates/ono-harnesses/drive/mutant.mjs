// Compile an isolated copy of ono-harnesses with one fault in it, and run its adapter for
// specs/assignment-block.spock, specs/codex-mcp.spock or specs/recalld.spock. The checkout stays as it is.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";

const files = {
  context: "crates/ono-harnesses/src/context.rs",
  history: "crates/ono-harnesses/src/history/mod.rs",
  agy: "crates/ono-harnesses/src/agy.rs",
  mcp: "crates/ono-harnesses/src/mcp.rs",
  redact: "crates/ono-harnesses/src/history/redact.rs",
  known: "crates/ono-harnesses/src/history/redact/known.rs",
  line: "crates/ono-harnesses/src/history/redact/line.rs",
  more: "crates/ono-harnesses/src/history/redact/more.rs",
};
// The modules whose faults another adapter has to notice.
const examples = { mcp: "codex_mcp", redact: "session_secrets", known: "session_secrets", line: "session_secrets", more: "session_secrets" };
const linked = "behind_block(text).unwrap_or(text).to_owned()";
const unlinked = "None => without_assignment(prompt.text),";
// [module, unique expression, replacement]
const rules = {
  // Treat literal strings anywhere in an inline server as addresses, including its environment.
  mcp_environment: ["mcp", "for member in items(body, ',') {", `if let [name] = fields {
            let server = servers.entry(name.clone()).or_default();
            server.addresses.extend(body.split("'").skip(1).step_by(2).map(str::to_owned));
        }
        for member in items(body, ',') {`],
  // The escape.
  a_close_is_not_escaped: ["context", "let name = name.strip_prefix('/').unwrap_or(name).trim_start();", ""],
  an_open_is_not_escaped: ["context", "let is_ours = name\n", "let is_ours = after.trim_start().starts_with('/') && name\n"],
  capitals_are_not_escaped: ["context", "name.eq_ignore_ascii_case(NAME)", "name == NAME"],
  spaces_are_not_escaped: ["context", ".unwrap_or(name).trim_start();", ".unwrap_or(name);"],
  // What a block is.
  an_open_in_a_sentence_counts: ["context", "open.strip_suffix(\"\\\">\")?.split_once(", "open.rsplit_once(\"\\\">\")?.0.split_once("],
  a_close_in_a_sentence_counts: ["context", "    rest.strip_prefix('\\n')\n", "    Some(rest.strip_prefix('\\n').unwrap_or(rest))\n"],
  any_tag_closes: ["context", "let rest = rest.strip_prefix(&format!(\"</{NAME}{nonce}>\"))?;", "let (_, rest) = rest.split_once('>')?;"],
  a_later_close_counts: ["context", "body.find(&format!(\"</{NAME}\"))?", "body.find(&format!(\"</{NAME}{nonce}>\"))?"],
  an_unclosed_quote_takes_the_rest: ["context", "let (inside, rest) = body.split_at(body.find(&format!(\"</{NAME}\"))?);", "let Some(at) = body.find(&format!(\"</{NAME}\")) else { return Some(\"\") };\n    let (inside, rest) = body.split_at(at);"],
  an_old_block_is_shown: ["context", "if !nonce.is_empty() {", "if nonce.is_empty() { return None; } else {"],
  // Where it is.
  a_quote_is_cut_out_anywhere: ["history", linked, "text.match_indices('<').find_map(|(at, _)| Some(format!(\"{}{}\", &text[..at], behind_block(&text[at..])?))).unwrap_or_else(|| text.to_owned())"],
  a_quote_behind_the_block_goes_too: ["history", linked, "behind_block(text).map_or(text, |text| behind_block(text).unwrap_or(text)).to_owned()"],
  a_quote_typed_by_hand_is_hidden: ["history", unlinked, "None => behind_block(&prompt.text).map(str::to_owned).unwrap_or_else(|| without_assignment(prompt.text.clone())),"],
  a_block_without_a_link_is_shown: ["history", unlinked, "None => prompt.text,"],
  markers_come_off_twice: ["history", linked, "behind_block(text).map_or_else(|| without_assignment(text.to_owned()), str::to_owned)"],
  any_brackets_are_a_marker: ["context", "if !has_ids && !is_hex(name, MARKER) {", "if name.is_empty() {"],
  a_marker_alone_is_enough: ["context", "has_ids && has_old_block", "has_old_block"],
  an_early_prompt_shows_its_block: ["context", "None if is_early() => rest,", ""],
  an_early_marker_takes_any_block: ["context", "has_ids && has_old_block", "has_ids"],
  an_answer_loses_its_quote: ["history", "self.said(at, nth, &text, |text|", "self.said(at, nth, &without_assignment(text), |text|"],
  an_aside_keeps_its_block: ["history", "self.said(at, 0, &without_assignment(text), |text|", "self.said(at, 0, &text, |text|"],
  // `agy`.
  a_mention_counts: ["agy", "is_typed_with_assignment(requested(content))", "content.contains(\"<ono-assignment\")"],
  a_quote_typed_by_hand_counts: ["agy", "is_typed_with_assignment(requested(content))", "is_typed_with_assignment(requested(content)) || behind_block(requested(content)).is_some()"],
  // What a session has named as secret.
  others_are_not_looked_for: ["redact", "let known = self.known.find(text);", "let known: Vec<Span> = vec![];"],
  any_word_is_for_all: ["known", "    has_digit(secret)\n        ||", "    !secret.is_empty()\n        ||"],
  a_placeholder_is_for_all: ["known", "(!is_usual(secret)\n            && ", "("],
  a_cache_key_is_skipped: ["redact", "if marks.is_empty() || text.len() < SHORTEST {", 'if marks.is_empty() || text.len() < SHORTEST || text.starts_with("cache key:") {'],
  a_port_is_not_a_password: ["more", "let run = &text[from..end];", "let run = &text[from..end]; if run.split('/').next().is_some_and(|s| s.parse::<u16>().is_ok()) { return; }"],
  the_first_at_ends_a_password: ["more", "rest.rsplit_once('@')", "rest.rsplit_once('@').filter(|_| false)"],
  a_later_login_is_skipped: ["more", "rest.rsplit_once('@')", "rest.rsplit_once('@').filter(|_| !text[..begin - 3].contains(\"://\"))"],
  a_port_swallows_the_next_login: ["more", "if from < end {", "if from < end && (first || text[..at].contains('@')) {"],
  ignores_the_header_field: ["more", "|| header.is_some_and", "|| false && header.is_some_and"],
  echoes_over_the_tag: ["redact", "|| is_assignment_marker(secret) ||", "||"],
  hides_the_block: ["line", "if kind == more::Field::Vague", "if false && kind == more::Field::Vague"],
  shares_the_last_slot: ["redact", "let budget = if vague {", 'let budget = if vague || rule == "named-secret" && self.vague.count == MOST {'],
  a_call_is_not_a_credential: ["line", "if marks.is_empty() || text.len() < SHORTEST {", "if marks.is_empty() || text.len() < SHORTEST || text.ends_with(')') {"],
  fields_have_no_name: ["line", "let Some(name) = self.name.map(end_of_name) else {", "let Some(name) = self.name.map(end_of_name).filter(|_| false) else {"],
  names_are_not_read: ["line", "                    if is_name {\n                        name = Some(raw);\n                    }", "                    if is_name {\n                        name = Some(raw);\n                        continue;\n                    }"],
  results_are_not_gathered: ["redact", "        self.gather(text, &marked(text));", "        let _ = text;"],
  an_ampersand_ends_a_value: ["more", "'&' if !is_in_url =>", "'&' if false =>"],
  one_less_is_kept: ["redact", "!prefix && budget.count == MOST)", "!prefix && budget.count == MOST - 1)"],
  one_more_is_kept: ["redact", "!prefix && budget.count == MOST)", "!prefix && budget.count == MOST + 1)"],
  nobody_hears_of_more: ["redact", "            self.has_more = true;\n", ""],
  one_value_counts_twice: ["redact", "Some(to) if self.known.has(&text[span.from..*to]) => {", "Some(to) if self.known.has(&text[span.from..*to]) && false => {"],
  any_system_message_counts: ["agy", "added_by_hook(content).and_then(behind_block).is_some()", "content.contains(\"<ono-assignment\")"],
};

process.chdir(resolve(import.meta.dirname, "../../.."));
const fault = process.argv[2];
if (!Object.hasOwn(rules, fault)) throw new Error("unknown fault: " + fault);
const [moduleName, before, after] = rules[fault];
// Cargo tells workspace members apart by their relative paths, so each copy needs a name of its own.
const root = resolve("target/ono-harnesses-drive/isolated", fault);
const name = "harnesses-" + fault;
const adapter = process.argv[3] === "secret_echoes" ? "secret_echoes" : examples[moduleName] ?? "assignment_block";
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
put(`${crate}/examples/${example}.rs`, read(`${crate}/examples/${adapter}.rs`));
const run = spawnSync("cargo", ["run", "-q", "--offline", "--manifest-path", root + "/Cargo.toml",
  "--target-dir", resolve("target/ono-harnesses-drive/build"), "-p", name, "--example", example],
  { stdio: "inherit", env: { ...process.env, RUSTFLAGS: "-Awarnings" } });
process.exitCode = run.status ?? 1;
