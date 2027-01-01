import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";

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
