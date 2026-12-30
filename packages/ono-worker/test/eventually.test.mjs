// The tests' own way to wait. It must not blame the worker for a machine that stood still.
import assert from "node:assert/strict";
import { test } from "node:test";
import { eventually } from "./support/worker.mjs";

/** Nothing in this process runs meanwhile, as when the whole machine stands still. */
const standStill = ms => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

test("a machine that stands still for longer than the whole wait does not end it", async () => {
  let isThere = false;
  setTimeout(() => {
    standStill(600);
    // What was waited for needs a moment too, once everything runs again.
    setTimeout(() => { isThere = true; }, 50);
  }, 20);
  await eventually(() => isThere, "what comes after the stall", 300);
});

test("what never comes is given up on after the time that was asked for", async () => {
  const start = Date.now();
  await assert.rejects(eventually(() => false, "nothing", 300), /waited 300 ms for nothing/);
  assert.ok(Date.now() - start >= 300);
});
