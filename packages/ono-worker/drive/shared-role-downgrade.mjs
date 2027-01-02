// RFD 0021 §6. Seed later-release rows and reload with the shipped gates off.
import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { decode, encode } from "../src/store.ts";
import { patching } from "../test/support/breaking.mjs";
import { bundled, Worker } from "../test/support/worker.mjs";

const faults = {
  omit_task: [" || tasks.length > 0", ""],
  omit_archive: ["[...state.projects.values()].map", "[...state.projects.values()].filter(p => !p.archived).map"],
  omit_team: ["project.team !== undefined", "false"],
  omit_resume: ["pendingResumes: pendingResumes(state)", "pendingResumes: []"],
  new_limit: ["!fitsFor(project, roles)", "projectSize(project, roles.includes(ORCHESTRATOR) ? 'orchestrator' : 'worker') > 6000 || roleSize(project, roles) > 3000"],
};
const fault = process.argv[2];
if (fault && !Object.hasOwn(faults, fault)) throw new Error("Unknown fault " + fault);
const source = "ono-otp/src/role-downgrade.ts";
const edits = fault ? [[source, ...faults[fault]]] : [];
if (fault === "new_limit") edits.push([source, "import { fitsFor }", "import { fitsFor, projectSize, roleSize }"]);
const script = await bundled("../../drive/shared-role-downgrade-entry.mjs", fault ? [patching(fault, edits)] : []);

const plain = projectId => ({ projectId, archived: false, team: false, missingLocal: [], workOnly: [], overLimit: [] });

async function request(cloud, method, data) {
  const response = await cloud.fetch("/", { method, body: encode(data) });
  const body = await response.text();
  assert.equal(response.status, 200, body);
  return body && decode(body);
}

// Compare the actual SQLite rows (including positions) across the First reload
// and the read, as well as the in-memory state and real reconnect effects.
async function inspect(cloud, seed) {
  if (seed) await request(cloud, "POST", seed);
  const rows = await cloud.everything();
  assert.ok(rows.length);
  await cloud.restart();
  const snapshot = await request(cloud, "GET");
  assert.deepEqual(await cloud.everything(), rows);
  assert.equal(snapshot.unchanged, true);
  assert.equal(snapshot.alarm, null);
  assert.ok(snapshot.effects.some(effect => effect.type === "assign"));
  if (seed) assert.deepEqual(snapshot.state, decode(encode(seed)));
  return snapshot;
}

async function legacy(cloud) {
  const a = Account.team();
  a.offline();
  const { report } = await inspect(cloud, a.state);
  return { absent: same(report, { account: "absent", projects: [plain(a.projectId)], pendingResumes: [] }) };
}

// At both sizes each part fits 6000/3000 and each custom name fits separately.
// The quotes, headings and newlines cost extra in the old combined JSON.
async function limits(cloud) {
  const a = Account.team();
  const other = a.project("Harbor");
  const projects = new Map();
  const workerRoles = { alpha: '"'.repeat(560), beta: "b".repeat(1100) };
  for (const [id, holder, size] of [[a.projectId, a.worker, 8000], [other, a.open(other), 8001]]) {
    const p = a.state.projects.get(id);
    const tail = "\n\nFor the alpha role only:\n" + workerRoles.alpha + "\n\nFor the beta role only:\n" + workerRoles.beta;
    const instructions = "x".repeat(size - JSON.stringify({ name: p.name, instructions: tail }).length);
    projects.set(id, { ...p, instructions, workerRoles, roleBindings: { beta: holder, alpha: holder } });
  }
  a.offline();
  const { report } = await inspect(cloud, { ...a.state, projects, roles: new Map() });
  const over = { holder: projects.get(other).roleBindings.alpha, roles: ["alpha", "beta"] };
  return { empty: report.account === "empty", combined: same(report.projects,
    [plain(a.projectId), { ...plain(other), overLimit: [over] }]) };
}

