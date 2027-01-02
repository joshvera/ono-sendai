// The shipped MCP, Durable Object and host socket. Only the test bundle admits role requests.
// A tab here is the socket peer. Feed the assignments it receives to ono-harnesses itself.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { patching } from "../test/support/breaking.mjs";
import { acknowledged, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const entry = "../../drive/shared-role-assignment-entry.mjs";
const faults = {
  account_gate_only: ["ono-otp/src/roles.ts", "(ACCOUNT_ROLES || ROLE_ASSIGNMENTS)", "ACCOUNT_ROLES"],
  holder_only: ["ono-otp/src/account-roles.ts", "new Set(use.workers)", "new Set()"],
  grant_ignores_work: ["ono-otp/src/projects.ts", "rolesForText(held, draft.next.sessions.get(id)?.worksAs)", "held"],
  lost_assignment: ["ono-otp/src/roles.ts", "rolesForText(held, session.worksAs)", "held"],
  duplicate_text: ["ono-otp/src/assignment.ts", " || held.includes(work)", ""],
  inbox_taken: ["ono-otp/src/inbox.ts", "const held = wanted !== undefined &&",
    "const held = session.worksAs === wanted || wanted !== undefined &&"],
  unescaped: ["ono-otp/src/assignment.ts", "JSON.stringify(text).length - 2", "text.length"],
};
const linked = process.argv[2] === "linked";
const fault = process.argv[linked ? 3 : 2];
if (fault && !Object.hasOwn(faults, fault)) throw new Error("Unknown control " + fault);
const edits = [["ono-otp/src/request.ts", "ROLE_ASSIGNMENTS: boolean = false", "ROLE_ASSIGNMENTS: boolean = true"]];
if (linked) edits.push(["ono-otp/src/request.ts", "ACCOUNT_ROLES: boolean = false", "ACCOUNT_ROLES: boolean = true"]);
if (fault) edits.push(faults[fault]);
const script = await bundled(entry, [patching("assignment", edits)]);
const local = 'Check "Atlas" only.';
const shared = 'Review the "patch".\nCheck the tests.';
const base = { workspace: "file://mac/w", harness: "claude-code" };
const role = "review";
const heading = "\n\nFor the review role only:\n";
const common = "Shared.\n\nFor this project's workers only:\nBuild.";
const harborPadding = "p".repeat(6000 - JSON.stringify({ name: "Harbor", instructions: common }).length);
const harborBase = harborPadding + common;
const cleanup = [];
const t = { after: fn => cleanup.push(fn) };

// Exact JSON budgets, including the two line breaks and role heading. Quotes cost two.
function sized(name, limit) {
  const prefix = "\n\nFor the " + name + " role only:\n";
  const room = limit - (JSON.stringify(prefix).length - 2);
  return '"'.repeat(Math.floor(room / 2)) + "x".repeat(room % 2);
}

async function setup() {
  const cloud = await Worker.start(t, { script });
  const project = async (name, workerRoles) => (await cloud.tool("projects_create", {
    name, instructions: (name === "Harbor" ? harborPadding : "") + "Shared.", workerInstructions: "Build.", workerRoles,
  })).project.id;
  const atlas = await project("Atlas", { review: local, legacy: "No account definition." });
  const harbor = await project("Harbor");
  if (linked) {
    await cloud.asViewer("roles_set", { role, text: shared });
  } else {
    const { result } = await cloud.rpc("tools/list", {}, tokenOf("vera", "viewer"));
    assert.ok(!result.tools.some(tool => tool.name.startsWith("roles_")));
    const seed = await cloud.fetch("/test/definitions", { method: "POST", body: JSON.stringify({
      review: shared, below: sized("below", 2999), exact: sized("exact", 3000), over: sized("over", 3001),
      reserve: sized("reserve", 1600), excess: sized("excess", 1601),
    }) });
    assert.equal(seed.status, 200);
  }
  await cloud.restart();
  if (!linked) {
    const before = await cloud.everything();
    const denied = await cloud.rpc("tools/call", {
      name: "roles_set", arguments: { role: "hidden", text: "Should be unavailable." },
    }, tokenOf("vera", "viewer"));
    assert.ok(denied.error || denied.result.isError);
    assert.deepEqual(await cloud.everything(), before);
  }
  const host = await cloud.host();
  const create = async (name, projectId, role) => {
    const { agent } = await cloud.tool("agents_create", { ...base, idempotencyKey: "create-" + name, name, projectId, role });
    assert.equal(agent.role, role);
    assert.ok(!("worksAs" in agent));
    const tab = host.tab(agent.id.slice(host.host.length + 1));
    tab.ready();
    await acknowledged(host);
    return tab;
  };
  const update = async (tab, role) => (await cloud.tool("agents_update", { agentId: tab.agentId, role })).agent;
  const boss = await create("boss", atlas);
  const holder = await create("holder", atlas);
  await cloud.asViewer("projects_orchestrate", { projectId: atlas, session: boss.agentId });
  await cloud.asViewer("projects_role", { projectId: atlas, role, session: holder.agentId });
  const first = await create("first", atlas, role);
  const second = await create("second", atlas);
  const third = await create("third", harbor, role);
  const fourth = await create("fourth", harbor);
  const outside = await create("outside");
  return { cloud, host, update, atlas, harbor, boss, holder, first, second, third, fourth, outside };
}

// Test the public surface of the unpatched Worker too. It cannot create work, even by update.
async function disabled() {
  const cloud = await Worker.start(t, { script: await bundled(entry) });
  await cloud.fetch("/test/definitions", { method: "POST", body: JSON.stringify({ review: shared }) });
  await cloud.restart();
  await cloud.host();
  const { project } = await cloud.tool("projects_create", { name: "Original" });
  const args = { ...base, projectId: project.id, idempotencyKey: "disabled" };
  assert.equal(await cloud.refused("agents_create", { ...args, role }), "unsupported");
  const { agent } = await cloud.tool("agents_create", args);
  assert.equal(await cloud.refused("agents_update", { agentId: agent.id, role }), "unsupported");
  assert.equal(await cloud.refused("agents_update", { agentId: agent.id, worksAs: role }), "unsupported");
  assert.equal((await cloud.stored("sessions")).length, 1);
}

function hooks(...tabs) {
  const input = JSON.stringify(tabs.map(tab => tab.assignment));
  const output = execFileSync("cargo", ["run", "--quiet", "--locked", "--offline", "-j1", "-p", "ono-harnesses",
    "--example", "shared_role_hook"], { input, encoding: "utf8" });
  const replies = output.trim().split("\n");
  assert.equal(replies.length, tabs.length);
  return replies.map((line, i) => {
    const { additionalContext, hookEventName } = JSON.parse(line).hookSpecificOutput;
    assert.equal(hookEventName, "SessionStart");
    const encoded = JSON.stringify(additionalContext).length;
    assert.ok(encoded <= 10_000, "Claude context exceeded 10000 at " + encoded);
    assert.ok(additionalContext.includes("Role: " + tabs[i].assignment.role + "\n"));
    const { revision, projectName, projectId } = tabs[i].assignment;
    assert.ok(additionalContext.includes('revision="' + revision + '"'));
    assert.ok(additionalContext.includes("Project: " + projectName + " (" + projectId + ")"));
    return additionalContext.split("Project instructions, up to the end of this block:\n")[1].split("\n</ono-assignment")[0];
  });
}

async function unchanged({ cloud, atlas, harbor, first, second, third, fourth, holder, outside }) {
  const projects = await cloud.stored("projects");
  const sessions = await cloud.stored("sessions");
  const member = tab => sessions.find(s => s.id === tab.session);
  return same(projects.find(p => p.id === atlas).roleBindings, { review: holder.session })
    && projects.find(p => p.id === harbor).roleBindings === undefined
    && [first, second, holder].every(tab => member(tab).assignment.projectId === atlas)
    && [third, fourth].every(tab => member(tab).assignment.projectId === harbor) && member(outside).assignment.projectId === null
    && !sessions.some(s => "role" in s || "belongs" in s);
}

async function share(world) {
  const { cloud, update, second, holder, first, third, fourth, outside, atlas } = world;
  const prior = await cloud.stored("sessions");
  const retry = { ...base, idempotencyKey: "create-first", name: "first", projectId: atlas };
  const repeated = await cloud.tool("agents_create", { ...retry, role });
  assert.equal(repeated.created, false);
  assert.equal(repeated.agent.id, first.agentId);
  await cloud.refused("agents_create", { ...retry, role: "below" });
  await cloud.refused("agents_create", { ...base, role, idempotencyKey: "no-project" });
  await cloud.refused("agents_create", { ...base, role: "legacy", projectId: atlas, idempotencyKey: "local-only" });
  await cloud.refused("agents_update", { agentId: outside.agentId, role, name: "forbidden" });
  await cloud.refused("agents_update", { agentId: second.agentId, role: "legacy" });
  await cloud.refused("agents_update", { agentId: second.agentId, worksAs: role });
  assert.deepEqual(await cloud.stored("sessions"), prior);
  const original = holder.assignment;
  assert.equal((await update(second, role)).role, role);
  await update(fourth, role);
  // The address already supplies this text. Taking and dropping the job must be silent.
  await update(holder, role);
  await update(holder, null);
  await update(second, role);
  const sessions = await cloud.stored("sessions");
  const work = sessions.filter(s => s.worksAs === role);
  const saved = tab => sessions.find(s => s.id === tab.session).assignment;
  await eventually(() => [second, fourth, holder].every(tab => same(tab.assignment, saved(tab))), "updated assignments");
  const [one, two, three, four, also] = hooks(first, second, third, fourth, holder);
  return { readers: work.length, bound: await unchanged(world),
    delivered: [first, second, third, fourth, holder].every(tab => tab.assignment.role === "worker")
      && one === common + heading + local && two === one && three === harborBase + heading + shared && four === three
      && first.assignment.revision === 1 && second.assignment.revision === 2,
    once: also === one && same(holder.assignment, original) };
}

async function reload(world) {
  const { cloud, host, first, second, third, fourth, holder } = world;
  const tabs = [first, second, third, fourth, holder];
  const before = tabs.map(tab => tab.assignment);
  host.features += ",inbox";
  await reconnect(world, tabs);
  const { agents } = await cloud.tool("agents_list");
  const named = agents.filter(agent => agent.role === role);
  return { readers: named.length, bound: await unchanged(world),
    delivered: same(tabs.map(tab => tab.assignment), before)
      && same(hooks(...tabs), before.map(a => a.instructions))
      && [first, second, third, fourth].every(tab => named.some(a => a.id === tab.agentId && !("worksAs" in a))) };
}

async function mail({ host, boss, first, second, holder, third, fourth, atlas }) {
  let n = 0;
  const commit = async (tab, write) => {
    const request = "mail-" + ++n;
    const query = { kind: "commit", task: "check", operation: request, first: tab.session,
      conversation: tab.session, digest: String(n).repeat(64), write };
    host.say({ type: "inbox", request, session: tab.session, project: atlas, query });
    return (await eventually(() => host.heard.find(m => m.type === "inbox_result" && m.request === request))).answer;
  };
  const sent = await commit(boss, { kind: "offer", as: "orchestrator", home: role });
  assert.equal(sent.kind, "written");
  await eventually(() => holder.texts.length, "the holder's inbox hint");
  const accept = { kind: "accept", head: sent.digest, challenges: [] };
  const denied = await commit(first, accept);
  const away = await commit(third, accept);
  const received = await commit(holder, accept);
  return { exclusive: denied.reason === "forbidden" && away.reason === "not_a_member" && received.kind === "written"
    && received.position === 2 && holder.texts.length === 1 && holder.texts[0].includes("inbox")
    && [first, second, third, fourth].every(tab => !tab.texts.length) };
}

async function clear(world) {
  const { cloud, update, first, second, third, fourth, holder } = world;
  const before = holder.assignment;
  assert.ok(!("role" in await update(fourth, null)));
  await update(second, null);
  await eventually(() => second.assignment.revision === 3 && fourth.assignment.revision === 3, "role removal");
  const sessions = await cloud.stored("sessions");
  return { readers: sessions.filter(s => "worksAs" in s).length, bound: await unchanged(world),
    once: same(holder.assignment, before), delivered: same(hooks(second, first, third, fourth, holder),
      [common, common + heading + local, harborBase + heading + shared, harborBase, common + heading + local]) };
}

async function limits({ cloud, fourth, update, boss, holder }) {
  assert.equal(JSON.stringify({ name: "Harbor", instructions: fourth.assignment.instructions }).length, 6000);
  for (const name of ["below", "exact"]) {
    await update(fourth, name);
    await eventually(() => fourth.assignment.instructions.includes("For the " + name + " role only:"));
    const [actual] = hooks(fourth);
    assert.equal(JSON.stringify(actual).length - JSON.stringify(harborBase).length, name === "below" ? 2999 : 3000);
  }
  await update(boss, "reserve");
  await eventually(() => boss.assignment.instructions.includes("For the reserve role only:"));
  assert.equal(boss.assignment.role, "orchestrator");
  hooks(boss);
  const before = await cloud.stored("sessions");
  const attempt = async (tab, role) => {
    const { result } = await cloud.rpc("tools/call", { name: "agents_update", arguments: {
      agentId: tab.agentId, name: "must stay unchanged", role,
    } });
    return result.isError === true && result.structuredContent.error.code === "invalid_argument";
  };
  const fits = await attempt(fourth, "over") && await attempt(boss, "excess") && await attempt(holder, "exact");
  return { fits: fits && same(before, await cloud.stored("sessions")) };
}

// A parked tab and a pending deletion can already be on disk when the Worker starts.
async function inactive({ cloud, host, first, second, third, holder, harbor }) {
  second.end();
  await acknowledged(host);
  await cloud.asViewer("projects_update", { projectId: harbor, archived: true });
  await cloud.disconnect(host);
  await cloud.change("sessions", first.session, s => ({ ...s, compute: "parked" }));
  await cloud.change("sessions", holder.session, s => ({ ...s, archived: true }));
  const before = await cloud.stored("sessions");
  for (const tab of [first, second, third, holder]) {
    await cloud.refused("agents_update", { agentId: tab.agentId, role: null, name: "must stay unchanged" });
  }
  await cloud.refused("agents_create", { ...base, role, projectId: harbor, idempotencyKey: "archived" });
  return { protected: same(before, await cloud.stored("sessions")) };
}

async function reconnect({ cloud, host }, tabs) {
  await cloud.disconnect(host);
  await cloud.restart();
  for (const tab of tabs) tab.assignment = null;
  await cloud.connect(host);
  await eventually(() => tabs.every(tab => tab.assignment), "assignments after reconnect");
}

// The linked drive enables both switches in its bundle and uses the same SQLite
// account for the viewer's edits, the assignments and the return from archive.
async function fanout(world) {
  const { cloud, atlas, harbor, first, third, fourth, holder, update } = world;
  await cloud.asViewer("projects_role", { projectId: harbor, role, session: fourth.agentId });
  await update(fourth, role); // The same job and address still supply one copy.
  const tabs = [first, holder, third, fourth];
  await reconnect(world, tabs);
  const before = tabs.map(tab => tab.assignment);
  const { roles } = await cloud.tool("roles_list");
  const text = sized(role, 1500);
  const edit = { role, text, digest: roles[0].digest };
  assert.equal(await cloud.refused("roles_set", edit), "forbidden");
  const { role: edited } = await cloud.asViewer("roles_set", edit);
  const at = id => edited.projects.find(p => p.projectId === id);
  assert.equal(at(atlas).holder, holder.agentId);
  assert.deepEqual(at(atlas).workers, [first.agentId]);
  assert.equal(at(harbor).holder, fourth.agentId);
  assert.deepEqual(new Set(at(harbor).workers), new Set([third.agentId, fourth.agentId]));
  const saved = await cloud.stored("sessions");
  const current = tab => saved.find(s => s.id === tab.session).assignment;
  if (current(third).instructions !== harborBase + heading + text) return { refreshed: false };
  await eventually(() => tabs.every(tab => same(tab.assignment, current(tab))), "account edit on the socket");
  const localText = common + heading + local;
  const accountText = harborBase + heading + text;
  assert.deepEqual(hooks(...tabs), [localText, localText, accountText, accountText]);
  assert.deepEqual(tabs.map((tab, i) => tab.assignment.revision - before[i].revision), [0, 0, 1, 1]);
  await cloud.asViewer("projects_update", { projectId: atlas, workerRoles: { review: null } });
  await reconnect(world, tabs);
  world.digest = edited.digest;
  return { refreshed: same(hooks(...tabs), [common + heading + text, common + heading + text, accountText, accountText]) };
}

async function combinedLimits(world) {
  const { cloud, atlas, harbor, second, third, update } = world;
  const bind = (projectId, tab) => ({ projectId, role: "audit", session: tab.agentId });
  const extra = await cloud.asViewer("roles_set", { role: "audit", text: sized("audit", 1501) });
  await cloud.asViewer("projects_role", bind(atlas, second));
  const before = await cloud.everything();
  // Job then address, address then job. Neither may partially update an agent or a project.
  const grant = await cloud.rpc("tools/call", { name: "projects_role", arguments: bind(harbor, third) }, tokenOf("vera", "viewer"));
  if (grant.result.structuredContent.error?.code !== "invalid_argument") return { atomic: false };
  const change = { agentId: second.agentId, role, name: "must not change" };
  assert.equal(await cloud.refused("agents_update", change), "invalid_argument");
  assert.deepEqual(await cloud.everything(), before);
  await cloud.asViewer("roles_set", { role: "audit", text: sized("audit", 1500), digest: extra.role.digest });
  await cloud.asViewer("projects_role", bind(harbor, third));
  await update(second, role);
  await reconnect(world, [second, third]);
  const expected = "\n\nFor the audit role only:\n" + sized("audit", 1500) + heading + sized(role, 1500);
  assert.deepEqual(hooks(second, third), [common + expected, harborBase + expected]);
  const exact = await cloud.everything();
  assert.equal(await cloud.refusedAsViewer("roles_set", { role, digest: world.digest, text: sized(role, 1501) }), "invalid_argument");
  return { atomic: same(exact, await cloud.everything()) };
}

async function suspended(world) {
  const { cloud, harbor, first, third, fourth } = world;
  await cloud.asViewer("projects_update", { projectId: harbor, archived: true });
  await cloud.tool("agents_prompt", { agentId: third.agentId, requestId: "wait-for-return", text: "resume", delivery: "followUp" });
  const before = await cloud.everything();
  assert.equal(await cloud.refused("agents_update", { agentId: third.agentId, role: null, name: "dormant" }), "archived");
  assert.deepEqual(await cloud.everything(), before);
  const text = "Revised after archiving Harbor.";
  await cloud.asViewer("roles_set", { role, digest: world.digest, text });
  await reconnect(world, [first, third, fourth]);
  assert.equal(hooks(first)[0], common + heading + text);
  assert.ok(!third.assignment.instructions.includes(text) && !fourth.assignment.instructions.includes(text));
  assert.deepEqual(third.texts, []);
  await cloud.asViewer("projects_update", { projectId: harbor, archived: false });
  await eventually(() => third.texts.length && fourth.assignment.instructions.includes(text), "return and prompt");
  const [worker, holder] = hooks(third, fourth);
  const withAudit = harborBase + "\n\nFor the audit role only:\n" + sized("audit", 1500);
  return { resumed: same(third.texts, ["resume"]) && worker === withAudit + heading + text && holder === harborBase + heading + text };
}

const actions = { share, reload, mail, clear, limits, inactive, fanout, combinedLimits, suspended };
const initial = { phase: 0, readers: 0, bound: false, delivered: false, once: false, exclusive: false, fits: false, protected: false };
let world, state;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      for (const close of cleanup.splice(0)) await close();
      state = linked ? { phase: 0, refreshed: false, atomic: false, resumed: false } : initial;
      if (!linked && !fault) await disabled();
      world = undefined;
      console.log(JSON.stringify({ state }));
      continue;
    }
    const step = actions[action.split("::").pop()];
    if (step === share || step === fanout) world = await setup();
    state = { ...state, phase: state.phase + 1, ...await step(world) };
    console.log(JSON.stringify({ state, outcome: "took" }));
  }
} finally {
  for (const close of cleanup) await close();
}
