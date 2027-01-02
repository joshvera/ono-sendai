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
  const source = join(dir, "models.spock");
  const spock = join(dir, "spock");
  writeFileSync(spock, `#!/usr/bin/env node
const args = process.argv.slice(2);
const spec = args.at(-1);
const candidates = JSON.parse(process.env.FIXTURE_MODELS);
if (args.includes("--max-distinct")) {
  const exit = Number(process.env.FIXTURE_DISCOVERY_EXIT);
  const capped = exit !== 0;
  const message = process.env.FIXTURE_DISCOVERY_ERROR || "stopped after 2 distinct states (limit 1)";
  const outcome = capped ? { kind: "error", message } : { kind: "ok" };
  for (const model of candidates) {
    console.log(JSON.stringify({ spec, model, outcome, passed: !capped, expectation_matched: !capped }));
  }
  process.exit(exit);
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

  return (args, { declarations = models, reports = declarations, discoveryExit = 150, discoveryError = "", failure = "" } = {}) => {
    const text = [
      "// model line_comment {}",
      "/* model outer_comment {} /* model inner_comment {} */ model still_comment {} */",
      'const EXAMPLE: String = "/* model quoted {} */";',
      ...declarations.map(model => `model /* declaration name */\n${model} {}`),
    ].join("\n");
    writeFileSync(source, text);
    return spawnSync(process.execPath, [wrapper, ...args.map(arg => arg === spec ? source : arg)], {
      encoding: "utf8",
      env: {
        ...process.env,
        SPOCK_BIN: spock,
        FIXTURE_MODELS: JSON.stringify(reports),
        FIXTURE_DISCOVERY_EXIT: String(discoveryExit),
        FIXTURE_DISCOVERY_ERROR: discoveryError,
        FIXTURE_FAILURE: failure,
      },
    });
  };
}

function checked(stdout) {
  return [...stdout.matchAll(/^(\w+) +\d+ states/gm)].map(([, model]) => model);
}

test("model shards check every model exactly once regardless of report order", t => {
  const run = fixture(t);
  const expected = [["anna", "eli", "ivy"], ["ben", "fay"], ["cal", "gus"], ["dee", "hal"]];
  for (const [index, want] of expected.entries()) {
    const reports = index % 2 === 0 ? models : [...models].reverse();
    const result = run(["--model-shard", `${index + 1}/4`, spec], { reports, discoveryExit: index === 0 ? 0 : 150 });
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
    [roll, { reports: [...models, models[0]] }, /duplicate model names/],
    [roll, { reports: [] }, /no models found/],
  ];
  for (const [args, options, message] of cases) {
    const result = run(args, options);
    assert.equal(result.status, 1, result.stdout);
    assert.match(result.stderr, message);
    assert.deepEqual(checked(result.stdout), []);
  }
});

test("a plain spec still checks all models in the discovered order", t => {
  const reports = [...models].reverse();
  const result = fixture(t)([spec], { reports });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(checked(result.stdout), reports);
});

for (const discoveryExit of [17, 150]) {
  for (const all of [false, true]) {
    test(`exit ${discoveryExit} with partial discovery fails ${all ? "every shard" : "the affected shard"} before checking models`, t => {
      const run = fixture(t);
      const results = [1, 2, 3, 4].map(index => {
        const options = all || index === 1 ? { reports: models.slice(1), discoveryExit } : {};
        return run(["--model-shard", `${index}/4`, spec], options);
      });
      assert.deepEqual(results.map(result => result.status), all ? [1, 1, 1, 1] : [1, 0, 0, 0]);
      const rejected = all ? results : [results[0]];
      for (const result of rejected) {
        assert.equal(result.stdout, "");
        assert.match(result.stderr, discoveryExit === 17 ? /model discovery exited with status 17/ : /missing: anna/);
      }
    });
  }
}

test("equal-sized discovery with an unknown name fails before checking models", t => {
  const result = fixture(t)(["--model-shard", "1/4", spec], { reports: [...models.slice(1), "unknown"] });
  assert.equal(result.status, 1, result.stdout);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /missing: anna; unknown: unknown/);
});

test("a complete list with an unrelated discovery error at exit 150 fails", t => {
  const result = fixture(t)(["--model-shard", "1/4", spec], { discoveryError: "Out of available memory" });
  assert.equal(result.status, 1, result.stdout);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /exit 150 was not a complete bounded result/);
});
