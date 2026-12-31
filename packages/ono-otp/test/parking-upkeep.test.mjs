// RFD 0014 §5 and §7. What the rest of ono-otp decides by, while the tab of a worker closes, is gone or opens.
import assert from "node:assert/strict";
import { test } from "node:test";
import { patch } from "../drive/mutations.mjs";
patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
const { answer, parking, pending, ready, say, worker } = await import("../drive/parking-world.mjs");
const { isInTurn } = await import("#otp/queries");
const { completed } = await import("./helpers.mjs");

const refuse = a => answer(a, pending(a, "agents_park"), "a new turn has begun");
const stuck = (a, requestId) => a.state.stuck.get("prompt." + JSON.stringify([a.worker, requestId]));
const silentSignals = a => a.state.mailbox.filter(({ source }) => source.kind === "silent" && source.worker === a.worker);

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
