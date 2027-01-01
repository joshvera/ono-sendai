// Focused tests for packages/ono-otp/drive/role-account.mjs and its mutation fidelity:
// - Distinguishes refusal with mutated state (verdict = Torn at real transition boundary without
//   inventing returned state) from accepted subset (verdict = Wronged) and intact atomic refusal.
// - Verifies any_target breaks both Build (not_a_member) and Orch (session_in_other_project).
// - Verifies post-change stranger and forged observations and driver invariants.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { roleAccount } from "../drive/role-account.mjs";

const driveDir = new URL("../drive/", import.meta.url);
const readMap = (entries, key) => new Map(entries).get(key);

function runMutated(mutation, script) {
  const code = `
    import { breakRule } from ${JSON.stringify(fileURLToPath(new URL("mutations.mjs", driveDir)))};
    breakRule(${JSON.stringify(mutation)});
    const { roleAccount } = await import(${JSON.stringify(fileURLToPath(new URL("role-account.mjs", driveDir)))});
    const out = await (async () => { ${script} })();
    process.stdout.write(JSON.stringify(out));
  `;
  return JSON.parse(execFileSync(process.execPath, ["--input-type=module", "-e", code], { encoding: "utf8" }));
}

test("intact transition refuses mixed batch atomically with Forbidden and verdict Fine", () => {
  const f = roleAccount();
  assert.equal(f.step("command", [{ Speaks: ["Mac", "MemberTab"] }, { Move: [["Boss", "Member"], "Nowhere"] }]), true);
  const snap = f.snapshot();
  assert.equal(snap.answer, "Forbidden");
  assert.equal(snap.verdict, "Fine");
  assert.equal(readMap(snap.place, "Member"), "Mine");
  assert.equal(readMap(snap.place, "Boss"), "Mine");
  assert.deepEqual(readMap(snap.roles, "Build"), { held: { Some: "Member" }, last: "None" });
});

test("partial_batch mutates state under real transition refusal and driver detects Torn without inventing returned state", () => {
  const { moveSnap, allDeniedSnap, createSnap } = runMutated("partial_batch", `
    const f1 = roleAccount();
    f1.step("command", [{ Speaks: ["Mac", "MemberTab"] }, { Move: [["Boss", "Member"], "Nowhere"] }]);
    const moveSnap = f1.snapshot();

    const f2 = roleAccount();
    f2.step("command", ["Token", { Move: [["Boss", "Member"], "Nowhere"] }]);
    const allDeniedSnap = f2.snapshot();

    const f3 = roleAccount();
    f3.step("command", [{ Speaks: ["Mac", "MemberTab"] }, { Create: ["Boss", "Member"] }]);
    const createSnap = f3.snapshot();

    return { moveSnap, allDeniedSnap, createSnap };
  `);

  assert.equal(moveSnap.answer, "Forbidden");
  assert.equal(moveSnap.verdict, "Torn");
  assert.equal(readMap(moveSnap.place, "Member"), "Nowhere");
  assert.equal(readMap(moveSnap.place, "Boss"), "Mine");
  assert.deepEqual(readMap(moveSnap.roles, "Build"), { held: "None", last: "None" });

  assert.equal(allDeniedSnap.answer, "Forbidden");
  assert.equal(allDeniedSnap.verdict, "Fine");
  assert.equal(readMap(allDeniedSnap.place, "Member"), "Mine");
  assert.equal(readMap(allDeniedSnap.place, "Boss"), "Mine");

  assert.equal(createSnap.answer, "Forbidden");
  assert.equal(createSnap.verdict, "Torn");
  assert.equal(createSnap.created, true);
  assert.equal(readMap(createSnap.place, "Member"), "New");
  assert.equal(readMap(createSnap.place, "Boss"), "Mine");
});

test("partial_batch_accepted commits allowed subset with Accepted and verdict Wronged, distinct from Torn", () => {
  const { moveSnap, allDeniedSnap } = runMutated("partial_batch_accepted", `
    const f1 = roleAccount();
    f1.step("command", [{ Speaks: ["Mac", "MemberTab"] }, { Move: [["Boss", "Member"], "Nowhere"] }]);
    const moveSnap = f1.snapshot();

    const f2 = roleAccount();
    f2.step("command", ["Token", { Move: [["Boss", "Member"], "Nowhere"] }]);
    const allDeniedSnap = f2.snapshot();

    return { moveSnap, allDeniedSnap };
  `);

  assert.equal(moveSnap.answer, "Accepted");
  assert.equal(moveSnap.verdict, "Wronged");
  assert.equal(readMap(moveSnap.place, "Member"), "Nowhere");
  assert.equal(readMap(moveSnap.place, "Boss"), "Mine");
  assert.deepEqual(readMap(moveSnap.roles, "Build"), { held: "None", last: "None" });

  assert.equal(allDeniedSnap.answer, "Forbidden");
  assert.equal(allDeniedSnap.verdict, "Fine");
  assert.equal(readMap(allDeniedSnap.place, "Member"), "Mine");
  assert.equal(readMap(allDeniedSnap.place, "Boss"), "Mine");
});

