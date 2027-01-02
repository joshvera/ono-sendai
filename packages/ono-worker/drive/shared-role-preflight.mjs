// Compare the disabled, read-only projection with viewer calls in an independent
// disposable account. Only the latter's bundle enables account writes.
import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { decode, encode } from "../src/store.ts";
import { breaking } from "../test/support/breaking.mjs";
import { bundled, tokenOf, Worker } from "../test/support/worker.mjs";

const entry = "../../drive/shared-role-preflight-entry.mjs";
const source = "ono-otp/src/role-preflight.ts";
const limits = "ono-otp/src/role-limits.ts";
const faults = {
  archive_active: [source, "if (project.archived)", "if (false)"],
  skip_suspended: [limits, "const work = state.sessions.get(id)?.worksAs;",
    "if (state.sessions.get(id)?.archived) continue; const work = state.sessions.get(id)?.worksAs;"],
  skip_work: [limits, "rolesForText(rolesStoredFor(project, id), work)", "rolesStoredFor(project, id)"],
  skip_last: [limits, "for (const id of new Set(last.values()))", "for (const id of [])"],
  empty_absent: [source, "state.roles === undefined", "!state.roles?.size"],
  raw_size: [source, "roleSize({}, [role], first)", "text.length"],
  history_blocks: [source, 'roles, "return"', 'roles, "activation"'],
};
const fault = process.argv[2];
if (fault && !Object.hasOwn(faults, fault)) throw new Error("Unknown fault " + fault);
const disabled = await bundled(entry, fault ? [breaking(fault, faults[fault])] : []);
const enabled = await bundled(entry, [breaking("fixture", [
  "ono-otp/src/request.ts", "ACCOUNT_ROLES: boolean = false", "ACCOUNT_ROLES: boolean = true",
])]);

function sized(role, target) {
  const heading = "\n\nFor the " + role + " role only:\n";
  const room = target - (JSON.stringify(heading).length - 2);
  return '"'.repeat(Math.floor(room / 2)) + "x".repeat(room % 2);
}

function fixture(kind) {
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const update = (projectId, fields) => a.command({ name: "projects_update", args: { projectId, ...fields } });
  const bind = (role, session) => a.command({ name: "projects_role", args: { projectId, role, session } });
  const mixed = kind === "mixed";
  // The same name stays local. Only the encoded 1600 fits beside the 1400 reserve.
  const workerRoles = { review: sized("review", mixed ? 1601 : 1600) };
  if (mixed) Object.assign(workerRoles, { vacant: sized("vacant", 3001),
    desk: sized("desk", 1403), alpha: sized("alpha", 1500), beta: sized("beta", 1502) });
  const history = mixed || kind === "history" || kind === "empty";
  if (history) Object.assign(workerRoles, { past: sized("past", 1500), old: sized("old", 1503) });
  update(projectId, { workerRoles });
  bind("review", orchestrator);
  if (history) {
    const last = a.open(projectId);
    bind("past", last);
    bind("old", last);
    a.end(last);
  }
  if (mixed) {
    bind("desk", worker);
    const suspended = a.open(projectId);
    bind("alpha", suspended);
    bind("beta", suspended);
    a.command({ name: "agents_delete", args: { agentId: suspended, mode: "archive" } });
  }
  const other = a.project("Boundary");
  const base = JSON.stringify({ name: "Boundary", instructions: 'Shared "text"\n\nFor this project\'s workers only:\n' }).length;
  update(other, { instructions: 'Shared "text"', workerInstructions: "x".repeat((mixed ? 6001 : 6000) - base) });
  if (mixed || kind === "deferred") {
    const dormant = a.project("Dormant");
    const reader = a.open(dormant);
    update(dormant, { workerRoles: { big: sized("big", 3004) }, orchestratorInstructions: "d".repeat(6100) });
    a.command({ name: "projects_role", args: { projectId: dormant, role: "big", session: reader } });
    update(dormant, { archived: true });
  }
  if (kind === "history") update(projectId, { archived: true });
  a.offline();
  assert.ok(a.prompt(worker, "waiting"));
  // Later snapshots can contain work and teams. Neither is created by this drive's tools.
  const state = { ...a.state };
  if (kind === "empty") state.roles = new Map();
  if (mixed) state.sessions = new Map(state.sessions).set(worker, { ...state.sessions.get(worker), worksAs: "review" });
  if (kind === "team") {
    const project = state.projects.get(other);
    state.projects = new Map(state.projects).set(other, { ...project, archived: true, workerRoles: { review: sized("review", 3600) },
      team: { orchestrator: "review", leads: { review: { vacantSince: 1, toldVacant: false } } } });
  }
  const size = kind === "oversized" ? 3001 : 3000;
  return { state, size, candidate: { role: "review", text: sized("review", size) } };
}

async function snapshot(cloud, method = "GET", data) {
  const response = await cloud.fetch("/test/preflight", { method, body: encode(data) });
  const body = await response.text();
  assert.equal(response.status, 200, body);
  return body && decode(body);
}

