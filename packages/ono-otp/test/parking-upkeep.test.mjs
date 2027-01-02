// RFD 0014 §5 and §7. What the rest of ono-otp decides by, while the tab of a worker closes, is gone or opens.
import assert from "node:assert/strict";
import { test } from "node:test";
import { patch } from "../drive/mutations.mjs";
patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
const { answer, change, end, features, finish, finished, minute, parked, parking, pending, read, ready, say, worker } =
  await import("../drive/parking-world.mjs");
const { isInTurn } = await import("#otp/queries");
const { waitsOn } = await import("#otp/queued");
const { completed } = await import("./helpers.mjs");

const refuse = a => answer(a, pending(a, "agents_park"), "a new turn has begun");
const stuck = (a, requestId) => a.state.stuck.get("prompt." + JSON.stringify([a.worker, requestId]));
const silentSignals = a => a.state.mailbox.filter(({ source }) => source.kind === "silent" && source.worker === a.worker);
const failures = a => a.state.mailbox.filter(({ source }) => source.kind === "failed" && source.worker === a.worker);

// ─── A turn that begins before onod has answered ─────────────────────────────

/** Each way in which a turn can go on, or begin, while the tab was to be closed. */
const beginnings = {
  "a person's prompt": a => say(a, { type: "working" }),
  "the answer to a question in a turn": a => {
    say(a, { type: "working" });
    say(a, { type: "blocked", on: "permission", record: null });
    assert.equal(worker(a).silence, null);
    say(a, { type: "unblocked", record: null });
  },
  "the end of a job that the turn rested beside": a => {
    const turn = say(a, { type: "working" });
    say(a, { type: "resting", turn });
    ready(a);
    assert.equal(worker(a).silence, null);
    say(a, { type: "continued" });
  },
};

for (const [what, begin] of Object.entries(beginnings)) {
  test(`${what} during a park starts the clock of the turn, which outlasts the refusal`, () => {
    const a = parking();
    begin(a);
    assert.equal(worker(a).compute, "parking");
    assert.equal(worker(a).silence?.since, a.clock);
    assert.equal(isInTurn(worker(a)), true);
    refuse(a);
    assert.equal(worker(a).compute, undefined);
    assert.equal(worker(a).silence?.since, a.clock);
    a.prompt(a.worker, "next");
    const turn = worker(a).activeTurn;
    assert.deepEqual(a.response.waitsBehind, { turn, ahead: 0 });
    assert.deepEqual(a.response.waitsOn, { reason: "turn", turn, ahead: 0 });
    a.pass(29);
    assert.equal(silentSignals(a).length, 0);
    a.pass(1);
    assert.equal(silentSignals(a).length, 1);
  });
}

test("a silent turn is reported although onod has not answered the park", () => {
  const a = parking();
  say(a, { type: "working" });
  a.pass(30);
  assert.equal(worker(a).compute, "parking");
  assert.equal(silentSignals(a).length, 1);
});

test("a prompt behind a turn that began during a park is not stuck at the composer", () => {
  const a = parking();
  say(a, { type: "working" });
  a.must({ type: "composer_refusal", session: a.worker, refused: true });
  a.prompt(a.worker, "next");
  assert.equal(stuck(a, "next").cause, null);
  a.pass(6);
  assert.equal(a.state.mailbox.some(({ source }) => source.kind === "stuck"), false);
  // Without the turn it is.
  say(a, completed(worker(a).activeTurn));
  assert.equal(stuck(a, "next").cause, "composer");
});

// ─── A prompt for a worker without a tab ─────────────────────────────────────

const cannotRestore = () => {
  const a = parked();
  change(a, { requested: { model: "large", effort: "high" } });
  return a;
};
const withoutEffort = features.filter(feature => feature !== "effort");
const isTold = a => {
  const { text } = a.delivery();
  assert.match(text, /could not reopen the worker/);
  assert.equal(a.state.sessions.get(a.orchestrator).ready, false);
};

test("a prompt that cannot reopen its worker wakes a ready orchestrator in the same step, and is stuck no more", () => {
  const a = cannotRestore();
  a.online("h", withoutEffort);
  a.ready(a.orchestrator);
  a.prompt(a.worker, "job");
  assert.equal(a.response.submission.status, "failed");
  isTold(a);
  assert.equal(failures(a).length, 1);
  assert.equal(a.state.stuck.size, 0);
  assert.deepEqual(a.sent("alarm").filter(({ at }) => at === a.clock + 5 * minute), []);
});

test("mail that waited for an offline host fails on the connection, with the same consequences", () => {
  const a = cannotRestore();
  a.ready(a.orchestrator);
  a.offline();
  a.prompt(a.worker, "first");
  a.prompt(a.worker, "second");
  assert.equal(stuck(a, "first").cause, "offline");
  a.online("h", withoutEffort);
  assert.deepEqual([a.status("first"), a.status("second")], ["failed", "failed"]);
  isTold(a);
  assert.equal(a.state.stuck.size, 0);
});

test("nothing that onod said of the composer outlasts the tab", () => {
  const a = parking();
  a.must({ type: "composer_refusal", session: a.worker, refused: true });
  a.must({ type: "tab_holds", host: "h", holds: [{ state: "held", key: { session: a.worker, hold: "text" } }] });
  a.must({ type: "clear", clear: { session: a.worker, hold: "text" } });
  a.must({ type: "tab_hold", state: "dirty", key: { session: a.worker, attempt: "typed" } });
  a.must({ type: "clear_failed", key: { session: a.worker, attempt: "typed" } });
  assert.equal(a.state.failedClears.get(a.worker), "typed");
  assert.equal(a.state.clearSeqs.get(a.worker), 1);
  end(a);
  assert.equal(worker(a).compute, "parked");
  const { refusals, uncleared, pendingClears, failedClears, clearSeqs } = a.state;
  assert.deepEqual([refusals.size, uncleared.length, pendingClears.length, failedClears.size, clearSeqs.size], [0, 0, 0, 0, 0]);
});

test("a new tab does not answer for the composer of the old one", () => {
  const a = parking();
  a.must({ type: "composer_refusal", session: a.worker, refused: true });
  end(a);
  a.prompt(a.worker, "job");
  assert.equal(worker(a).compute, "resuming");
  assert.equal(stuck(a, "job").cause, null);
  assert.deepEqual(waitsOn(a.state, a.worker, "job"), { reason: "resuming" });
});

// ─── State that an older ono-worker has had in between ───────────────────────

test("a done from before a rollback does not count for a turn that an older version saw", () => {
  const a = finished();
  const { done } = worker(a);
  assert.notEqual(worker(a).parkAt, undefined);
  finish(a, { prompt: false, report: null });
  read(a);
  // An older version takes the turn down, and leaves alone what it does not know.
  change(a, { done });
  a.pass(70);
  assert.equal(worker(a).parkAt, undefined);
  assert.equal(worker(a).compute, undefined);
});

test("a turn that an older version saw uses up the prompt that opened the worker", () => {
  const a = finished();
  a.command({ name: "agents_create", args: {
    idempotencyKey: "new", harness: "claude", projectId: a.projectId, workspace: "file://h/w", prompt: "check",
  } });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  finish(a, { prompt: false });
  change(a, { opening: true, done: undefined });
  finish(a, { prompt: false });
  assert.equal(worker(a).done.prompted, false);
});
