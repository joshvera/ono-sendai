import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { drives, specs } from "./discover.mjs";

function discover(t, file, source) {
  const root = mkdtempSync(join(tmpdir(), "discover-"));
  t.after(() => rmSync(root, { recursive: true }));
  for (const dir of ["tools/spock", dirname(file)]) mkdirSync(join(root, dir), { recursive: true });
  copyFileSync(new URL("./discover.mjs", import.meta.url), join(root, "tools/spock/discover.mjs"));
  writeFileSync(join(root, file), source);
  return spawnSync(process.execPath, ["tools/spock/discover.mjs"], { cwd: root, encoding: "utf8" });
}

for (const file of ["specs/more/example.spock", "crates/example/drive/empty.spock"]) {
  test(`discovery refuses ${file} without a test block`, t => {
    const result = discover(t, file, "// test example { }\n");
    assert.equal(result.status, 1);
    assert.ok(result.stderr.includes(file), result.stderr);
  });
}

test("a new inline test goes into a drive shard", t => {
  const result = discover(t, "specs/example.spock", "  test example\n{\n}\n");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /^drives=.*specs\/example\.spock/);
});

test("CI partitions the shared-role models and keeps every drive and other spec once", () => {
  const { status, stdout, stderr } = spawnSync(process.execPath, [new URL("./discover.mjs", import.meta.url).pathname], { encoding: "utf8" });
  assert.equal(status, 0, stderr);
  const shards = Object.fromEntries(stdout.trim().split("\n").map(line => [line.slice(0, line.indexOf("=")), JSON.parse(line.slice(line.indexOf("=") + 1))]));
  const filesIn = name => shards[name].flatMap(({ files }) => files.split(" ")).sort();
  assert.deepEqual(filesIn("drives"), [...drives].sort());
  for (const name of ["drives", "specs"]) assert.equal(new Set(shards[name].map(shard => shard.name)).size, shards[name].length);
  assert.deepEqual(shards.drives.filter(({ files }) => files.includes("specs/settle.spock")), [{ name: "settle", files: "specs/settle.spock" }]);
  const shared = "specs/shared-roles.spock";
  const containsShared = ({ files }) => files.split(" ").includes(shared);
  assert.deepEqual(
    shards.specs.filter(shard => !containsShared(shard)).flatMap(({ files }) => files.split(" ")).sort(),
    specs.filter(file => file !== shared),
  );
  assert.deepEqual(shards.specs.filter(containsShared), [1, 2, 3, 4].map(index => ({
    name: `shared-roles-${index}`,
    files: shared,
    model_shard: `${index}/4`,
  })));
  assert.deepEqual(shards.drives.filter(containsShared).map(({ name }) => name), ["rest"]);
});
