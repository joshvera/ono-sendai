// Stock gates throughout. The fixture came from the Worker at 4f1cedda:
// bind research to a busy member, queue two prompts offline, lose the other
// member's automatic reopen. No new grant or edit during the upgrade.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { decode, encode } from "../src/store.ts";
import { breaking } from "../test/support/breaking.mjs";
import { Onod, Tab } from "../test/support/onod.ts";
import { accessFor, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const faults = {
  stale: ["ono-otp/src/upgrade.ts", "if (state.roles && (!project?.team || project.archived))", "if (state.roles)"],
  repeat: ["ono-otp/src/upgrade.ts", "return isToldAlready(assignment, next) ?", 'return (assignment.role !== "lead" && isToldAlready(assignment, next)) ?'],
  grant: ["ono-otp/src/projects.ts", "ACCOUNT_ROLES || isLead(project, role)", "ACCOUNT_ROLES || project.team"],
  repair: ["ono-otp/src/projects.ts", "const shared = readsAccountRoles(draft.next, old);", "const shared = false;"],
  fallback: ["ono-otp/src/projects.ts", "readsAccountRoles(state, project) && state.roles?.has(role)", "ACCOUNT_ROLES && state.roles?.has(role)"],
  direct: ["ono-otp/src/mailbox.ts", "project.archived && readsAccountRoles(state, project)", "false"],
  inbox: ["ono-otp/src/inbox.ts", "readsAccountRoles(state, owner) ? storedIn(owner)", "false ? storedIn(owner)"],
};
const fault = process.argv[2];
if (fault) assert.ok(Object.hasOwn(faults, fault));
const script = await bundled("../../drive/account-edits-entry.mjs", fault ? [breaking(fault, faults[fault])] : []);
const path = "/test/account-edits";
const old = "effort,names,recovery,adopt,park,inbox";
const capable = old + ",leads";
const read = async cloud => decode(await (await cloud.fetch(path)).text());
async function seed(cloud, state) {
  const response = await cloud.fetch(path, { method: "POST", body: encode(state) });
  assert.equal(response.status, 200);
}

async function barrier(host, session) {
  const request = "check-" + host.heard.length;
  host.say({ type: "ask_unresolved", session, request });
  await eventually(() => host.heard.find(m => m.type === "unresolved_list" && m.request === request), request);
}

async function upgrade(cloud) {
  const before = decode(readFileSync(new URL("./shared-role-readers-4f1cedda.json", import.meta.url), "utf8"));
  const [project] = before.projects.values();
  const id = project.roleBindings.research;
  const busy = before.sessions.get(id);
  const [{ worker, confirmed, ...open }] = before.pendingHostCommands.values();
  assert.ok(busy.activeTurn && busy.assignment.role === "worker" && busy.assignment.instructions.includes("Build."));
  assert.ok(!confirmed && before.sessions.get(worker).compute === "resuming" && before.mailbox.length === 2);
  await seed(cloud, before);
  const saved = (await cloud.stored("sessions")).find(s => s.id === id);
  assert.deepEqual(decode(JSON.stringify(saved)), busy);
  await cloud.restart();
  const after = await read(cloud);
  const assignment = after.sessions.get(id).assignment;
  if (assignment.role !== "lead" || assignment.revision !== busy.assignment.revision + 1
    || !assignment.instructions.startsWith("Shared.\n\nYour lead role: research. Other leads: eng.")
    || !assignment.instructions.endsWith("For the research role only:\nLocal.")
    || /Build\.|Account\./.test(assignment.instructions)) return false;
  const sessions = new Map(before.sessions).set(id, { ...busy, assignment });
  assert.deepEqual(after, { ...before, revision: before.revision + 1, sessions });
  const rows = await cloud.everything();
  await cloud.restart();
  if (!same(await read(cloud), after) || !same(await cloud.everything(), rows)) return false;
  const peer = new Onod("h");
  peer.answers = false;
  for (const features of [old, capable, old]) {
    peer.features = features;
    const at = peer.heard.length;
    await cloud.connect(peer);
    await barrier(peer, id);
    const frames = peer.heard.slice(at);
    const reader = features === capable ? assignment : { ...assignment, role: "worker" };
    assert.deepEqual(frames.filter(m => m.type === "assign" && m.session === id).map(m => m.assignment), [reader]);
    assert.deepEqual(frames.filter(m => m.type === "host_command"), [open]);
    assert.ok(!frames.some(m => m.type === "deliver"));
    await cloud.disconnect(peer);
    await cloud.restart();
    const again = await read(cloud);
    assert.deepEqual(again.sessions.get(id).assignment, assignment);
    assert.equal(again.sessions.get(id).activeTurn, busy.activeTurn);
    for (const key of ["projects", "mailbox", "submissions", "pendingHostCommands"]) assert.deepEqual(again[key], before[key]);
  }
  return true;
}

function team(archived) {
  const a = new Account();
  a.online();
  const projectId = a.project("Atlas");
  a.command({ name: "projects_update", args: { projectId, instructions: "Shared.", workerInstructions: "Build.",
    workerRoles: { research: archived ? "x".repeat(3200) : "Local.", editor: "Edit." } } });
  const lead = a.open(projectId), editor = a.open(projectId);
  for (const [role, session] of [["research", lead], ["editor", editor]]) {
    a.command({ name: "projects_role", args: { projectId, role, session } });
    a.ready(session);
  }
  a.offline();
  const vacant = { vacantSince: 1, toldVacant: false };
  const project = a.state.projects.get(projectId);
  project.team = { orchestrator: "eng", leads: { research: vacant, eng: vacant } };
  if (archived) {
    assert.ok(a.prompt(lead, "lead-mail") && a.prompt(editor, "direct-mail"));
    project.archived = true;
  }
  const roles = new Map([["eng", { text: "Run." }], ["research", { text: "Account." }], ["extra", { text: "New." }]]);
  return { projectId, lead, editor, state: { ...a.state, roles } };
}

async function call(cloud, name, args) {
  const { result } = await cloud.rpc("tools/call", { name, arguments: args }, tokenOf("vera", "viewer"));
  return result.structuredContent.error ?? result.structuredContent;
}

async function ordinary(cloud) {
  const { projectId, editor, state } = team(false);
  await seed(cloud, state);
  await cloud.restart();
  const before = await read(cloud);
  const grant = { projectId, role: "extra", session: "h:" + editor };
  const result = await call(cloud, "projects_role", grant);
  if (result.code !== "invalid_argument" || !same(before, await read(cloud))) return false;
  // The plan's own account-only lead is still assignable.
  await cloud.asViewer("projects_role", { ...grant, role: "eng" });
  const assigned = await read(cloud);
  return assigned.projects.get(projectId).roleBindings.eng === editor
    && assigned.sessions.get(editor).assignment.role === "orchestrator";
}

async function repair(cloud) {
  const { projectId, lead, editor, state } = team(true);
  await seed(cloud, state);
  await cloud.restart();
  const edit = patch => call(cloud, "projects_update", { projectId, ...patch });
  const before = await read(cloud);
  assert.deepEqual(before.mailbox.map(m => m.target), [{ leadOf: projectId, lead: "research" }, { session: editor }]);
  const partial = await edit({ workerRoles: { research: "x".repeat(2400) } });
  if (!partial.project?.archived || !same((await read(cloud)).sessions, before.sessions)) return false;
  const host = new Onod("h");
  host.features = capable;
  for (const id of [lead, editor]) {
    const tab = new Tab(host, id, null);
    host.tabs.set(id, tab);
    tab.ready();
  }
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, lead);
  const deliveries = () => host.heard.filter(m => m.type === "deliver");
  if (deliveries().length) return false;
  const at = host.heard.length;
  const fallback = { workerRoles: { research: null } };
  const sleeping = await read(cloud);
  assert.equal(await cloud.refusedAsViewer("projects_move", { projectId: null, sessions: ["h:" + lead] }), "archived");
  assert.equal(await cloud.refusedAsViewer("agents_wake", { agentId: "h:" + lead }), "archived");
  assert.equal((await edit({ archived: false })).code, "invalid_argument");
  assert.equal((await edit({ archived: false, ...fallback })).code, "invalid_argument");
  assert.deepEqual(await read(cloud), sleeping);
  if (!(await edit(fallback)).project?.archived) return false;
  await barrier(host, lead);
  if (host.heard.slice(at).some(m => ["assign", "deliver", "host_command"].includes(m.type))) return false;
  await cloud.disconnect(host);
  await cloud.restart();
  const fixed = await read(cloud);
  assert.equal(fixed.projects.get(projectId).workerRoles.research, undefined);
  assert.deepEqual(fixed.projects.get(projectId).roleBindings, { research: lead, editor });
  for (const key of ["mailbox", "sessions", "submissions", "inFlight"]) assert.deepEqual(fixed[key], before[key]);
  await cloud.connect(host);
  await barrier(host, lead);
  if (deliveries().length || !(await edit({ archived: false })).project) return false;
  await eventually(async () => {
    const now = await read(cloud);
    return !now.mailbox.length && !now.inFlight.length;
  }, "both prompts taken");
  const reader = host.tab(lead);
  assert.equal(reader.assignment.role, "lead");
  assert.ok(reader.assignment.instructions.endsWith("For the research role only:\nAccount."));
  assert.ok(!reader.assignment.instructions.includes("Build."));
  assert.deepEqual(reader.texts, ["lead-mail"]);
  assert.deepEqual(host.tab(editor).texts, ["direct-mail"]);
  const { project } = await cloud.tool("projects_get", { projectId });
  assert.equal(project.workerRoles.research, "Account.");
  assert.equal(project.roleBindings.research.id, "h:" + lead);
  const query = { kind: "commit", task: "brief", operation: "send-brief", first: editor, conversation: "topic",
    digest: "b".repeat(64), write: { kind: "offer", as: "editor", home: "research" } };
  host.say({ type: "inbox", request: "brief", session: editor, project: projectId, query });
  const result = await eventually(() => host.heard.find(m => m.type === "inbox_result" && m.request === "brief"));
  await cloud.disconnect(host);
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, lead);
  const returned = await read(cloud);
  return result.answer.kind === "written" && deliveries().length === 2 && same(returned.sessions.get(lead).assignment, reader.assignment)
    && before.mailbox.every(({ message }, i) => {
      const receipt = returned.submissions.get(message);
      const tab = i === 0 ? reader : host.tab(editor);
      return receipt?.status === "delivered" && receipt.key.session === tab.session && receipt.key.attempt === tab.pasted[0].attempt;
    });
}

const actions = { upgrade, ordinary, repair };
let state;
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    state = { upgraded: false, gated: false, repaired: false };
    console.log(JSON.stringify({ state }));
    continue;
  }
  const name = action.split("::").pop();
  let close;
  const cloud = await Worker.start({ after: f => close = f }, { script, access: accessFor(["vera"], ["h"]) });
  try {
    const field = { upgrade: "upgraded", ordinary: "gated", repair: "repaired" }[name];
    state[field] = await actions[name](cloud);
    console.log(JSON.stringify({ state, outcome: "took" }));
  } finally {
    await close();
  }
}
