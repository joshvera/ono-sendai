// Regression tests for Worker.start and Worker.restart cleanup on partial Miniflare initialization failure.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { test } from "node:test";
import { Miniflare } from "miniflare";
import { Worker } from "./support/worker.mjs";

test("Worker.start disposes Miniflare and removes its temp dir on real partial init failure", async () => {
  const afterHooks = [];
  let createdDir;
  let caught;
  try {
    await Worker.start(
      { after: fn => afterHooks.push(fn) },
      {
        script: "export default {;",
        createMiniflare(options) {
          createdDir = options.resourcePersistencePath;
          assert.ok(existsSync(createdDir), "temp dir should exist before #boot fails");
          return new Miniflare(options);
        },
      },
    );
  } catch (error) {
    caught = error;
  }
  assert.ok(caught, "expected Worker.start to reject on invalid worker script");
  assert.equal(caught.code, "ERR_RUNTIME_FAILURE");
  assert.equal(typeof createdDir, "string", "expected createMiniflare to receive resourcePersistencePath");
  assert.equal(existsSync(createdDir), false, "must remove owned temp directory on real Miniflare failure");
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

test("Worker.restart disposes failed Miniflare, preserves original ready error, and cleans up on teardown", async () => {
  const original = Object.assign(new Error("EPERM: restart ready failure"), { code: "EPERM" });
  const secondary = new Error("dispose rethrew waitForReadyError on restart");
  const afterHooks = [];
  let attempt = 0;
  let createdDir;
  let firstDisposeCalls = 0;
  let secondDisposeCalls = 0;

  const worker = await Worker.start(
    { after: fn => afterHooks.push(fn) },
    {
      createMiniflare(options) {
        attempt += 1;
        if (attempt === 1) {
          createdDir = options.resourcePersistencePath;
          assert.ok(existsSync(createdDir), "temp dir should exist before initial boot");
          return {
            ready: Promise.resolve(),
            async dispose() {
              firstDisposeCalls += 1;
            },
          };
        }
        assert.equal(options.resourcePersistencePath, createdDir, "restart must reuse the owned temp dir");
        const ready = Promise.reject(original);
        // Avoid unhandledRejection before Worker.#boot awaits ready.
        ready.catch(() => {});
        return {
          ready,
          async dispose() {
            secondDisposeCalls += 1;
            throw secondary;
          },
        };
      },
    },
  );

  let caught;
  try {
    await worker.restart();
  } catch (error) {
    caught = error;
  }

  assert.equal(caught, original, "must preserve the exact original restart boot error");
  assert.equal(firstDisposeCalls, 1, "must dispose previous Miniflare before rebooting");
  assert.equal(secondDisposeCalls, 1, "must dispose partially initialized Miniflare once on restart failure");
  assert.equal(existsSync(createdDir), true, "must retain owned temp dir until registered teardown runs");
  for (const hook of afterHooks) await hook();
  assert.equal(existsSync(createdDir), false, "registered teardown must remove owned temp dir after failed restart");
  assert.equal(firstDisposeCalls, 1, "registered teardown must not re-dispose previous Miniflare");
  assert.equal(secondDisposeCalls, 1, "registered teardown must not re-dispose failed Miniflare");
});

test("Worker.restart preserves original error if Miniflare constructor throws and cleans up on teardown", async () => {
  const original = Object.assign(new Error("EPERM: restart constructor failure"), { code: "EPERM" });
  const afterHooks = [];
  let attempt = 0;
  let createdDir;
  let firstDisposeCalls = 0;

  const worker = await Worker.start(
    { after: fn => afterHooks.push(fn) },
    {
      createMiniflare(options) {
        attempt += 1;
        if (attempt === 1) {
          createdDir = options.resourcePersistencePath;
          assert.ok(existsSync(createdDir), "temp dir should exist before initial boot");
          return {
            ready: Promise.resolve(),
            async dispose() {
              firstDisposeCalls += 1;
            },
          };
        }
        assert.equal(options.resourcePersistencePath, createdDir, "restart must reuse the owned temp dir");
        throw original;
      },
    },
  );

  let caught;
  try {
    await worker.restart();
  } catch (error) {
    caught = error;
  }

  assert.equal(caught, original, "must preserve the exact original restart constructor error");
  assert.equal(firstDisposeCalls, 1, "must dispose previous Miniflare before rebooting");
  assert.equal(existsSync(createdDir), true, "must retain owned temp dir until registered teardown runs");
  for (const hook of afterHooks) await hook();
  assert.equal(existsSync(createdDir), false, "registered teardown must remove owned temp dir after failed restart");
  assert.equal(firstDisposeCalls, 1, "registered teardown must not re-dispose previous Miniflare");
});
