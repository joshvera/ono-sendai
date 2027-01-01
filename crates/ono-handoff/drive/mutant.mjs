// Compile an isolated copy of ono-handoff with a fault in it, and run one of its examples for the drives in specs/handoff-*.spock.
// The checkout stays as it is.
//
//   node crates/ono-handoff/drive/mutant.mjs <fault> <example> [argument…]
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const top = resolve(import.meta.dirname, "../../..");
const crate = "crates/ono-handoff";

const cancelled = "PromptFact::Unknown(Why::Cancelled | Why::EndedUnknown) => is_proved,";
const counts = "asked_at > began && answered_at >= asked_at";
const contradicts = "if evidence.iter().any(speaks_for_it) && evidence.iter().any(speaks_against_it) {";
const alone = "has_ended && replies::is_for_its_session_alone(&about.reply.content)";
const lifts = "is_over_with_its_session && *action == ActionFact::Started";
const stillOpen = "PromptFact::Queued | PromptFact::Unknown(_) => false,";
const isNew = "evidence.iter().filter(|seen| seen.is_since(read_at))";
const counted = "is_an_answer && action.is_since(read_at)";
const nobodyLooked = "found.cloned().unwrap_or_else(|| unknown(Why::Unread))";
const anEmptyListIsNoEvidence = ["facts", nobodyLooked, "found.cloned().unwrap_or_else(|| unknown(if evidence.is_empty() { Why::NoEvidence } else { Why::Unread }))"];
const reason = "new().find(|seen| seen.fact != ActionFact::Unknown(Why::NoEvidence))";
// Each has the name of its control in the spec, if there is one. [module, unique expression, replacement], or a list of these if it
// takes several faults at once.
const rules = {
  // RFD 0017. The local entry and its Git copy, before any commit by ono-otp.
  text_alone: ["inbox", "serde_json::to_vec(self)?", "serde_json::to_vec(&self.0.text)?"],
  role_not_hashed: ["inbox", "Ok(Digest::of(&serde_json::to_vec(self)?))", "let mut copy = self.clone(); if let Write::Offer(Offer::New { role, .. }) | Write::Challenge { role, .. } = &mut copy.0.write { *role = Role::Orchestrator; } Ok(Digest::of(&serde_json::to_vec(&copy)?))"],
  offer_not_hashed: ["inbox", "Ok(Digest::of(&serde_json::to_vec(self)?))", "let mut copy = self.clone(); if let Write::Result { head, offer, .. } = &mut copy.0.write { *offer = head.clone(); } Ok(Digest::of(&serde_json::to_vec(&copy)?))"],
  verdict_not_hashed: ["inbox", "Ok(Digest::of(&serde_json::to_vec(self)?))", "let mut copy = self.clone(); if let Write::Answer(Answer::Deliveries { deliveries }) = &mut copy.0.write { for d in deliveries { d.verdict = Verdict::Taken; } } Ok(Digest::of(&serde_json::to_vec(&copy)?))"],
  challenge_order_counts: ["inbox", "challenges.sort_unstable();", ""],
  delivery_order_counts: [["inbox", "deliveries.sort_unstable();", ""], ["inbox", "deliveries.sort_unstable_by(|a, b| a.delivery.cmp(&b.delivery));", ""]],
  allows_extra: ["inbox", "#[serde(tag = \"tool\", rename_all = \"snake_case\", deny_unknown_fields)]", "#[serde(tag = \"tool\", rename_all = \"snake_case\")]"],
  allows_missing_role: [["inbox", "use serde::{Deserialize, Serialize};", "use serde::{Deserialize, Serialize};\nfn default_role() -> Role { Role::Orchestrator }"], ["inbox", "home: Role,\n        #[serde(rename = \"as\")]", "home: Role,\n        #[serde(rename = \"as\", default = \"default_role\")]"]],
  allows_repeated_challenge: ["inbox", "if challenges.windows(2).any(|pair| pair[0] == pair[1]) {", "if false {"],
  allows_repeated_delivery: ["inbox", "if previous == Some(delivery) {", "if false && previous == Some(delivery) {"],
  allows_empty_answer: [["inbox", "if challenges.is_empty() {", "if false {"], ["inbox", "if deliveries.is_empty() {", "if false {"]],
  allows_mixed_answer: ["inbox", "#[serde(untagged, deny_unknown_fields)]\npub enum Answer", "#[serde(untagged)]\npub enum Answer"],
  leaves_a_bad_object: ["git/inbox", "            copy,\n", "            copy: 0,\n"],
  leaves_a_bad_ref: ["git/inbox", "replace_broken_ref(&path, &id).map_err(unavailable)?;", "return Err(Trouble::Unavailable(reason));"],
  forgets_a_lost_entry: [["git/inbox", "            copy,\n", "            copy: 0,\n"], ["git/inbox", "self.put_blob(&name, &bytes)?;\n        if &self.entry", "let existing = self.git.run(&[\"hash-object\", \"--stdin\"], &bytes).and_then(|r| r.text()).map_err(unavailable)?; if self.git.run(&[\"cat-file\", \"-e\", existing.trim()], b\"\").is_ok_and(|e| e.code == 0) { return Ok(digest); } self.put_blob(&name, &bytes)?;\n        if &self.entry"]],
  reads_another_entry: ["git/inbox", "if &actual != digest || &entry.request().project != project {", "if &entry.request().project != project {"],
  writes_the_same_again: ["git/inbox", "Ok(found) if &found == entry => return Ok(digest),", "Ok(found) if &found == entry => {}"],
  reports_a_failed_store: ["git/inbox", "self.put_blob(&name, &bytes)?;\n        if &self.entry", "if self.put_blob(&name, &bytes).is_err() { return Ok(digest); }\n        if &self.entry"],
  lists_another_project: [["git/inbox", "self.names(&prefix)", "self.names(NAMESPACE)"], ["git/inbox", "name.strip_prefix(&prefix)", "name.rsplit('/').next()"]],
  reads_another_project: ["git/inbox", "if &actual != digest || &entry.request().project != project {", "if &actual != digest {"],
  // What ono's answer says of a prompt.
  takes_cancelled_for_not_started: ["replies", "PromptFact::Unknown(Why::Cancelled),", "PromptFact::Refused,"],
  ignores_the_error_code: ["replies", "PromptFact::Unknown(Why::Unconfirmed),", "PromptFact::Taken { ended: false },"],
  takes_an_unknown_end_for_taken: ["replies", "PromptFact::Unknown(Why::EndedUnknown),", "PromptFact::Taken { ended: true },"],
  trusts_every_host: ["replies", "busy == Busy::NeverTyped && said.delivery", "said.delivery"],
  names_a_holder_that_has_ended: ["replies", "\"unavailable\" | \"archived\" => Holder::Unknown(WhyNoHolder::Gone),", "\"unavailable\" | \"archived\" => Holder::Session(session),"],
  // What holds the task.
  lets_a_cancelled_one_go: ["facts", cancelled, cancelled.replace("is_proved", "true")],
  a_proof_is_enough: ["facts", stillOpen, stillOpen.replace("false", "is_proved")],
  lets_a_refusal_with_a_receipt_go: ["facts", "PromptFact::Refused => !evidence.iter().any(speaks_for_it),", "PromptFact::Refused => true,"],
  lets_a_refusal_with_a_proof_go: ["facts", "PromptFact::Refused => !evidence.iter().any(speaks_for_it),", "PromptFact::Refused => !evidence.iter().any(|seen| matches!(seen.fact, ActionFact::Unknown(Why::MatchedInPart(_)))),"],
  lets_go_what_is_not_found: ["facts", cancelled, cancelled.replace("Why::EndedUnknown", "Why::EndedUnknown | Why::NotFound")],
  ignores_what_speaks_against_it: ["facts", contradicts, "if false {"],
  goes_on_without_a_holder: ["facts", "if !matches!(holder.fact, Holder::Session(_)) {", "if false {"],
  lets_a_create_go_that_was_shut_out: ["facts", "(How::Create { .. }, _) => *action == ActionFact::Started,", "(How::Create { .. }, _) => is_proved,"],
  takes_a_match_in_part_for_a_start: ["facts", "let is_proved = !matches!(action, ActionFact::Unknown(_));", "let is_proved = !matches!(action, ActionFact::Unknown(Why::NoEvidence));"],
  // What clears a start.
  lets_a_taken_one_go_without_an_answer: ["facts", "if !has_answered || ", "if state.action.fact == ActionFact::Unknown(Why::Contradictory) || "],
  clears_beside_not_answered: ["facts", "if evidence.iter().any(has_no_answer) {", "if false && evidence.iter().any(has_no_answer) {"],
  not_answered_hides_a_contradiction: ["facts", contradicts, contradicts.replace("if ", "if !evidence.iter().any(|seen| seen.fact == ActionFact::Unknown(Why::NotAnswered)) && ")],
  takes_an_empty_list_for_no_evidence: anEmptyListIsNoEvidence,
  clears_by_an_empty_list: [anEmptyListIsNoEvidence, ["facts", counted, "is_an_answer"]],
  clears_by_a_look_that_is_too_early: [["facts", isNew, "evidence.iter()"], ["facts", counted, "is_an_answer"]],
  returns_a_look_that_is_too_early: ["facts", isNew, "evidence.iter()"],
  clears_by_any_reason: ["facts", counted, "(is_an_answer || !matches!(action.fact, ActionFact::Unknown(Why::Contradictory))) && action.is_since(read_at)"],
  no_evidence_that_stands_first_wins: ["facts", reason, "new().next()"],
  no_evidence_always_wins: ["facts", reason, reason.replace("!=", "==")],
  a_reason_that_is_too_early_holds: ["facts", reason, reason.replace("new()", "evidence.iter()").replace("|seen| ", "|seen| (seen.is_since(read_at) || !speaks_for_it(seen) && !speaks_against_it(seen)) && ")],
  // What clears a start whose session has ended while its prompt was unconfirmed.
  holds_it_for_good: ["facts", lifts, "false"],
  lifts_on_the_end_alone: [["facts", alone, "has_ended"], ["facts", stillOpen, stillOpen.replace("false", lifts)]],
  lifts_on_the_end_and_unconfirmed: ["facts", alone, "has_ended"],
  lifts_it_while_a_lives: ["facts", alone, alone.replace("has_ended", "(has_ended || true)")],
  takes_archived_for_ended: ["replies", "said.status == \"unavailable\"", "(said.status == \"unavailable\" || said.status == \"archived\")"],
  lifts_it_without_a_proof: ["facts", lifts, "is_over_with_its_session"],
  takes_a_match_in_part_for_a_proof: ["facts", lifts, "is_over_with_its_session && speaks_for_it(&state.action)"],
  // Which answers count, and for when.
  takes_an_answer_from_before: ["facts", counts, "answered_at >= asked_at"],
  takes_the_same_moment_for_later: ["facts", counts, counts.replace(">", ">=")],
  takes_a_span_the_wrong_way_round: ["facts", counts, "asked_at > began"],
  looks_at_the_holder_too_early: ["facts", "reply.asked_at >= project.answered_at && ", ""],
  takes_the_span_of_the_second_answer: ["facts", "answered_at: project.answered_at,", "answered_at: ono.holder.as_ref().map_or(project.answered_at, |reply| reply.answered_at),"],
  says_it_of_the_moment_itself: ["facts", "self.answered_at < moment", "self.answered_at <= moment"],
  says_it_of_what_can_change: ["facts", "(is_known && self.fact.lasts())", "is_known"],
  forgets_an_old_look_that_speaks_against_it: ["facts", contradicts, "let of_now: Vec<_> = evidence.iter().filter(|seen| seen.is_since(read_at)).cloned().collect();\n    if of_now.iter().any(speaks_for_it) && of_now.iter().any(speaks_against_it) {"],
  takes_the_time_of_another_look: ["facts", ".min_by_key(|seen| (seen.answered_at, Reverse(seen.asked_at)))", ".max_by_key(|seen| (seen.answered_at, Reverse(seen.asked_at)))"],
  // Publishing.
  git_replaces_what_is_there: ["git", "&name, &commit, from]", "&name, &commit]"],
  does_not_say_that_it_is_stale: ["history", "&& request.expected.as_ref() != Some(&entry.tip)", "&& false"],
  does_not_look_for_the_operation: ["history", "self.find(&request.operation) {", "self.find(&request.operation).filter(|_| false) {"],
  any_contents_get_the_receipt: ["history", "Ok(next) if next == entry.record =>", "Ok(_) =>"],
  believes_its_git: ["git", "let moved = self.advance(request, &next);", "let moved = self.advance(request, &next);\n        if let Err(reason) = moved { return Err(PublishError::NotPublished(reason)); }"],
  a_start_can_be_left_out: ["history", "find(|start| !has_id(now, start))", "find(|_| false)"],
  a_start_can_be_rewritten: ["history", "find(|start| !now.contains(start))", "find(|_| false)"],
  a_start_can_be_moved: ["history", "find(|(n, start)| now.get(*n) != Some(start))", "find(|_| false)"],
  a_start_can_come_late: ["history", "find(|start| start.against != revision && !has_id(before, start))", "find(|_| false)"],
  one_name_for_two_tasks: ["names", "name.push_str(&format!(\"%{byte:02x}\"));", "name.push(char::from(byte.to_ascii_lowercase()));"],
  // Reading.
  does_not_heed_the_wake: ["history", "&& Some(known) > readable", "&& false"],
  does_not_notice_another_history: ["history", ".is_none_or(|entry| entry.tip.record != wake.record)", ".is_none()"],
  does_not_look_at_what_is_behind: ["git", "self.verify(&newest_first)?;", ""],
  // The pending view.
  the_view_leaves_out_what_is_broken: ["pending", "Err(trouble) => State::Held(trouble),", "Err(_) => continue,"],
  unknown_work_is_not_pending: ["pending", "_ => State::Unknown(latest.tip),", "_ => continue,"],
  an_old_word_counts: ["pending", "WorkFact::Over if work.is_since(now) => continue,", "WorkFact::Over => continue,"],
  the_view_knows_no_wakes: ["pending", ".map(|wake| (wake.task.clone(), false))", ".map(|wake| (wake.task.clone(), false)).take(0)"],
};

