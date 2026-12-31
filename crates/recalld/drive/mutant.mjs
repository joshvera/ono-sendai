// Compile an isolated copy of recalld with one rule broken, and drive it for the shipped_… tests in specs/recalld.spock.
// The checkout stays as it is.
//
//   node crates/recalld/drive/mutant.mjs <fault> <model>
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const top = resolve(import.meta.dirname, "../../..");
const crate = "crates/recalld";

const clean = "parts::clean(&mut self.db, name, &mut memory.secrets)?;\n            poll(self, Point::Rewritten)?;";
const copies = "self.copy_new(&mut memory, name, group, missed, poll)?;";
const forgets = "self.sessions.remove(name);";
const gathers = "for &(source, result) in &sources {\n        gather(secrets, result, &contents(db, source)?);\n    }";
// Each is a list of [module, unique text, replacement]. The names are those of the tests, or of the rule if two tests share it.
const rules = {
  // Store
  compares_nothing: [["read", "hash.update(&buf[..n]);", ""]],
  stores_the_position_later: [
    ["copy", "let stamp = if finished { p.input.stamp } else { INCOMPLETE };", "$&\n            tx.commit()?;\n            poll(self, Point::Stored)?;\n            let tx = self.db.transaction()?;"],
    ["parts", "first + count == position + 1", "first + count >= position + 1"],
  ],
  goes_on_after_forgetting: [
    ["maintenance", forgets, "let _ = name;"],
    ["copy", "if self.forgotten(name)? {", "if !self.sessions.contains_key(name) && self.forgotten(name)? {"],
  ],
  has_two_writers: [["db", "lock.try_lock()\n        .map_err(|_| \"recalld directory is already locked\")?;", ""]],
  // Files
  compares_with_the_newest_source: [
    ["copy", "None => !s.name.ends_with(\".txt\") && scan.contains(s.position),", "None => sources.iter().all(|t| t.id <= s.id) && scan.contains(s.position),"],
    ["copy", "(!multiple || c.stamp == input.stamp)", "false"],
  ],
  makes_a_source_of_a_copy: [["copy", "if p.input.result.is_none()\n                && batch", "if false\n                && batch"]],
  // Cleans
  gathers_only_from_new_lines: [["copy", "&scan.text[..split],", "\"\","]],
  cleans_nothing_first: [["copy", "if came_back || fresh && !sources.is_empty() && (found || self.older(name)?) {", "if false {"]],
  remembers_what_was_not_stored: [
    ["copy", copies, "if let Err(e) = " + copies.replace("?;", "") + " {\n            self.sessions.insert(name.to_owned(), memory);\n            return Err(e);\n        }"],
    ["maintenance", "Err(e) if concerns_all(&e) => return Err(e),", "Err(e) if concerns_all(&e) => {\n                    self.sessions.insert(name, memory);\n                    return Err(e);\n                }"],
  ],
  marks_only_what_has_changed: [["parts", "params![RULES, source, RULES],", "params![RULES, -1, RULES],"]],
  // The transcript first, and the long results in another transaction.
  redacts_part_by_part: [
    ["parts", "pub(crate) fn clean(db: &mut Connection, name: &str, secrets: &mut Secrets) -> Result<usize> {", "pub(crate) fn clean(db: &mut Connection, name: &str, secrets: &mut Secrets, results: bool) -> Result<usize> {"],
    ["parts", gathers, gathers + "\n    let sources: Vec<_> = sources.into_iter().filter(|s| s.1 == results).collect();"],
    ["copy", clean, "if parts::has_transcript(&self.db, name)? {\n                parts::clean(&mut self.db, name, &mut memory.secrets, false)?;\n                poll(self, Point::Rewritten)?;\n            }\n            parts::clean(&mut self.db, name, &mut memory.secrets, true)?;\n            poll(self, Point::Rewritten)?;"],
    ["maintenance", "match parts::clean(&mut self.db, &name, &mut memory.secrets) {", "if parts::has_transcript(&self.db, &name)? {\n                parts::clean(&mut self.db, &name, &mut memory.secrets, false)?;\n                between(self)?;\n            }\n            match parts::clean(&mut self.db, &name, &mut memory.secrets, true) {"],
    ["parts", "fn contents(", "pub(crate) fn has_transcript(db: &Connection, name: &str) -> Result<bool> {\n    Ok(db.query_row(\"SELECT EXISTS(SELECT 1 FROM source f JOIN session s ON s.id=f.session WHERE s.name=? AND f.name NOT LIKE '%.txt')\", [name], |r| r.get(0))?)\n}\n\nfn contents("],
  ],
  removes_the_row_first: [["db", "PRAGMA foreign_keys=ON", "PRAGMA foreign_keys=OFF"]],
  answers_while_somebody_reads: [["maintenance", "while !self.checkpoint()? {", "while !self.checkpoint()? && false {"]],
  starts_with_the_old_log: [["maintenance", "self.pending_delete = false;\n        self.wait_for_checkpoint(&mut |_| Ok(()))", "self.pending_delete = false;\n        Ok(())"]],
  // Names
  passes_over_the_only_copy: [
    ["copy", "memory.settled.clear();", ""],
    ["copy", copies, "if let Err(e) = " + copies.replace("?;", "") + " {\n            let settled = std::mem::take(&mut memory.settled);\n            self.sessions.insert(name.to_owned(), Memory { settled, ..Memory::default() });\n            return Err(e);\n        }"],
  ],
  takes_a_shut_file_for_gone: [
    ["copy", "!memory.heard.contains(&s.id)\n", "false\n"],
    ["copy", ".any(|s| s.path == input.path && memory.heard.contains(&s.id)) =>", ".any(|_| true) =>"],
  ],
  cleans_nothing_when_a_name_comes_back: [["copy", "let came_back = returned && sources.len() > 1;", "let came_back = false;"]],
  waits_for_an_append_after_a_move: [["copy", "let came_back = returned && sources.len() > 1;", "let came_back = fresh && returned && sources.len() > 1;"]],
  trusts_an_absent_files_stamp: [["copy", "if !memory.heard.contains(&source.id)", "if false"]],
  // Trouble
  ends_at_the_first_error: [["copy", "error.is::<Stopped>()", "true"]],
  refuses_a_file_that_grew: [["files", "if self.result.is_some() && stamp != self.stamp {", "if stamp != self.stamp {"]],
  is_silent_about_an_error: [["copy", "self.progress.last_error.get_or_insert_with(error);", ""]],
  // Family
  buries_only_the_first: [["maintenance", "self.erase(&family.names, progress)?;", "self.erase(&family.names[..1], progress)?;"]],
  buries_only_direct_subagents: [["maintenance", "VALUES(?) UNION SELECT s.name FROM session s JOIN tree t ON s.parent=t.name)", "VALUES(?1) UNION SELECT s.name FROM session s WHERE s.parent=?1)"]],
  looks_at_no_parent: [["copy", "if self.forgotten(parent)? {", "if false {"]],
  reads_a_subagent_first: [
    ["copy", "next = group.parent.clone();", "next = None;"],
    ["copy", "Some(above) => above.is_some(),", "Some(_) => false,"],
  ],
};

