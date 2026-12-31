// RFD 0014 §2 and §3. Only this test process has the rollout gate open.
import assert from "node:assert/strict";
import { test } from "node:test";
import { patch } from "../drive/mutations.mjs";

patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
const { alarm, answer, change, end, features, finish, finished, minute, parking, pending, read, ready, say, setting, team, worker } =
  await import("../drive/parking-world.mjs");
const { completed } = await import("./helpers.mjs");

const due = a => worker(a).parkAt;
const expectDelay = (a, minutes = 5) => assert.equal(due(a), a.clock + minutes * minute);
const noClock = a => {
  assert.equal(due(a), undefined);
  assert.equal(worker(a).compute, undefined);
  assert.equal(pending(a, "agents_park"), undefined);
};

test("the delay starts with the confirmed wake, not the report, end, ready or delivery", () => {
  const a = team();
  ready(a);
  a.prompt(a.worker, "first");
  const { key } = a.delivery();
  const turn = say(a, { type: "working" });
  a.must({ type: "turn_linked", key, turn });
  a.must({ type: "confirmed", key, gateOpen: false });
  say(a, { type: "reported", state: "done", turn, summary: "finished" });
  a.pass(6);
  noClock(a);
  say(a, completed(turn));
  assert.deepEqual(worker(a).done, { turn, prompted: true, read: false, sequence: worker(a).lastTurn, through: worker(a).sequence });
  assert.equal(a.state.origins.size, 0);
  ready(a);
  a.pass(6);
  noClock(a);
  a.ready(a.orchestrator);
  const wake = a.delivery().key;
  noClock(a);
  a.answer(wake, { type: "delivered" });
  assert.equal(worker(a).done.read, true);
  expectDelay(a);
  a.clock += 5 * minute - 1;
  alarm(a);
  assert.equal(worker(a).compute, undefined);
  assert.equal(a.alarmAt, a.clock + 1);
  a.clock++;
  alarm(a);
  const [cmd] = a.sent("host_command");
  assert.equal(cmd.session, a.worker);
  assert.deepEqual(cmd.command, { name: "agents_park", args: { after: worker(a).sequence } });
});

test("an opening prompt counts once, even across an initial permission question", () => {
  const a = team();
  a.command({ name: "agents_create", args: {
    idempotencyKey: "new", harness: "claude", projectId: a.projectId, workspace: "file://h/w", prompt: "check",
  } });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  say(a, { type: "blocked", record: null, on: "permission" });
  say(a, { type: "unblocked", record: null });
  const first = finish(a, { prompt: false });
  read(a);
  assert.deepEqual(worker(a).done, { turn: first.turn, prompted: true, read: true, sequence: worker(a).lastTurn, through: worker(a).sequence });
  expectDelay(a);
  finish(a, { prompt: false });
  read(a);
  assert.equal(worker(a).done.prompted, false);
  noClock(a);
});

test("a late link counts only for its own turn, even after the wake has been read", () => {
  const a = team();
  const old = finish(a, { late: true });
  read(a);
  noClock(a);
  const current = finish(a, { late: true });
  read(a);
  a.must({ type: "turn_linked", ...old });
  noClock(a);
  a.must({ type: "turn_linked", ...current });
  assert.deepEqual(worker(a).done, { turn: current.turn, prompted: true, read: true, sequence: worker(a).lastTurn, through: worker(a).sequence });
  expectDelay(a);
});

for (const [what, options] of Object.entries({
  "no report": { report: null },
  "a blocked report": { report: "blocked" },
  "a failed report": { report: "failed" },
  "a question": { outcome: { asked: true } },
  "a failed turn": { outcome: { outcome: "errored" } },
  "an unknown number of subagents": { outcome: { subagents: "unknown" } },
  "a subagent": { outcome: { subagents: 1 } },
  "a person's, cron's or wake's turn": { prompt: false },
})) {
  test(what + " cannot finish a worker, even after a previous done", () => {
    const a = finished();
    expectDelay(a);
    const { turn } = finish(a, options);
    read(a);
    if (options.outcome) assert.equal(worker(a).done, undefined);
    if (options.report === null) assert.notEqual(worker(a).report.turn, turn);
    if (options.outcome?.subagents === 1) {
      say(a, { type: "subagents_ended", turn, outcome: "finished" });
      read(a);
    }
    a.pass(6);
    noClock(a);
  });
}

for (const type of ["working", "gap", "blocked", "continued", "resting"]) {
  test(type + " revokes done and the running clock", () => {
    const a = finished();
    expectDelay(a);
    say(a, { type, record: null, on: "permission", turn: worker(a).done.turn });
    assert.equal(worker(a).done, undefined);
    noClock(a);
  });
}

test("a quiet or unsupervised completion is never read", () => {
  for (const quiet of [true, false]) {
    const a = team();
    if (!quiet) a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
    finish(a, { quiet });
    a.ready(a.orchestrator);
    a.pass(8);
    assert.equal(worker(a).done.read, false);
    assert.equal(a.state.mailbox.length, 0);
    noClock(a);
  }
});

test("one confirmed wake is insufficient while a signal is queued or retained for another reader", () => {
  const a = team();
  const lead = a.open(a.projectId);
  a.command({ name: "agents_supervise", args: { supervisor: lead, worker: a.worker } });
  finish(a);
  read(a);
  assert.equal(worker(a).done.read, true);
  noClock(a);
  const [mail] = a.state.mailbox;
  assert.equal(mail.target.session, lead);
  a.state = { ...a.state, mailbox: [], retained: [{ mail, expiresAt: a.clock + 60 * minute }] };
  alarm(a);
  noClock(a);
  a.state = { ...a.state, retained: [], mailbox: [mail] };
  read(a, lead);
  expectDelay(a);
});