const read = path => readFileSync(resolve(top, path), "utf8");
function put(path, data) {
  mkdirSync(dirname(path), { recursive: true });
  if (!existsSync(path) || readFileSync(path, "utf8") !== data) writeFileSync(path, data);
}

/** How to run an example of the crate, or of the copy that has this fault. */
export function commandFor(fault, example, args) {
  if (!fault) {
    return { command: "cargo", args: ["run", "-q", "--locked", "-p", "ono-handoff", "--example", example, "--", ...args], options: { cwd: top } };
  }
  if (!Object.hasOwn(rules, fault)) throw new Error("unknown fault: " + fault);
  const edits = Array.isArray(rules[fault][0]) ? rules[fault] : [rules[fault]];
  // Cargo tells workspace members apart by their relative paths, so each copy needs a name of its own.
  const root = resolve(top, "target/ono-handoff-drive/isolated", fault);
  const name = "handoff-" + fault;
  put(resolve(root, "Cargo.toml"), read("Cargo.toml").replace(/^members = .*$/m, `members = ["${crate}"]`));
  put(resolve(root, "Cargo.lock"), read("Cargo.lock"));
  put(resolve(root, crate, "Cargo.toml"), read(crate + "/Cargo.toml").replace('name = "ono-handoff"', `name = "${name}"`) + '\n[lib]\nname = "ono_handoff"\n');
  for (const entry of readdirSync(resolve(top, crate, "src"), { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const path = relative(top, resolve(entry.parentPath, entry.name));
    let source = read(path);
    for (const [moduleName, before, after] of edits) {
      if (path !== `${crate}/src/${moduleName}.rs`) continue;
      if (source.split(before).length !== 2) throw new Error("stale mutation: " + fault);
      source = source.replace(before, () => after);
    }
    put(resolve(root, path), source);
  }
  put(resolve(root, crate, "examples", `${example}_${fault}.rs`), read(`${crate}/examples/${example}.rs`));
  return {
    command: "cargo",
    args: ["run", "-q", "--offline", "--manifest-path", root + "/Cargo.toml", "--target-dir", resolve(top, "target/ono-handoff-drive/build"),
      "-p", name, "--example", `${example}_${fault}`, "--", ...args],
    options: { cwd: top, env: { ...process.env, RUSTFLAGS: "-Awarnings" } },
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [fault, example, ...rest] = process.argv.slice(2);
  const { command, args, options } = commandFor(fault, example, rest);
  process.exitCode = spawnSync(command, args, { ...options, stdio: "inherit" }).status ?? 1;
}