async function addresses(cloud) {
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const harbor = a.project("Harbor");
  const team = a.project("Team");
  const dormant = a.open(harbor);
  const last = a.open(projectId);
  const deleting = a.open(projectId);
  const roles = new Map(["offer", "home", "audit", "done", "eng", "past", "ops", "write", "lead"]
    .map(name => [name, { text: "Shared " + name }]));
  const local = Object.fromEntries([...roles.keys()].map(name => [name, "Local " + name]));
  const bind = (role, session) => a.command({ name: "projects_role", args: { projectId, role, session } });
  a.command({ name: "projects_update", args: { projectId, workerRoles: local } });
  bind("offer", orchestrator);
  bind("home", worker);
  bind("audit", worker);
  bind("eng", worker);
  bind("past", last);
  bind("ops", deleting);
  const write = (tab, task, letter, write) => a.must({ type: "inbox", call: {
    project: projectId, task, operation: write.kind, digest: letter.repeat(64), write,
    host: "h", tab, first: tab, conversation: tab,
  } });
  write(orchestrator, "open", "a", { kind: "offer", as: "offer", home: "home" });
  write(worker, "open", "b", { kind: "challenge", as: "audit", target: "a".repeat(64) });
  write(orchestrator, "closed", "c", { kind: "offer", as: "orchestrator", home: "done" });
  write(orchestrator, "closed", "d", { kind: "close", head: "c".repeat(64), challenges: [], deliveries: [] });
  for (const role of ["offer", "home", "audit"]) bind(role, null);
  a.end(last);
  a.command({ name: "agents_delete", args: { agentId: deleting, mode: "archive" } });
  a.command({ name: "projects_update", args: { projectId: harbor, workerRoles: { eng: local.eng } } });
  a.command({ name: "projects_role", args: { projectId: harbor, role: "eng", session: dormant } });
  a.command({ name: "projects_update", args: { projectId: harbor, archived: true } });
  a.offline();

  // Account definitions cannot stand in for local names. The team lead is vacant.
  const projects = new Map(a.state.projects);
  projects.set(projectId, { ...projects.get(projectId), workerRoles: {} });
  projects.set(harbor, { ...projects.get(harbor), workerRoles: {} });
  projects.set(team, { ...projects.get(team), workerRoles: { lead: local.lead },
    team: { orchestrator: "lead", leads: { lead: { vacantSince: 1, toldVacant: false } } } });
  const sessions = new Map(a.state.sessions);
  sessions.set(worker, { ...sessions.get(worker), worksAs: "write" });
  const { report } = await inspect(cloud, { ...a.state, projects, sessions, roles });
  const byId = id => report.projects.find(p => p.projectId === id);
  const here = byId(projectId);
  const there = byId(harbor);
  const missing = (role, fields) => ({ role, holder: null, suspended: false, last: null, tasks: [], ...fields });
  const names = new Map(here.missingLocal.map(item => [item.role, item]));
  return {
    populated: report.account === "populated" && report.pendingResumes.length === 0,
    task: ["offer", "home", "audit"].every(role => same(names.get(role), missing(role, { tasks: ["open"] }))),
    rights: same(names.get("eng"), missing("eng", { holder: worker }))
      && same(names.get("ops"), missing("ops", { holder: deleting, suspended: true }))
      && same(names.get("past"), missing("past", { last })) && !names.has("done")
      && !names.has("write") && names.size === 6 && same(here.workOnly, [{ role: "write", session: worker }]),
    archive: there?.projectId === harbor && there.archived
      && same(there.missingLocal, [missing("eng", { holder: dormant, suspended: true })]),
    team: same(byId(team), { ...plain(team), team: true }),
  };
}

function resumes() {
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const harbor = a.project("Harbor");
  const expected = [];
  for (const predecessor of [orchestrator, worker]) {
    a.end(predecessor);
    if (predecessor === worker) a.command({ name: "agents_wake", args: { agentId: worker } });
    else a.must({ type: "restart", session: predecessor });
    const [{ request, host, session }] = a.sent("host_command");
    expected.push({ request, host, session, predecessor });
  }
  a.offline();
  const seed = { ...a.state, roles: new Map() };
  const move = projectId => ({ type: "command", caller: "viewer", command: {
    name: "projects_move", args: { sessions: [orchestrator], projectId },
  } });
  const commands = effects => effects.filter(e => e.type === "host_command").map(e => e.request);
  const check = ({ report, state, effects }, project, pending = expected) =>
    same(report.projects, [plain(projectId), plain(harbor)]) && same(report.pendingResumes, pending)
    && same(commands(effects), pending.map(e => e.request))
    && same(state.pendingHostCommands, new Map(pending.map(({ request }) => [request, seed.pendingHostCommands.get(request)])))
    && state.sessions.get(orchestrator).assignment.projectId === project
    && state.projects.get(projectId).orchestrator.session === expected[0].session;
  async function confirm(cloud, { session, request: id }) {
    const effects = await request(cloud, "PUT", { type: "host_result", request: id, session, result: { type: "ok" } });
    assert.deepEqual(effects, []);
    const snapshot = await inspect(cloud);
    assert.equal(snapshot.state.sessions.get(session).ended, null);
    return snapshot;
  }
  return {
    async disconnected(cloud) {
      const initial = await inspect(cloud, seed);
      await request(cloud, "PUT", move(harbor));
      const away = await inspect(cloud);
      return { linked: check(initial, projectId) && check(away, harbor), pending: away.report.pendingResumes.length };
    },
    async reconverge(cloud) {
      await request(cloud, "PUT", move(projectId));
      const snapshot = await inspect(cloud);
      return { back: check(snapshot, projectId), pending: snapshot.report.pendingResumes.length };
    },
    async confirm_holder(cloud) {
      const snapshot = await confirm(cloud, expected[0]);
      assert.ok(check(snapshot, projectId, expected.slice(1)));
      return { pending: snapshot.report.pendingResumes.length };
    },
    async settle(cloud) {
      const snapshot = await confirm(cloud, expected[1]);
      return { settled: check(snapshot, projectId, []), pending: snapshot.report.pendingResumes.length };
    },
  };
}

const cleanup = [];
let cloud, actions, state;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      for (const close of cleanup.splice(0)) await close();
      cloud = await Worker.start({ after: fn => cleanup.push(fn) }, { script });
      actions = { legacy, limits, addresses, ...resumes() };
      state = { absent: false, empty: false, combined: false, populated: false, task: false, rights: false,
        archive: false, team: false, linked: false, back: false, pending: 0, settled: false };
      console.log(JSON.stringify({ state }));
      continue;
    }
    Object.assign(state, await actions[action.split("::").pop()](cloud));
    console.log(JSON.stringify({ outcome: "took", state }));
  }
} finally {
  for (const close of cleanup) await close();
}