const read = path => readFileSync(resolve(top, path), "utf8");
function put(path, data) {
  mkdirSync(dirname(path), { recursive: true });
  if (!existsSync(path) || readFileSync(path, "utf8") !== data) writeFileSync(path, data);
}

/** The source with these edits. Each has to find its text once, or the code has changed and the fault is not one any more. */
export function broken(fault, moduleName, source) {
  for (const [name, before, after] of rules[fault]) {
    if (name !== moduleName) continue;
    if (source.split(before).length !== 2) throw new Error(`stale mutation: ${fault} in ${name}.rs`);
    source = source.replace(before, () => after.replace("$&", () => before));
  }
  return source;
}

function copy(folder, change) {
  for (const entry of readdirSync(resolve(top, crate, folder), { recursive: true, withFileTypes: true })) {
    if (!entry.isFile() || !entry.name.endsWith(".rs")) continue;
    const path = relative(top, resolve(entry.parentPath, entry.name));
    change(path, read(path));
  }
}

/** How to run the driver with the copy that has this fault. */
export function commandFor(fault, model) {
  if (!Object.hasOwn(rules, fault)) throw new Error("unknown fault: " + fault);
  // Cargo tells workspace members apart by their relative paths, so each copy needs a name of its own.
  const root = resolve(top, "target/recalld-drive/isolated", fault);
  const name = "recalld-" + fault;
  const example = "record_" + fault;
  put(resolve(root, "Cargo.toml"), read("Cargo.toml").replace(/^members = .*$/m, `members = ["${crate}"]`));
  put(resolve(root, "Cargo.lock"), read("Cargo.lock"));
  put(resolve(root, crate, "Cargo.toml"), read(crate + "/Cargo.toml")
    .replace('name = "recalld"', `name = "${name}"`)
    .replace('path = "../ono-harnesses"', `path = "${resolve(top, "crates/ono-harnesses")}"`)
    .replace('name = "record"', `name = "${example}"`) + '\n[lib]\nname = "recalld"\n');
  copy("src", (path, source) => put(resolve(root, path), broken(fault, path.slice(`${crate}/src/`.length, -3), source)));
  for (const folder of ["drive", "tests/support"]) copy(folder, (path, source) => put(resolve(root, path), source));
  return {
    command: "cargo",
    args: ["run", "-q", "--offline", "--manifest-path", root + "/Cargo.toml", "--target-dir", resolve(top, "target/recalld-drive/build"),
      "-p", name, "--example", example, "--", model],
    options: { cwd: top, env: { ...process.env, RUSTFLAGS: "-Awarnings" } },
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { command, args, options } = commandFor(...process.argv.slice(2));
  process.exitCode = spawnSync(command, args, { ...options, stdio: "inherit" }).status ?? 1;
}
