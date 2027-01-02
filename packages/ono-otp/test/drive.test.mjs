import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { mutations } from "../drive/mutations.mjs";

test("every broken rule has a control that expects a divergence", () => {
  const drive = new URL("../drive/", import.meta.url);
  const specs = [
    ...readdirSync(drive).filter(name => name.endsWith(".spock")).map(name => new URL(name, drive)),
    new URL("../../../specs/custom-worker-roles.spock", import.meta.url),
    new URL("../../../specs/failure-causes.spock", import.meta.url),
    new URL("../../../specs/handoff-commits.spock", import.meta.url),
    new URL("../../../specs/one-copy.spock", import.meta.url),
    new URL("../../../specs/queued-reason.spock", import.meta.url),
    new URL("../../../specs/report-status.spock", import.meta.url),
    new URL("../../../specs/role-change-otp.spock", import.meta.url),
    new URL("../../../specs/role-instructions.spock", import.meta.url),
    new URL("../../../specs/role-timer.spock", import.meta.url),
    new URL("../../../specs/stuck-prompt.spock", import.meta.url),
    new URL("../../../specs/waiting-prompts.spock", import.meta.url),
    new URL("../../../specs/wake-batching.spock", import.meta.url),
  ].map(path => readFileSync(path, "utf8")).join("\n");
  const controls = [...specs.matchAll(/^test (\w+) \{([^}]*)\}/gm)]
    .filter(([, , body]) => /expect = (diverges|refused_enabled);/.test(body));
  const names = controls.map(([, name]) => name);
  assert.equal(new Set(names).size, names.length, "each control must have a unique name");

  const covered = new Set(controls.map(([, name, body]) => {
    // A second scenario for the same rule can append __scenario.
    const [mutation] = name.split("__");
    assert.ok(body.includes(`"${mutation}"]`), `${name} must break the rule it is named after`);
    return mutation;
  }));
  assert.deepEqual([...covered].sort(), Object.keys(mutations).sort());
});