async function using(script, state, run) {
  const cleanup = [];
  try {
    const cloud = await Worker.start({ after: fn => cleanup.push(fn) }, { script });
    await snapshot(cloud, "POST", state);
    await cloud.restart();
    return await run(cloud, await snapshot(cloud));
  } finally {
    for (const close of cleanup) await close();
  }
}

async function inspect({ state, candidate }) {
  return using(disabled, state, async (cloud, before) => {
    const { result } = await cloud.rpc("tools/list", {}, tokenOf("vera", "viewer"));
    assert.ok(!result.tools.some(tool => tool.name === "roles_set"));
    assert.ok(before.state.mailbox.length && before.effects.some(effect => effect.type === "assign"));
    const rows = await cloud.everything();
    const { report, ...after } = await snapshot(cloud, "PUT", candidate);
    assert.deepEqual(after, before);
    assert.deepEqual(await cloud.everything(), rows);
    await cloud.restart();
    assert.deepEqual(await snapshot(cloud), before);
    assert.deepEqual(await cloud.everything(), rows);
    return { report, before };
  });
}

// The independent bundle has the original checks even when the projection
// is mutated. Compare complete refusals, including each reader and amount.
async function attempt(cloud, name, args) {
  const rows = await cloud.everything();
  const { result } = await cloud.rpc("tools/call", { name, arguments: args }, tokenOf("vera", "viewer"));
  const { error, role, project } = result.structuredContent;
  if (error) {
    assert.equal(error.code, "invalid_argument");
    assert.deepEqual(await cloud.everything(), rows);
    return error.message;
  }
  if (name === "roles_set") assert.equal(role.text, args.text);
  else assert.equal(project.archived, false);
  return null;
}

async function compare(kind) {
  const data = fixture(kind);
  const { report, before } = await inspect(data);
  const { state, candidate, size } = data;
  return using(enabled, state, async (cloud, initial) => {
    assert.deepEqual(initial.state, before.state);
    const actual = await attempt(cloud, "roles_set", candidate);
    const blockers = report.activation ?? [];
    const projected = report.candidate.excess ? ["review exceeds 3000 by " + report.candidate.excess, ...blockers] : blockers;
    const matches = report.candidate.size === size
      && actual === (projected.length ? "text: " + projected.join(". ") : null);
    if (kind === "mixed") {
      const ono = [...before.state.projects.values()].find(p => p.name === "Ono");
      for (const reason of ["worker exceeds 6000 by 1", "role vacant exceeds 3000 by 1",
        "session " + ono.orchestrator.session + " exceeds 3000 by 1",
        "session " + ono.roleBindings.alpha + " exceeds 3000 by 2",
        "last holder " + ono.lastHolders.past + " exceeds 3000 by 3",
        "session " + ono.roleBindings.desk + " exceeds 3000 by 4"]) assert.ok(actual.includes(reason), reason);
      assert.ok(!actual.includes("Dormant"));
      return matches && report.returns.length === 1 && report.returns[0].problems.length === 3;
    }
    if (kind === "oversized") return matches && actual === "text: review exceeds 3000 by 1";
    assert.equal(actual, null);
    await cloud.restart();
    const active = (await snapshot(cloud)).state;
    assert.equal(active.roles.get("review").text, candidate.text);
    assert.equal(active.revision, before.state.revision + 1);
    if (kind === "empty") return matches && report.activation === null;
    if (kind === "exact") return matches && same(report.activation, []) && !report.returns.length;
    const dormant = [...active.projects.values()].find(p => p.archived);
    const refusal = await attempt(cloud, "projects_update", { projectId: dormant.id, archived: false });
    await cloud.restart();
    const returned = (await snapshot(cloud)).state.projects.get(dormant.id);
    const [check] = report.returns;
    if (kind === "history") {
      assert.equal(refusal, null);
      assert.deepEqual(returned.lastHolders, dormant.lastHolders);
      assert.equal(Object.keys(returned.lastHolders).length, 2);
    } else if (kind === "team") {
      assert.ok(returned.archived);
      assert.match(refusal, /^instructions: Boundary .*role review exceeds 3000 by [1-9]/);
      // A shorter shared fallback is a valid partial repair, even while the
      // vacant lead still needs space for its list and contract before return.
      await cloud.asViewer("projects_update", { projectId: dormant.id, workerRoles: { review: null } });
      await cloud.restart();
      const partial = (await snapshot(cloud)).state.projects.get(dormant.id);
      assert.ok(partial.archived && !partial.workerRoles?.review);
      const again = await attempt(cloud, "projects_update", { projectId: dormant.id, archived: false });
      assert.match(again, /^instructions: Boundary .*lead review exceeds 3000 by [1-9]/);
    } else {
      assert.ok(returned.archived && refusal.includes("orchestrator exceeds 6000") && refusal.includes("role big exceeds 3000 by 4"));
    }
    return matches && check?.projectId === dormant.id
      && refusal === (check.problems.length ? "instructions: " + check.problems.join(". ") : null);
  });
}

let state;
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    state = { exact: false, oversized: false, mixed: false, deferred: false, history: false, team: false, empty: false };
    console.log(JSON.stringify({ state }));
    continue;
  }
  const name = action.split("::").pop();
  state[name] = await compare(name);
  console.log(JSON.stringify({ outcome: "took", state }));
}