test("any_target disables foreign-project guards for both Build and Orch", () => {
  const { buildSnap, orchSnap } = runMutated("any_target", `
    const f1 = roleAccount();
    f1.step("command", [{ Speaks: ["Mac", "BossTab"] }, { Give: ["Build", { Some: "Far" }] }]);
    const buildSnap = f1.snapshot();

    const f2 = roleAccount();
    f2.step("command", [{ Speaks: ["Mac", "BossTab"] }, { Give: ["Orch", { Some: "Far" }] }]);
    const orchSnap = f2.snapshot();

    return { buildSnap, orchSnap };
  `);

  assert.equal(buildSnap.answer, "Accepted");
  assert.deepEqual(readMap(buildSnap.roles, "Build"), { held: { Some: "Far" }, last: "None" });

  assert.equal(orchSnap.answer, "Accepted");
  assert.deepEqual(readMap(orchSnap.roles, "Orch"), { held: { Some: "Far" }, last: "None" });
});

test("post-change mixed-caller observations for strangers and forged tabs", () => {
  const f = roleAccount();

  // Boss promotes Member to Orch; OldTab (Member's stale tab) must still be refused.
  assert.equal(f.step("command", [{ Speaks: ["Mac", "BossTab"] }, { Give: ["Orch", { Some: "Member" }] }]), true);
  assert.equal(f.snapshot().answer, "Accepted");
  assert.equal(f.step("command", [{ Speaks: ["Mac", "OldTab"] }, { Give: ["Build", { Some: "By" }] }]), true);
  assert.equal(f.snapshot().answer, "Forbidden");
  assert.equal(f.snapshot().verdict, "Fine");

  // Viewer moves Far into Mine and assigns Build; FarTab on Linux now has say to resign Build.
  assert.equal(f.step("command", ["Viewer", { Move: [["Far"], "Mine"] }]), true);
  assert.equal(f.snapshot().answer, "Accepted");
  assert.equal(f.step("command", ["Viewer", { Give: ["Build", { Some: "Far" }] }]), true);
  assert.equal(f.snapshot().answer, "Accepted");
  assert.equal(f.step("command", [{ Speaks: ["Linux", "FarTab"] }, { Give: ["Build", "None"] }]), true);
  assert.equal(f.snapshot().answer, "Accepted");
  assert.equal(f.snapshot().verdict, "Fine");

  // Viewer promotes By to Orch; ByTab can now shelve Mine, after which Token/Linux+BossTab see Archived/Forbidden.
  assert.equal(f.step("command", ["Viewer", { Give: ["Orch", { Some: "By" }] }]), true);
  assert.equal(f.step("command", [{ Speaks: ["Mac", "ByTab"] }, "Shelve"]), true);
  assert.equal(f.snapshot().archived, true);
  assert.equal(f.step("command", ["Token", { Adopt: { orchestrator: false } }]), true);
  assert.equal(f.snapshot().answer, "Archived");
  assert.equal(f.step("command", [{ Speaks: ["Linux", "BossTab"] }, { Give: ["Orch", { Some: "By" }] }]), true);
  assert.equal(f.snapshot().answer, "Forbidden");

  // Restoring Mine lets Token adopt Guest (acked to done) and then refuse orchestrator retry.
  assert.equal(f.step("command", ["Token", { Patch: { restores: true, drops: false } }]), true);
  assert.equal(f.snapshot().archived, false);
  assert.equal(f.step("command", ["Token", { Adopt: { orchestrator: false } }]), true);
  assert.equal(f.snapshot().answer, "Accepted");
  assert.equal(readMap(f.snapshot().place, "Guest"), "Mine");
  assert.equal(f.step("command", ["Token", { Adopt: { orchestrator: true } }]), true);
  assert.equal(f.snapshot().answer, "Forbidden");
  assert.equal(f.step("command", [{ Speaks: ["Mac", "ByTab"] }, { Adopt: { orchestrator: true } }]), true);
  assert.equal(f.snapshot().answer, "Managed");
});

test("roleAccount rejects unexpected Move targets loudly", () => {
  const f = roleAccount();
  assert.throws(
    () => f.step("command", ["Viewer", { Move: [["By"], "Other"] }]),
    /unexpected Move target: Other/,
  );
});
