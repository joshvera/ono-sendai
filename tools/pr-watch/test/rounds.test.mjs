// How failures of one commit wait for each other, and that none is lost on the way. specs/pr-watch.spock has the rules.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import { MINUTE, REPO, sha } from "./support/hub.mjs";
import { setup } from "./support/watch.mjs";

const SECOND = 1_000;
const F = "FAILURE", OK = "SUCCESS";
/** The name of the set of failed checks, as the code has always built it. state.json has these. */
const setOf = (...names) => createHash("sha256")
  .update(JSON.stringify(names.map(name => JSON.stringify(["CI", name])).sort())).digest("hex").slice(0, 8);
const failed = (...names) => [`7 checks-fail-${setOf(...names)}`];
const passedAfter = (...names) => [`7 checks-pass-after-${setOf(...names)}`];

/** Past its baseline, with one open pull request. */
async function watching(options) {
  const it = setup(options);
  await it.poll();
  it.hub.open(7);
  assert.deepEqual(await it.poll(), []);
  /** The checks are like this from now on, and it is looked at a minute later. They ended a minute before now, or `ago`. */
  it.see = (results, ago) => { it.hub.checks(7, results, ago); return it.poll(); };
  /** Looks each minute, and returns all that was told. */
  it.polls = async minutes => {
    const told = [];
    for (let n = 0; n < minutes; n++) told.push(...await it.poll());
    return told;
  };
  return it;
}

test("failures that follow the first one are told together, once the checks have settled", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, b: null, c: null, d: null }), failed("a"), "the first one waits for nothing");
  assert.deepEqual(await it.see({ a: F, b: F, c: null, d: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, c: F, d: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, c: F, d: OK }), failed("a", "b", "c"));
  assert.match(it.ono.prompts.at(-1).text, /checks failed \(3 failed, 1 passed\)/);
  assert.deepEqual(await it.polls(60), []);
});

test("a job that waits for the others is told with them, also if it has no check yet when they have ended", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, b: null }), failed("a"));
  // It ends 55 s after now, so 5 s before the next look.
  assert.deepEqual(await it.see({ a: F, b: F }, -55 * SECOND), []);
  assert.deepEqual(await it.see({ a: F, b: F, summary: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, summary: F }), failed("a", "b", "summary"));
  assert.deepEqual(await it.polls(60), []);
});

test("a failure after half a minute of quiet is told, though the checks had settled before", async () => {
  const it = await watching();
  await it.see({ a: F, b: null });
  assert.deepEqual(await it.see({ a: F, b: F }), failed("a", "b"));
  assert.deepEqual(await it.see({ a: F, b: F, late: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, late: F }), failed("a", "b", "late"), "a third one is no less news");
});

test("after a pass that was told, the next failure is told at once, and so is the pass after it", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, b: null }), failed("a"));
  assert.deepEqual(await it.see({ a: F, b: F }), failed("a", "b"));
  assert.deepEqual(await it.see({ a: OK, b: OK }), passedAfter("a", "b"));
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F, d: null }), failed("c"), "the last word was that they pass");
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F, d: F }), failed("c", "d"));
  assert.deepEqual(await it.see({ a: OK, b: OK, c: OK, d: OK }), passedAfter("c", "d"));
});

test("a muted pass ends the round too", async () => {
  const it = await watching({ mute: ["checks-pass-after"] });
  await it.see({ a: F });
  assert.deepEqual(await it.see({ a: OK }), []);
  assert.deepEqual(await it.see({ a: OK, b: F, c: null }), failed("b"));
});

test("a rerun that fails in another way is told, whether it has more, fewer or other failures", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, b: null, c: null }), failed("a"));
  assert.deepEqual(await it.see({ a: F, b: F, c: OK }), failed("a", "b"));
  assert.deepEqual(await it.see({ a: null, b: null, c: null }), []);
  assert.deepEqual(await it.see({ a: OK, b: null, c: F }), [], "the head is known to be red, so this waits for b");
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F }), failed("c"));
  assert.deepEqual(await it.see({ a: OK, b: F, c: OK }), failed("b"));
  assert.deepEqual(await it.see({ a: F, b: OK, c: OK }), [], "that one was told");
});

test("a failure beside a check that never ends is told after half an hour, also over restarts, and the next one waits as long", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, b: null, z: null }), failed("a"));
  assert.deepEqual(await it.see({ a: F, b: F, z: null }), []);
  for (let n = 1; n < 30; n++) {
    // What is added does not start it over, nor does a new process.
    if (n === 15) it.hub.checks(7, { a: F, b: F, c: F, z: null });
    if (n % 10 === 0) it.restart();
    assert.deepEqual(await it.poll(), [], `${n} minutes after it was first seen`);
  }
  assert.deepEqual(await it.poll(), failed("a", "b", "c"));
  assert.match(it.ono.prompts.at(-1).text, /3 failed, 0 passed, 1 still running/);
  assert.deepEqual(await it.see({ a: F, b: F, c: F, d: F, z: null }), []);
  assert.deepEqual(await it.polls(29), []);
  assert.deepEqual(await it.poll(), failed("a", "b", "c", "d"));
});

