import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";

const wrapper = fileURLToPath(new URL("./check.mjs", import.meta.url));
const spec = "specs/shared-roles.spock";
const models = ["anna", "ben", "cal", "dee", "eli", "fay", "gus", "hal", "ivy"];

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "spock-check-"));
  t.after(() => rmSync(dir, { recursive: true }));
  const spock = join(dir, "spock");
  writeFileSync(spock, `#!/usr/bin/env node
const args = process.argv.slice(2);
const spec = args.at(-1);
const candidates = JSON.parse(process.env.FIXTURE_MODELS);
if (args.includes("--max-distinct")) {
  for (const model of candidates) console.log(JSON.stringify({ spec, model }));
  process.exit(1);
}
const exact = args.indexOf("--model");
if (exact === -1 || !candidates.includes(args[exact + 1])) process.exit(2);
const model = args[exact + 1];
const matches = model !== process.env.FIXTURE_FAILURE;
console.log(JSON.stringify({
  spec, model, expected: "ok", distinct: 2, depth: 1, outcome: { kind: "ok" },
  unchecked: [], passed: matches, expectation_matched: matches,
}));
`, { mode: 0o755 });

  return (args, { declarations = models, failure = "" } = {}) => spawnSync(process.execPath, [wrapper, ...args], {
    encoding: "utf8",
    env: {
      ...process.env,
      SPOCK_BIN: spock,
      FIXTURE_MODELS: JSON.stringify(declarations),
      FIXTURE_FAILURE: failure,
    },
  });
}

function checked(stdout) {
  return [...stdout.matchAll(/^(\w+) +\d+ states/gm)].map(([, model]) => model);
}

test("model shards check every model exactly once regardless of report order", t => {
  const run = fixture(t);
  const expected = [["anna", "eli", "ivy"], ["ben", "fay"], ["cal", "gus"], ["dee", "hal"]];
  for (const [index, want] of expected.entries()) {
    const declarations = index % 2 === 0 ? models : [...models].reverse();
    const result = run(["--model-shard", `${index + 1}/4`, spec], { declarations });
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(checked(result.stdout), want);
    assert.match(result.stdout, new RegExp(`^${want.length} expectations matched:`, "m"));
  }
});

test("a selected model's failing verdict fails the shard", t => {
  const result = fixture(t)(["--model-shard", "2/4", spec], { failure: "fay" });
  assert.equal(result.status, 1, result.stdout);
  assert.deepEqual(checked(result.stdout), ["ben", "fay"]);
  assert.match(result.stderr, /fay did not match ok/);
});

test("model sharding rejects invalid, empty and ambiguous selections", t => {
  const run = fixture(t);
  const roll = ["--model-shard", "1/4", spec];
  const cases = [
    [["--model-shard", "0/4", spec], {}, /invalid model shard/],
    [[...roll, "specs/settle.spock"], {}, /exactly one spec/],
    [roll, { declarations: models.slice(0, 3) }, /fewer models than shards/],
    [roll, { declarations: [...models, models[0]] }, /duplicate model names/],
  ];
  for (const [args, options, message] of cases) {
    const result = run(args, options);
    assert.equal(result.status, 1, result.stdout);
    assert.match(result.stderr, message);
    assert.deepEqual(checked(result.stdout), []);
  }
});

test("a plain spec still checks all models in the discovered order", t => {
  const declarations = [...models].reverse();
  const result = fixture(t)([spec], { declarations });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(checked(result.stdout), declarations);
});
