// Regression tests for Worker.start cleanup on partial Miniflare initialization failure.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { test } from "node:test";
import { Worker } from "./support/worker.mjs";

const workerTempDirs = async () => new Set((await readdir(tmpdir())).filter(name => name.startsWith("ono-worker-")));

test("Worker.start disposes Miniflare and removes its temp dir on real partial init failure", async () => {
  const before = await workerTempDirs();
  const afterHooks = [];
  let caught;
  try {
    await Worker.start({ after: fn => afterHooks.push(fn) }, { script: "export default {;" });
  } catch (error) {
    caught = error;
  }
  assert.ok(caught, "expected Worker.start to reject on invalid worker script");
  assert.equal(caught.code, "ERR_RUNTIME_FAILURE");
  const leaked = [...await workerTempDirs()].filter(name => !before.has(name));
  assert.deepEqual(leaked, [], `leaked temp directories: ${leaked.join(", ")}`);
  // Any registered teardown hook must remain idempotent and never fail after failed-start cleanup.
  for (const hook of afterHooks) await hook();
});

test("Worker.start disposes partially initialized Miniflare, removes temp dir, and preserves original error", async () => {
  const original = Object.assign(new Error("EPERM: operation not permitted, mkdir"), { code: "EPERM" });
  const secondary = new Error("dispose rethrew waitForReadyError");
  const afterHooks = [];
  let createdDir;
  let disposeCalls = 0;

  class FailingReadyMiniflare {
    constructor(options) {
      createdDir = options.resourcePersistencePath;
      assert.ok(existsSync(createdDir), "temp dir should exist before #boot fails");
      this.ready = Promise.reject(original);
      // Avoid unhandledRejection before Worker.#boot awaits ready.
      this.ready.catch(() => {});
    }
    async dispose() {
      disposeCalls += 1;
      throw secondary;
    }
  }

  let caught;
  try {
    await Worker.start(
      { after: fn => afterHooks.push(fn) },
      { createMiniflare: options => new FailingReadyMiniflare(options) },
    );
  } catch (error) {
    caught = error;
  }

  assert.equal(caught, original, "must preserve the exact original startup error");
  assert.equal(disposeCalls, 1, "must dispose the partially initialized Miniflare once");
  assert.equal(existsSync(createdDir), false, "must remove temp directory even when dispose() throws");
  for (const hook of afterHooks) await hook();
  assert.equal(disposeCalls, 1, "registered after hook must be idempotent");
});

test("Worker.start removes temp dir and preserves original error if Miniflare constructor throws", async () => {
  const original = Object.assign(new Error("EPERM: constructor failure"), { code: "EPERM" });
  const afterHooks = [];
  let createdDir;

  let caught;
  try {
    await Worker.start(
      { after: fn => afterHooks.push(fn) },
      {
        createMiniflare(options) {
          createdDir = options.resourcePersistencePath;
          assert.ok(existsSync(createdDir), "temp dir should exist before constructor fails");
          throw original;
        },
      },
    );
  } catch (error) {
    caught = error;
  }

  assert.equal(caught, original, "must preserve the exact original constructor error");
  assert.equal(existsSync(createdDir), false, "must remove temp directory when constructor throws");
  for (const hook of afterHooks) await hook();
});