// Start each row with a real result and a running clock. Isolate conditions that normally occur together,
// e.g. a hold also closes the gate and a clear is usually accompanied by its hold.
for (const [what, obstruct] of Object.entries({
  "not ready": a => change(a, { ready: false }),
  "an active turn": a => change(a, { activeTurn: "turn" }),
  "a block": a => change(a, { blocks: new Map([[null, { eventId: "blocked", on: "permission" }]]) }),
  "awaited subagents": a => change(a, { awaitingSubagents: new Map([["other", 2]]) }),
  "a host command": a => a.command({ name: "agents_configure", args: { agentId: a.worker, modelId: "small" } }),
  "a hold": a => a.must({ type: "tab_hold", key: { session: a.worker, hold: "held" }, state: "held" }),
  "a refusal": a => a.must({ type: "composer_refusal", session: a.worker, refused: true }),
  "a live helper": a => a.command({ name: "agents_supervise", args: { worker: a.open(a.projectId), supervisor: a.worker } }),
  "a split from a live session": a => change(a, { placement: { splitWith: a.orchestrator } }),
  "a live split from this worker": a => change(a, { placement: { splitWith: a.worker } }, a.orchestrator),
  "an adopted tab": a => change(a, { adoption: "done" }),
  "a different harness": a => change(a, { harness: "codex" }),
  "an archived worker": a => change(a, { archived: true }),
  "an archived project": a => a.command({ name: "projects_update", args: { projectId: a.projectId, archived: true } }),
  "no project": a => a.command({ name: "projects_move", args: { projectId: null, sessions: [a.worker] } }),
  "the orchestrator": a => a.promote(a.projectId, a.worker),
  "a host going offline": a => a.offline(),
  "an older onod": a => a.online("h", ["effort"]),
  "the setting going off": a => setting(a, false),
})) {
  test(what + " alone stops the clock", () => {
    const a = finished();
    expectDelay(a);
    obstruct(a);
    alarm(a);
    noClock(a);
    a.pass(6);
    noClock(a);
  });
}

for (const field of ["pendingSettles", "pendingClears", "pendingConfirmations", "stops", "mailbox", "inFlight", "unresolved"]) {
  test(field + " alone keeps a ready worker with a read result open", () => {
    const a = finished();
    expectDelay(a);
    const session = a.worker;
    const key = { session, attempt: "left", message: "msg" };
    const mail = { message: key.message, text: "check", delivery: "followUp", target: { session }, createdAt: a.clock,
      source: { type: "prompt", agentId: session, requestId: "msg", quiet: false, digest: "d" } };
    const row = {
      pendingSettles: { ...key, action: "read" }, pendingClears: { session, hold: "x" }, pendingConfirmations: key,
      stops: { stop: { session, turn: "other" }, result: null, requestedAt: a.clock },
      mailbox: mail, inFlight: { key, mail, startedAt: a.clock, turn: null, outcome: null },
      unresolved: { key, mail, turn: null, outcome: null },
    }[field];
    a.state = { ...a.state, [field]: [...a.state[field], row] };
    a.must({ type: "activity", host: "h", sessions: [] });
    noClock(a);
  });
}

test("the next try is an hour after a refusal, unless eligibility breaks", () => {
  const a = parking();
  answer(a, pending(a, "agents_park"), "draft");
  expectDelay(a, 60);
  a.pass(59);
  assert.equal(worker(a).compute, undefined);
  a.pass(1);
  assert.equal(worker(a).compute, "parking");
  answer(a, pending(a, "agents_park"), "draft");
  a.pass(1);
  a.offline();
  noClock(a);
  a.online("h", features);
  expectDelay(a);
});

test("the end of a helper starts a fresh delay", () => {
  const a = finished();
  const helper = a.open(a.projectId);
  a.command({ name: "agents_supervise", args: { worker: helper, supervisor: a.worker } });
  a.pass(9);
  noClock(a);
  end(a, "normal", helper);
  expectDelay(a);
});

test("each host can close one tab, oldest first, even if a different input beats the alarm", () => {
  const a = team();
  a.online("remote", features);
  const last = a.worker;
  const older = a.open(a.projectId);
  const first = a.open(a.projectId);
  const other = a.open(a.projectId, "remote");
  for (const id of [first, older, last, other]) {
    a.worker = id;
    finish(a);
    read(a);
    expectDelay(a);
  }
  a.clock += 6 * minute;
  a.must({ type: "activity", host: "h", sessions: [] });
  assert.deepEqual(a.sent("host_command").map(p => p.session).sort(), [first, other].sort());
  alarm(a);
  assert.equal(a.sent("alarm").some(e => e.at <= a.clock), false);
  answer(a, pending(a, "agents_park", first), "draft");
  assert.equal(a.sent("host_command")[0].session, older);
  end(a, "normal", older);
  assert.equal(a.sent("host_command")[0].session, last);
});

test("a late quiet link excludes the result before or after a wake was confirmed", () => {
  for (const before of [true, false]) {
    const a = team();
    const link = finish(a, { quiet: true, late: true });
    if (before) read(a);
    a.must({ type: "turn_linked", ...link });
    if (!before) read(a);
    assert.equal(worker(a).done.prompted, true);
    assert.equal(worker(a).done.read, false);
    noClock(a);
  }
});
