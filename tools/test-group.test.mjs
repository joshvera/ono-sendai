import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { text } from "node:stream/consumers";
import { test } from "node:test";
import { runGroup } from "./test-group.mjs";

test("a failed command keeps its exit code", async () => {
  assert.equal(await runGroup("sh", ["-c", "exit 17"], 10_000), 17);
});

test("timing out a shell also stops the test running under it", async () => {
  // A survivor holds stdout open and reports itself. It ends even if cleanup is broken.
  const script = "(echo ready; sleep 5; echo orphan) & wait";
  const child = spawn(process.execPath, ["tools/test-group.mjs", "1000", "sh", "-c", script]);
  const [[code], output] = await Promise.all([once(child, "exit"), text(child.stdout)]);
  assert.equal(code, 124);
  assert.equal(output, "ready\n");
});
