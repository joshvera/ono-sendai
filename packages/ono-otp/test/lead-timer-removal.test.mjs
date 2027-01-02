import assert from "node:assert/strict";
import { test } from "node:test";
import { projectTimerRemoval } from "#otp/lead-timer-removal";
import { Account } from "./helpers.mjs";

function project(fields) {
  const { projectId = "p", running = [], ...mail } = fields;
  const timers = new Map(running.map(timer => [timer.id, timer]));
  const input = { timers, mailbox: [], inFlight: [], unresolved: [], ...mail };
  const before = structuredClone(input);
  const result = projectTimerRemoval(input, projectId, "eng");
  assert.deepEqual(input, before, "the projection must not write into its input");
  return result;
}

function running(id, name, lead, projectId = "p") {
  return { id, projectId, name, note: id, setAt: 1, dueAt: 60001, ...(lead && { lead }) };
}

test("free names take priority over generated suffixes, including NFC and case aliases", () => {
  const { timers } = project({ running: [
    running("lead", "Cafe\u0301", "research"),
    running("own", "CAFÉ", null),
    running("suffix", "café (Research)", "eng"),
    running("number", "Café (RESEARCH 2)", null),
    running("foreign", "Café (research 3)", null, "elsewhere"),
  ] });
  assert.deepEqual([...timers.values()].map(({ name }) => name), [
    "Cafe\u0301 (research 3)", "CAFÉ", "café (Research)", "Café (RESEARCH 2)", "Café (research 3)",
  ]);
  assert.equal(timers.get("suffix").note, "[Lead: eng] suffix");
  assert.equal(timers.get("own").note, "own");
  assert.equal(timers.get("lead").note, "[Lead: research] lead");
});

test("64 code points include the suffix even when it needs a second digit", () => {
  const name = "🕰".repeat(64);
  const lead = "r".repeat(32);
  const occupied = Array.from({ length: 9 }, (_, i) => {
    const suffix = i === 0 ? " (" + lead + ")" : " (" + lead + " " + (i + 1) + ")";
    return running(String(i), "🕰".repeat(64 - suffix.length) + suffix, null);
  });
  const { timers } = project({ running: [running("a", name, lead), ...occupied, running("b", name, null)] });
  assert.deepEqual(timers.get("a"), { ...running("a", name, null),
    name: "🕰".repeat(26) + " (" + lead + " 10)", note: "[Lead: " + lead + "] a" });
  assert.equal([...timers.get("a").name].length, 64);
  assert.equal(timers.get("b").name, name);
});

test("two leads with the same free name keep both IDs and the original name once", () => {
  const { timers } = project({ running: [running("one", "CI", "eng"), running("two", "ci", "research")] });
  assert.equal(timers.get("one").name, "CI");
  assert.equal(timers.get("two").name, "ci (research)");
  assert.equal(timers.get("one").note, "[Lead: eng] one");
});

function fired() {
  const a = Account.team();
  a.command({ name: "projects_timer_set", args: { projectId: a.projectId, name: "CI", minutes: 1, note: "line 1\nline 2" } });
  a.pass(1);
  const mail = a.state.mailbox[0];
  const target = { leadOf: a.projectId, lead: "research" };
  return { projectId: a.projectId, mail: { ...mail, target } };
}

function oldAttempt(mail, session, startedAt) {
  return { mail, key: { message: mail.message, attempt: "try-" + session, session }, startedAt, turn: null, outcome: null };
}

test("legacy in-flight sends use original startedAt regardless of array order", () => {
  const { projectId, mail } = fired();
  const newest = oldAttempt(mail, "former", 200);
  const older = oldAttempt(mail, "older", 100);
  const state = project({ projectId, inFlight: [newest, older] });
  for (const attempt of [...state.inFlight, ...state.unresolved]) {
    assert.deepEqual(attempt.mail.target, { session: "former" });
    assert.equal(attempt.mail.source.note, "[Lead: research] line 1\nline 2");
    assert.equal(attempt.mail.text, mail.text.replace("line 1", "[Lead: research] line 1"));
  }
  assert.deepEqual(state.inFlight[0].key, newest.key);
  assert.deepEqual(state.inFlight[1].key, older.key);
});

test("a live timer decision outranks a newer send even without attemptOrder", () => {
  const { projectId, mail } = fired();
  const newer = oldAttempt(mail, "other", 200);
  const asked = oldAttempt(mail, "asked", 100);
  const state = project({ projectId, inFlight: [newer], unresolved: [asked] });
  assert.deepEqual(state.inFlight[0].mail.target, { session: "asked" });
  assert.deepEqual(state.unresolved[0].mail.target, { session: "asked" });
  assert.deepEqual(state.inFlight[0].key, newer.key);
  assert.deepEqual(state.unresolved[0].key, asked.key);
});

test("a second project's message with the same ID neither reserves a name nor lends an attempt", () => {
  const { projectId, mail } = fired();
  const foreign = { ...mail, source: { ...mail.source, projectId: "other" }, target: { orchestratorOf: "other" } };
  const attempt = oldAttempt(foreign, "elsewhere", 300);
  const state = project({ projectId, mailbox: [mail, foreign], inFlight: [attempt] });
  assert.deepEqual(state.mailbox[0].target, { orchestratorOf: projectId });
  assert.equal(state.mailbox[0].source.name, "CI");
  assert.deepEqual(state.mailbox[1], foreign);
  assert.deepEqual(state.inFlight, [attempt]);
});

test("a session target from an earlier removal stays put and reserves its name", () => {
  const { projectId, mail } = fired();
  const prior = { ...mail, target: { session: "former" } };
  const state = project({ projectId, mailbox: [prior], running: [running("another", "ci", "eng", projectId)] });
  assert.deepEqual(state.mailbox, [prior]);
  assert.equal(state.timers.get("another").name, "ci (eng)");
});
