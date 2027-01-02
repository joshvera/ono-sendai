// Seed only an existing team. The real Worker takes viewer requests, commits
// SQLite and sends assignments to the test host. No team write is enabled.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { patching } from "../test/support/breaking.mjs";
import { acknowledged, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const mode = process.argv[2];
const render = "ono-otp/src/assignment.ts";
const faults = {
  leak: [render, 'const reader = readerOf(project.team, held);', 'const reader = "worker";'],
  no_list: [render, 'const list = teamList(project.team, held);\n  const base', 'const list = "";\n  const base'],
  uncharged_list: [render, '(list ? "\\n\\n" + list : "") + customIn', 'customIn'],
  no_reserve: [render, "list || held.includes(ORCHESTRATOR)", "held.includes(ORCHESTRATOR)"],
  downgrade: ["ono-otp/src/draft.ts", "this.session(id, { assignment });",
    'this.session(id, { assignment: assignment.role === "lead" && !this.knows(id, "leads") ? { ...assignment, role: "worker" } : assignment });'],
  stale: ["ono-otp/src/host.ts", "draft.effects.push(draft.assignmentEffect(id, assignment))",
    'draft.effects.push({ type: "assign", session: id, assignment })'],
};
const edits = [["ono-otp/src/request.ts", "ACCOUNT_ROLES: boolean = false", "ACCOUNT_ROLES: boolean = true"]];
if (mode && mode !== "hook") {
  assert.ok(Object.hasOwn(faults, mode));
  edits.push(faults[mode]);
}
const script = await bundled("../../drive/shared-role-assignment-entry.mjs", [patching("readers", edits)]);
const cleanup = [];
const old = "effort,names,recovery,adopt,park";
const capable = old + ",leads";
const shared = 'Shared "Atlas".';
const worker = shared + "\n\nFor this project's workers only:\nBuild.";
const heading = "\n\nFor the research role only:\n";
const review = "\n\nFor the review role only:\nCheck.";
const local = "Local research.";
const account = "Account research.";
const size = text => JSON.stringify(text).length - 2;
const saved = async (cloud, tab) => (await cloud.stored("sessions")).find(s => s.id === tab.session).assignment;
const messages = (host, at) => host.heard.slice(at).filter(m => m.type === "assign");

// These are the actual socket frames, including a fallback delivered on an old connection.
function hook(...assignments) {
  if (mode !== "hook") return;
  const input = JSON.stringify(assignments);
  const [command, ...args] = process.env.ONO_SHARED_ROLE_HOOK ? [process.env.ONO_SHARED_ROLE_HOOK]
    : ["cargo", "run", "--quiet", "--offline", "--locked", "-j1", "-p", "ono-harnesses", "--example", "shared_role_hook"];
  const lines = execFileSync(command, args, { input, encoding: "utf8" }).trim().split("\n");
  assert.equal(lines.length, assignments.length);
  for (const [i, assignment] of assignments.entries()) {
    const { additionalContext: text } = JSON.parse(lines[i]).hookSpecificOutput;
    assert.ok(text.length <= 10_000 && JSON.stringify(text).length <= 10_000);
    assert.ok(text.includes("Role: " + assignment.role + "\n"));
    assert.ok(text.includes("\n" + assignment.instructions + "\n</ono-assignment"));
    assert.equal(text.includes("report_status"), assignment.role === "worker");
    assert.equal(text.includes("Lead contract, from ono"), assignment.role === "lead");
    assert.equal(text.includes("Orchestrator contract, from ono"), assignment.role === "orchestrator");
  }
}

async function setup() {
  const cloud = await Worker.start({ after: f => cleanup.push(f) }, { script });
  const { project: { id: projectId } } = await cloud.tool("projects_create", {
    name: "Atlas", instructions: shared, workerInstructions: "Build.", orchestratorInstructions: "Plan.",
    workerRoles: { research: local },
  });
  const host = await cloud.host();
  const open = async name => {
    const { agent } = await cloud.tool("agents_create", { workspace: "file://mac/w", harness: "claude-code",
      idempotencyKey: "open-" + name, name, projectId });
    const tab = host.tab(agent.id.slice(host.host.length + 1));
    tab.ready();
    return tab;
  };
  const boss = await open("boss"), busy = await open("busy"), job = await open("job");
  busy.work();
  await acknowledged(host);
  await cloud.disconnect(host);
  const seed = await cloud.fetch("/test/definitions", { method: "POST",
    body: JSON.stringify({ research: account, eng: "Run.", review: "Check." }) });
  assert.equal(seed.status, 200);
  const vacant = { vacantSince: 1, toldVacant: false };
  await cloud.change("projects", projectId, p => ({ ...p,
    team: { orchestrator: "eng", leads: { research: vacant, eng: vacant } } }));
  await cloud.change("sessions", job.session, s => ({ ...s, worksAs: "review" }));
  host.features = old;
  await cloud.connect(host);
  const bind = tab => cloud.asViewer("projects_role", { projectId, role: "research", session: tab?.agentId ?? null });
  const edit = patch => cloud.asViewer("projects_update", { projectId, ...patch });
  return { cloud, host, projectId, boss, busy, job, bind, edit };
}

async function acquire(w) {
  const { cloud, projectId, busy, boss, job, bind, edit } = w;
  await bind(busy);
  await eventually(() => busy.assignment.instructions.includes(local));
  w.original = await saved(cloud, busy);
  const { instructions, role } = w.original;
  if (role !== "lead" || !instructions.startsWith(shared + "\n\nYour lead role: research. Other leads: eng.")
      || !instructions.endsWith(heading + local) || instructions.includes("Build.") || instructions.includes("Plan.")
      || instructions.includes(account) || !same(busy.assignment, { ...w.original, role: "worker" })) return false;
  w.list = instructions.slice(shared.length, -local.length);
  await cloud.asViewer("projects_orchestrate", { projectId, session: boss.agentId });
  await edit({ instructions: shared });
  await eventually(() => boss.assignment.role === "orchestrator" && job.assignment.instructions.includes("Check."));
  const text = boss.assignment.instructions;
  const project = (await cloud.stored("projects"))[0];
  hook(busy.assignment, boss.assignment, job.assignment);
  return busy.turn != null && text.startsWith(shared + "\n\nFor this project's orchestrator only:\nPlan.")
    && text.includes("Your lead role: eng. Other leads: research.") && text.endsWith("For the eng role only:\nRun.")
    && job.assignment.role === "worker" && job.assignment.instructions === worker + review
    && same(project.roleBindings, { eng: boss.session, research: busy.session });
}

async function reconnect(w, features, session, reload = true) {
  const { cloud, host } = w;
  await cloud.disconnect(host);
  if (reload) await cloud.restart();
  host.features = features;
  const at = host.heard.length;
  await cloud.connect(host);
  return eventually(() => messages(host, at).find(m => m.session === session)?.assignment, "fresh assignment");
}

async function replay(w) {
  const { busy, cloud, original } = w;
  const lead = await reconnect(w, capable, busy.session);
  const fallback = await reconnect(w, old, busy.session);
  hook(lead, fallback);
  return same(lead, original) && same(fallback, { ...original, role: "worker" }) && same(await saved(cloud, busy), original);
}

async function remove(w) {
  const { busy, bind, cloud, projectId, boss, original } = w;
  const before = await cloud.everything();
  assert.equal(await cloud.refusedAsViewer("projects_role", { projectId, role: "research", session: boss.agentId }), "invalid_argument");
  assert.deepEqual(await cloud.everything(), before);
  await bind(null);
  await eventually(() => busy.assignment.revision > original.revision);
  const now = await saved(cloud, busy);
  hook(busy.assignment);
  return same(now, busy.assignment) && now.role === "worker" && now.instructions === worker;
}

// Measure the escaped list and heading actually received. No sizing helper in the oracle.
async function limits(w) {
  const { cloud, projectId, edit, list, bind, busy, host } = w;
  await edit({ workerRoles: { research: null } });
  const update = async length => {
    const { roles } = await cloud.tool("roles_list");
    const digest = roles.find(r => r.role === "research").digest;
    const room = length - 1400 - size(list);
    return { role: "research", digest, text: '"'.repeat(Math.floor(room / 2)) + "x".repeat(room % 2) };
  };
  const atomic = async (name, args) => {
    const before = await cloud.everything();
    const at = host.heard.length;
    const { result } = await cloud.rpc("tools/call", { name, arguments: args }, tokenOf("vera", "viewer"));
    return result.structuredContent.error?.code === "invalid_argument" && same(before, await cloud.everything()) && !messages(host, at).length;
  };
  for (const length of [2999, 3000]) {
    const args = await update(length);
    await cloud.asViewer("roles_set", args);
    w.text = args.text;
  }
  if (!await atomic("roles_set", await update(3001))) return false;
  await edit({ workerInstructions: "", orchestratorInstructions: "" });
  const current = JSON.stringify({ name: "Atlas", instructions: shared }).length;
  const pad = n => shared + "x".repeat(n - current);
  for (const n of [5999, 6000]) await edit({ instructions: pad(n) });
  await reconnect(w, capable, busy.session);
  await bind(busy);
  await eventually(() => busy.assignment.role === "lead");
  const actual = busy.assignment;
  hook(actual);
  return actual.instructions === pad(6000) + list + w.text && size(list + w.text) === 1600
    && await atomic("projects_update", { projectId, instructions: pad(6001) })
    && await atomic("roles_set", await update(3001));
}

async function parked(w) {
  const { cloud, host, busy } = w;
  busy.finish();
  await acknowledged(host);
  await cloud.disconnect(host);
  host.tabs.delete(busy.session);
  await cloud.change("sessions", busy.session, s => ({ ...s, compute: "parked", ready: false }));
  const stored = await saved(cloud, busy);
  host.features = old;
  host.answers = false;
  const at = host.heard.length;
  await cloud.connect(host);
  // Follow-ups to a lead belong to its role. Explicitly wake the parked worker.
  const waking = cloud.tool("agents_wake", { agentId: busy.agentId });
  const opens = () => host.heard.slice(at).filter(m => m.type === "host_command" && m.command.name === "agents_wake");
  const open = await eventually(() => opens()[0]);
  assert.notEqual(open.session, busy.session);
  const [first] = messages(host, at).filter(m => m.session === open.session);
  const second = await reconnect(w, capable, open.session, false);
  const third = await reconnect(w, old, open.session, false);
  await eventually(() => opens().length === 3);
  host.carryOut(open);
  await waking;
  const fallback = { ...stored, role: "worker" };
  hook(first.assignment, second, third);
  return same(first.assignment, fallback) && same(second, stored) && same(third, fallback)
    && same(await saved(cloud, busy), stored) && open.role === "worker" && same(opens(), [open, open, open]);
}

const steps = { acquire, replay, remove, limits, parked };
let state, world;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      for (const close of cleanup.splice(0)) await close();
      state = { phase: 0, correct: true };
      world = undefined;
      console.log(JSON.stringify({ state }));
      continue;
    }
    world ??= await setup();
    const check = steps[action.split("::").pop()];
    state = { phase: state.phase + 1, correct: await check(world) };
    console.log(JSON.stringify({ state, outcome: "took" }));
  }
} finally {
  for (const close of cleanup) await close();
}