test("an unknown word of GitHub's holds a failure up no longer than that either", async () => {
  const it = await watching();
  await it.see({ a: F, b: null });
  assert.deepEqual(await it.see({ a: F, b: F, c: "SOMETHING_NEW" }), []);
  assert.deepEqual(await it.polls(30), failed("a", "b"));
});

test("a clock that is put back does not make a failure wait longer than half an hour", async () => {
  const it = await watching();
  await it.see({ a: F, z: null });
  assert.deepEqual(await it.see({ a: F, b: F, z: null }), []);
  it.hub.now -= 5 * 60 * MINUTE;
  assert.deepEqual(await it.polls(31), failed("a", "b"));
});

test("a failure that has waited its time and finds nobody is still told as soon as there is somebody", async () => {
  const it = await watching();
  const { orchestrator } = it.ono;
  await it.see({ a: F, z: null });
  await it.see({ a: F, b: F, z: null });
  it.ono.orchestrator = async () => null;
  assert.deepEqual(await it.polls(45), []);
  it.restart();
  it.ono.orchestrator = orchestrator;
  assert.deepEqual(await it.poll(), failed("a", "b"));
});

test("a push ends the wait, and the clock of the old head does not count for the new one", async () => {
  const it = await watching();
  await it.see({ a: F, z: null });
  await it.see({ a: F, b: F, z: null });
  await it.polls(20);
  it.hub.push(7, 2);
  assert.deepEqual(await it.polls(20), []);
  assert.deepEqual(await it.see({ b: F, z: null }), failed("b"), "the first of its head");
  assert.deepEqual(await it.see({ b: F, c: F, z: null }), []);
  assert.deepEqual(await it.polls(29), []);
  assert.deepEqual(await it.poll(), failed("b", "c"));
});

test("the checks have settled 30 seconds after the last one ended, and no sooner", async () => {
  for (const [seconds, told] of [[10, []], [29, []], [30, failed("a", "b")]]) {
    const it = await watching();
    assert.deepEqual(await it.see({ a: F, b: null }), failed("a"));
    // The look is a minute later.
    assert.deepEqual(await it.see({ a: F, b: F }, (seconds - 60) * SECOND), told, `${seconds} s after it ended`);
  }
});

test("a close ends the wait, and once it is open again, what was not told waits as long as anything else", async () => {
  const it = await watching();
  assert.deepEqual(await it.see({ a: F, z: null }), failed("a"));
  assert.deepEqual(await it.see({ a: F, b: F, z: null }), []);
  it.hub.change(7, { state: "CLOSED" });
  assert.deepEqual(await it.polls(40), ["7 closed"]);
  it.hub.change(7, { state: "OPEN" });
  assert.deepEqual(await it.polls(30), []);
  assert.deepEqual(await it.poll(), failed("a", "b"));
});

test("failures that were muted do not use up those that come after, and what waited while muted is not told later", async () => {
  const it = await watching({ mute: ["checks-fail"] });
  assert.deepEqual(await it.see({ a: F, b: null, c: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, c: null }), []);
  it.mute = [];
  it.restart();
  assert.deepEqual(await it.see({ a: F, b: F, c: OK }), [], "it was there while it was muted");
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F }), failed("c"));
});

test("how long a failure has waited is written down only while it waits", async () => {
  const it = await watching();
  const written = () => JSON.parse(it.saved).repos[REPO].prs[7];
  await it.see({ a: F, b: null });
  assert.equal("untoldSince" in written(), false);
  await it.see({ a: F, b: F, c: null });
  assert.equal(written().untoldSince, it.hub.now);
  await it.see({ a: F, b: F, c: OK });
  assert.equal("untoldSince" in written(), false);
});

/** What c645c9b and 59c0917 have written, which had the same fields. */
const oldState = announced => JSON.stringify({
  version: 1, wakes: {}, told: {}, silence: null, missingSince: null, sending: {},
  repos: { [REPO]: { baselinedAt: 1, prs: { 7: {
    state: "OPEN", headSha: sha(1), checksState: "fail", mergeable: "MERGEABLE", reviewState: "NONE", trusted: 0, outsiders: 0, announced,
  } } } },
});
const event = (kind, ...names) => `checks-${kind}-${setOf(...names)}`;

test("a state.json of c645c9b, which told each set while the others ran, does not use up the last one", async () => {
  const it = await watching();
  it.restart(oldState([event("fail", "a"), event("fail", "a", "b")]));
  assert.deepEqual(await it.see({ a: F, b: F, c: F, d: null }), []);
  assert.deepEqual(await it.see({ a: F, b: F, c: F, d: F }), failed("a", "b", "c", "d"));
});

test("with a state.json of 59c0917, a failure that it had dropped is told", async () => {
  const it = await watching();
  it.restart(oldState([event("fail", "a"), event("fail", "a", "b"), event("pass-after", "a", "b")]));
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F }), failed("c"));
  it.restart(oldState([event("fail", "a"), event("fail", "a", "b")]));
  assert.deepEqual(await it.see({ a: OK, b: OK, c: F }), failed("c"));
  assert.deepEqual(await it.polls(5), []);
});
