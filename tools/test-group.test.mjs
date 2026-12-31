import assert from "node:assert/strict";
import { test } from "node:test";
import { run } from "./spock/drive/test-group.mjs";
import { runGroup } from "./test-group.mjs";

test("a deadline can expire while the supervisor starts", async () => {
  assert.equal(await runGroup("sh", ["-c", "sleep 2"], 1), 124);
});

test("a missing command reports the spawn error", async () => {
  await assert.rejects(runGroup("missing-test-command", [], 10_000), { code: "ENOENT" });
});

test("a command killed by a signal keeps its shell status", async () => {
  assert.equal(await runGroup("sh", ["-c", "kill -TERM $$"], 10_000), 143);
});

for (const [cause, status, signal] of [
  ["Alone", 17],
  ["First", 17],
  ["Timeout", 124],
  ["Interrupt", 129, "SIGHUP"],
  ["Interrupt", 130, "SIGINT"],
  ["Interrupt", 143, "SIGTERM"],
]) {
  test(`the wrapper returns ${status} and stops only its own group (${signal ?? cause})`, async () => {
    assert.deepEqual(await run(cause, signal), { cause, status, orphan: false, unowned: false });
  });
}
