import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { decode, encode } from "../src/store.ts";
import { Tab } from "../test/support/onod.ts";
import { patching } from "../test/support/breaking.mjs";
import { accessFor, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const entry = "../../drive/account-edits-entry.mjs";
const faults = {
  assignment_gate_only: ["ono-otp/src/roles.ts", "(ACCOUNT_ROLES || ROLE_ASSIGNMENTS)", "ROLE_ASSIGNMENTS"],
  archive_before_reply: ["ono-otp/src/projects.ts", "if (shared) {", "if (false) {"],
  block_other_project: ["ono-otp/src/projects.ts", "draft.next.sessions.get(worker)?.assignment.projectId === projectId", "true"],
  direct_during_repair: ["ono-otp/src/mailbox.ts", " || dormant(draft.next, session)", ""],
  turn_during_repair: ["ono-otp/src/agents.ts", 'if (dormant(draft.next, agentId)) return { code: "archived" };', ""],
  retry_during_repair: ["ono-otp/src/mailbox.ts", ".filter(({ key }) => !dormant(draft.next, key.session))", ""],
  no_retry_on_return: ["ono-otp/src/projects.ts", "draft.retries.add(key.session);", "continue;"],
  resume_during_repair: ["ono-otp/src/parking.ts", " || dormant(draft.next, id)", ""],
  unchecked: ["ono-otp/src/role-changes.ts", 'if (caller !== "viewer")', "if (false)"],
  stale: ["ono-otp/src/account-roles.ts", "digest !== roleDigest(existing.text)",
    '(digest === undefined || command.name === "roles_remove") && digest !== roleDigest(existing.text)'],
  stale_removal: ["ono-otp/src/account-roles.ts", "digest !== roleDigest(existing.text)",
    'command.name === "roles_set" && digest !== roleDigest(existing.text)'],
  one_limit: ["ono-otp/src/account-roles.ts", "problems.push(...roleProblems(before,",
    "if (project === before.projects.values().next().value) problems.push(...roleProblems(before,"],
  by_name: ["ono-otp/src/inbox.ts", "!addresses.held.has(write.home) && !addresses.last.has(write.home)", "false"],
  one_project: ["ono-otp/src/account-roles.ts", "for (const id of recipients) tell(draft, id);",
    "for (const id of recipients) tell(draft, id); break;"],
  merged: ["ono-otp/src/holders.ts", "return workerRoles[role];",
    'return workerRoles[role] + (roles?.get(role)?.text ?? "");'],
  missing_worker: ["ono-otp/src/role-limits.ts", "rolesForText(rolesStoredFor(project, id), work)", "rolesStoredFor(project, id)"],
  one_reader: ["ono-otp/src/role-limits.ts", "if (!names.some(changed)) continue;",
    "if (mode === \"edit\" && project.archived && problems.length === 0 && size > was) continue; if (!names.some(changed)) continue;"],
  no_partial: ["ono-otp/src/role-limits.ts", "project.archived && size < was", "false"],
  awake: ["ono-otp/src/projects.ts", "if (shared && old.archived && patched.archived) return undefined;", ""],
  history_grows: ["ono-otp/src/role-limits.ts", "historical ? size <= was", "historical ? true"],
};
const fault = process.argv[2];
if (fault && !Object.hasOwn(faults, fault)) throw new Error("unknown fault " + fault);
const enabled = ["ono-otp/src/request.ts", "ACCOUNT_ROLES: boolean = false", "ACCOUNT_ROLES: boolean = true"];
const script = await bundled(entry, [patching("edits", fault ? [enabled, faults[fault]] : [enabled])]);
const cleanup = [];
const path = "/test/account-edits";
const roles = texts => new Map(Object.entries(texts).map(([name, text]) => [name, { text }]));
const digest = text => "role:v1:" + JSON.stringify(text);

function fixture(archive = false, secondReader = false, ended = false) {
  const a = Account.team();
  const { projectId: atlas, orchestrator: boss, worker } = a;
  const harbor = a.project("Harbor");
  const holder = a.open(harbor);
  const reader = a.open(harbor);
  const bind = (projectId, role, session) => a.command({ name: "projects_role", args: { projectId, role, session } });
  for (const projectId of [atlas, harbor]) a.command({ name: "projects_update", args: {
    projectId, instructions: "Shared", workerRoles: { alpha: "Old", beta: "Review", gamma: "Local" },
  } });
  bind(atlas, "alpha", boss);
  bind(atlas, "beta", boss);
  bind(atlas, "gamma", worker);
  bind(harbor, "alpha", holder);
  a.must({ type: "inbox", call: { project: atlas, task: "rain", operation: "offer", digest: "a".repeat(64),
    host: "h", tab: worker, first: worker, conversation: worker, write: { kind: "offer", as: "gamma", home: "alpha" } } });
  a.ready(boss);
  if (ended) a.end(reader);
  a.offline();
  assert.ok(a.prompt(boss, "pending-work"));
  const projects = new Map(a.state.projects);
  projects.set(atlas, { ...projects.get(atlas), archived: archive, workerRoles: archive ? {
    alpha: "a".repeat(1700), beta: "b".repeat(1300), gamma: "c".repeat(1150),
  } : { beta: "Review", gamma: "Local" } });
  projects.set(harbor, { ...projects.get(harbor), workerRoles: { gamma: "Local" } });
  const sessions = new Map(a.state.sessions);
  for (const id of secondReader ? [worker, reader] : [reader]) sessions.set(id, { ...sessions.get(id), worksAs: "alpha" });
  const definitions = archive ? { alpha: "A".repeat(2000), beta: "B".repeat(300) } : { alpha: "Old", beta: "Review" };
  const state = { ...a.state, projects, sessions, roles: roles(definitions) };
  return { state, atlas, harbor, boss, worker, holder, reader };
}

async function load(cloud, state) {
  const seed = await cloud.fetch(path, { method: "POST", body: encode(state) });
  assert.equal(seed.status, 200, await seed.text());
  await cloud.restart();
}
async function read(cloud) {
  const response = await cloud.fetch(path);
  assert.equal(response.status, 200);
  return decode(await response.text());
}
async function call(cloud, name, args, actor = "viewer") {
  const { result, error } = await cloud.rpc("tools/call", { name, arguments: args }, tokenOf("vera", actor));
  if (error) return error;
  return result.structuredContent.error ?? result.structuredContent;
}
const edits = { alpha: null, beta: null };
const reverse = { beta: null, alpha: null };

// Compare all state at the refusal boundary, including revision, assignments, prompts and inbox.
async function refused(cloud, name, args, actor, code = "invalid_argument") {
  const before = await read(cloud);
  const result = await call(cloud, name, args, actor);
  return result.code === code && same(before, await read(cloud));
}

const update = (cloud, projectId, patch) => call(cloud, "projects_update", { projectId, ...patch });
const replace = (cloud, role, text, from) => call(cloud, "roles_set", { role, text, digest: digest(from) });
const sameMail = (a, b) => ["mailbox", "inbox", "inboxHints", "inFlight", "unresolved", "retained"]
  .every(key => same(a[key], b[key]));

async function compete(cloud) {
  const { state, boss, holder, reader, worker, atlas, harbor } = fixture();
  // The Harbor worker also holds a large role. Only that reader would exceed 3,000.
  state.projects.get(harbor).workerRoles.extra = "z".repeat(2300);
  state.projects.get(harbor).roleBindings.extra = reader;
  await load(cloud, state);
  const before = await read(cloud);
  assert.equal(before.inbox.size, 1);
  assert.equal(before.mailbox.length, 1);
  // An account editor still cannot assign work when only B is enabled.
  if (!await refused(cloud, "agents_update", { agentId: "h:" + worker, role: "alpha" }, "viewer", "unsupported")) return false;
  if (!await refused(cloud, "agents_create", {
    workspace: "file://h/w", projectId: atlas, idempotencyKey: "no-assignment", role: "alpha",
  }, "viewer", "unsupported")) return false;
  const readRole = async () => (await cloud.tool("roles_list")).roles.find(r => r.role === "alpha");
  const left = await readRole();
  const right = await readRole();
  const edit = { role: "alpha", digest: left.digest, text: 'New "instructions".' };
  const allowed = await refused(cloud, "roles_set", edit, "mcp", "forbidden");
  if (!allowed) return false;
  if (!await refused(cloud, "roles_set", { ...edit, text: "N".repeat(800) })) return false;
  const saved = await cloud.asViewer("roles_set", edit);
  assert.equal(saved.role.text, edit.text);
  const rejected = await refused(cloud, "roles_set", { ...edit, text: "second", digest: right.digest });
  if (!rejected) return false;
  await cloud.restart();
  const next = await read(cloud);
  const now = await readRole();
  const local = (await cloud.tool("projects_get", { projectId: atlas })).project;
  const got = id => next.sessions.get(id).assignment;
  return same(now, saved.role) && now.digest !== left.digest && sameMail(next, before)
    && now.projects.find(p => p.projectId === atlas)?.holder === "h:" + boss
    && now.projects.find(p => p.projectId === harbor)?.workers.includes("h:" + reader)
    && local.workerRoles.alpha === edit.text && local.roleBindings.alpha.id === "h:" + boss
    && [boss, holder, reader].every(id => got(id).instructions.includes(edit.text)
      && got(id).revision === before.sessions.get(id).assignment.revision + 1)
    && same(got(worker), before.sessions.get(worker).assignment) && same(next.projects, before.projects);
}

async function fallback(cloud) {
  const { state, atlas, boss, holder } = fixture();
  state.projects.get(atlas).workerRoles.alpha = "Old";
  await load(cloud, state);
  const before = await read(cloud);
  const saved = await replace(cloud, "alpha", "Account", "Old");
  assert.ok(saved.role.projects.some(p => p.local && p.projectId === atlas));
  const local = await read(cloud);
  assert.equal(local.sessions.get(holder).assignment.instructions.includes("Account"), true);
  assert.deepEqual(local.sessions.get(boss), before.sessions.get(boss));
  const refreshed = await update(cloud, atlas, { instructions: "Changed" });
  assert.ok(refreshed.project);
  const text = (await read(cloud)).sessions.get(boss).assignment.instructions;
  if (text.includes("Account") || !text.includes("Old")) return false;
  const switched = await update(cloud, atlas, { workerRoles: { alpha: null } });
  assert.equal(switched.project.roleBindings.alpha.id, "h:" + boss);
  await cloud.restart();
  const next = await read(cloud);
  const after = next.sessions.get(boss).assignment.instructions;
  return after.includes("Account") && !after.includes("Old") && sameMail(before, next)
    && !("alpha" in next.projects.get(atlas).workerRoles);
}

async function atomic(cloud) {
  const { state, atlas } = fixture(true, true);
  await load(cloud, state);
  const args = { projectId: atlas, workerRoles: edits };
  if (!await refused(cloud, "projects_update", args, "mcp", "forbidden")) return false;
  const before = await read(cloud);
  const rejected = await refused(cloud, "projects_update", args);
  await cloud.restart();
  return rejected && same(before, await read(cloud));
}

async function batch(cloud, workerRoles) {
  const { state, atlas } = fixture(true);
  await load(cloud, state);
  const before = await read(cloud);
  assert.ok(await refused(cloud, "projects_update", { projectId: atlas, workerRoles: { alpha: null } }));
  const saved = await update(cloud, atlas, { workerRoles });
  await cloud.restart();
  const after = await read(cloud);
  const project = after.projects.get(atlas);
  return saved.project?.archived === true && project.archived && same(after.sessions, before.sessions)
    && sameMail(after, before) && same(project.roleBindings, before.projects.get(atlas).roleBindings)
    && same(Object.keys(project.workerRoles), ["gamma"]);
}

async function repair(cloud) {
  const { state, atlas, boss } = fixture(true);
  const project = state.projects.get(atlas);
  project.orchestratorInstructions = "q".repeat(7500);
  await load(cloud, state);
  const before = await read(cloud);
  const change = fields => update(cloud, atlas, fields);
  const deny = fields => refused(cloud, "projects_update", { projectId: atlas, ...fields });
  assert.ok(await deny({ orchestratorInstructions: "x".repeat(6800), workerInstructions: "y".repeat(6200) }));
  assert.ok(await deny({ workerRoles: { missing: "New" } }));
  assert.ok(await deny({ workerRoles: { gamma: "not implicated" } }));
  assert.ok(await deny({ archived: false, workerRoles: edits }));
  const partial = await change({ orchestratorInstructions: "x".repeat(6800), workerRoles: { alpha: "a".repeat(1300) } });
  if (!partial.project?.archived) return false;
  const denied = await change({ archived: false });
  assert.ok(denied.message.includes("orchestrator") && denied.message.includes(boss), denied.message);
  const partialState = await read(cloud);
  assert.ok(sameMail(before, partialState) && same(before.sessions, partialState.sessions));
  const host = await cloud.host("h");
  await eventually(() => host.heard.some(m => m.type === "hello"), "partial reconnect");
  const connected = await read(cloud);
  const fixed = await change({ orchestratorInstructions: "Fixed", workerRoles: { alpha: "Fixed", beta: "Fixed" } });
  assert.ok(fixed.project.archived);
  const repaired = await read(cloud);
  assert.ok(sameMail(connected, repaired) && same(connected.sessions, repaired.sessions));
  assert.ok(!host.heard.some(m => m.type === "deliver"));
  await cloud.disconnect(host);
  await cloud.restart();
  const sleeping = await read(cloud);
  assert.deepEqual(sleeping.mailbox, before.mailbox);
  assert.deepEqual(sleeping.inbox, before.inbox);
  assert.deepEqual(sleeping.projects.get(atlas), repaired.projects.get(atlas));
  assert.ok(await refused(cloud, "projects_role", { projectId: atlas, role: "alpha", session: null }, "viewer", "archived"));
  assert.ok(await refused(cloud, "agents_wake", { agentId: "h:" + boss }, "viewer", "archived"));
  if (!await refused(cloud, "projects_move", { projectId: null, sessions: ["h:" + boss] }, "viewer", "archived")) return false;
  const reconnected = await cloud.host("h");
  await eventually(() => reconnected.heard.some(m => m.type === "hello"), "archive reconnect");
  await cloud.asViewer("projects_get", { projectId: atlas });
  assert.ok(!reconnected.heard.some(m => m.type === "deliver"));
  const back = await change({ archived: false });
  assert.equal(back.project.archived, false);
  const mail = await eventually(() => reconnected.heard.find(m => m.type === "deliver"), "return delivers queued mail");
  await cloud.disconnect(reconnected);
  return mail.delivery.session === boss && mail.delivery.text.includes("pending-work");
}

// Simulate a failed open that left an ended predecessor with a historically oversized pair.
async function history(cloud) {
  const { state, reader, harbor } = fixture(false, false, true);
  assert.ok(state.sessions.get(reader).ended);
  const project = state.projects.get(harbor);
  project.archived = true;
  project.lastHolders = { audit: reader, review: reader };
  state.roles.set("audit", { text: "a".repeat(2200) });
  state.roles.set("review", { text: "r".repeat(2200) });
  await load(cloud, state);
  assert.ok((await replace(cloud, "audit", "b".repeat(1800), "a".repeat(2200))).role);
  assert.ok((await replace(cloud, "audit", "c".repeat(1800), "b".repeat(1800))).role);
  if (!await refused(cloud, "roles_set", { role: "audit", digest: digest("c".repeat(1800)), text: "d".repeat(1801) })) return false;
  assert.equal((await update(cloud, harbor, { archived: false })).project.archived, false);
  await cloud.restart();
  assert.deepEqual((await read(cloud)).projects.get(harbor).lastHolders, project.lastHolders);
  await cloud.asViewer("roles_remove", { role: "audit", digest: digest("c".repeat(1800)) });
  await cloud.restart();
  return same((await read(cloud)).projects.get(harbor).lastHolders, { review: reader });
}

async function activation(cloud) {
  const { state, atlas, harbor, boss } = fixture();
  delete state.roles;
  const p = state.projects.get(atlas);
  p.workerRoles.alpha = "a".repeat(1700);
  p.workerInstructions = "w".repeat(6100);
  state.projects.get(harbor).workerRoles.alpha = "Old";
  for (const session of state.sessions.values()) delete session.worksAs;
  state.sessions.get(boss).archived = true;
  await load(cloud, state);
  const legacy = await cloud.tool("roles_list");
  assert.deepEqual(legacy.roles, []);
  assert.ok(legacy.legacy?.some(row => row.projectId === atlas && row.roles.includes("gamma")));
  const first = { role: "new", text: "First" };
  const denied = await call(cloud, "roles_set", first);
  if (!denied.message?.includes(boss) || !denied.message.includes("worker")) return false;
  assert.equal((await read(cloud)).roles, undefined);
  p.archived = true;
  await load(cloud, state);
  assert.ok(await refused(cloud, "roles_set", { ...first, text: '"'.repeat(1500) }));
  const created = await cloud.asViewer("roles_set", first);
  assert.ok(await refused(cloud, "roles_set", first));
  const edited = await replace(cloud, "new", "Second", "First");
  if (!await refused(cloud, "roles_remove", { role: "new", digest: created.role.digest })) return false;
  await cloud.asViewer("roles_remove", { role: "new", digest: edited.role.digest });
  await cloud.restart();
  const name = "Exact";
  const instructions = "w".repeat(6000 - JSON.stringify({ name, instructions: "" }).length);
  assert.ok(await refused(cloud, "projects_create", { name, instructions: instructions + "x" }));
  assert.ok((await cloud.asViewer("projects_create", { name, instructions })).project);
  return (await read(cloud)).roles.size === 0
    && await refused(cloud, "projects_create", { name: "No legacy", workerRoles: { local: "Old" } });
}

async function removal(cloud) {
  const { state, atlas, harbor, reader } = fixture();
  const p = state.projects.get(atlas);
  const other = state.projects.get(harbor);
  delete p.roleBindings.alpha;
  delete other.roleBindings;
  delete state.sessions.get(reader).worksAs;
  await load(cloud, state);
  const remove = { role: "alpha", digest: digest("Old") };
  assert.ok(await refused(cloud, "roles_remove", remove));
  p.workerRoles.alpha = "Kept";
  p.team = { orchestrator: "alpha", leads: { alpha: { vacantSince: 1, toldVacant: false } } };
  await load(cloud, state);
  assert.ok(await refused(cloud, "roles_remove", remove));
  delete p.team;
  state.sessions.get(reader).worksAs = "alpha";
  other.workerRoles.alpha = "Kept";
  await load(cloud, state);
  assert.ok(await refused(cloud, "roles_remove", remove));
  delete state.sessions.get(reader).worksAs;
  delete other.workerRoles.alpha;
  await load(cloud, state);
  const before = await read(cloud);
  await cloud.asViewer("roles_remove", remove);
  await cloud.restart();
  const after = await read(cloud);
  return !after.roles.has("alpha") && sameMail(before, after) &&
    await refused(cloud, "projects_update", { projectId: atlas, workerRoles: { alpha: null } });
}

async function inbox(cloud) {
  const { state, harbor, reader, holder } = fixture(false, false, true);
  state.projects.get(harbor).lastHolders = { beta: reader };
  state.roles.set("empty", { text: "Nobody" });
  await load(cloud, state);
  const host = await cloud.host("h");
  await cloud.disconnect(host);
  host.features += ",inbox";
  await cloud.connect(host);
  const offer = async home => {
    const query = { kind: "commit", task: home, operation: "send-" + home, first: holder,
      conversation: "topic", digest: "b".repeat(64), write: { kind: "offer", as: "alpha", home } };
    host.say({ type: "inbox", request: home, session: holder, project: harbor, query });
    const result = await eventually(() => host.heard.find(m => m.type === "inbox_result" && m.request === home), "inbox reply");
    return result.answer;
  };
  const denied = await offer("empty");
  const accepted = await offer("beta");
  await cloud.disconnect(host);
  return denied.kind === "refused" && accepted.kind === "written";
}

// A reply on the same socket drains earlier Worker messages without guessing how long to wait.
async function barrier(host, session) {
  const request = "check-" + host.heard.length;
  host.say({ type: "ask_unresolved", session, request });
  return eventually(() => host.heard.find(m => m.type === "unresolved_list" && m.request === request), request);
}

const deliveries = host => host.heard.filter(m => m.type === "deliver").map(m => m.delivery);
const prompt = (id, requestId, delivery) => ({ agentId: "h:" + id, requestId: "probe-" + requestId, text: requestId, delivery });

async function dormant(cloud, mode = "active") {
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  a.offline();
  await load(cloud, mode === "legacy" ? a.state : { ...a.state, roles: new Map() });
  const host = await cloud.host("h");
  const tabs = [worker, orchestrator].map(id => new Tab(host, id, null));
  for (const tab of tabs) {
    host.tabs.set(tab.session, tab);
    tab.ready();
  }
  await barrier(host, worker);
  await cloud.disconnect(host);
  await cloud.tool("agents_prompt", prompt(worker, "direct", "followUp"));
  await cloud.tool("agents_prompt", prompt(orchestrator, "by-role", "followUp"));
  const before = await read(cloud);
  assert.deepEqual(before.mailbox.map(m => m.target), [{ session: worker }, { orchestratorOf: projectId }]);
  assert.ok((await update(cloud, projectId, { archived: true })).project.archived);
  assert.ok((await update(cloud, projectId, { instructions: "Repaired" })).project.archived);
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, worker);
  if (mode === "active" && deliveries(host).length) return false;
  if (mode !== "active") {
    assert.deepEqual(tabs.map(t => t.texts), [["direct"], []]);
    await cloud.disconnect(host);
    return true;
  }
  const asleep = await read(cloud);
  assert.deepEqual(asleep.mailbox, before.mailbox);
  assert.deepEqual(asleep.submissions, before.submissions);
  assert.equal(asleep.inFlight.length, 0);
  assert.equal((await update(cloud, projectId, { archived: false })).project.archived, false);
  await eventually(async () => {
    const now = await read(cloud);
    return !now.mailbox.length && !now.inFlight.length;
  }, "both prompts taken");
  await cloud.disconnect(host);
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, worker);
  const after = await read(cloud);
  await cloud.disconnect(host);
  return deliveries(host).length === 2 && same(tabs.map(t => t.texts), [["direct"], ["by-role"]])
    && before.mailbox.every(({ message }, i) => {
      const saved = after.submissions.get(message);
      return saved?.status === "delivered" && saved.key.session === tabs[i].session
        && saved.key.attempt === tabs[i].pasted[0].attempt;
    });
}

async function immediate(cloud) {
  const a = Account.team();
  const { projectId, worker, orchestrator } = a;
  a.tell(worker, { type: "working" });
  a.offline();
  await load(cloud, { ...a.state, roles: new Map() });
  assert.ok((await update(cloud, projectId, { archived: true })).project.archived);
  const host = await cloud.host("h");
  await barrier(host, worker);
  for (const id of [worker, orchestrator]) {
    if (!await refused(cloud, "agents_prompt", prompt(id, "new-turn", "turn"), "mcp", "archived")) return false;
  }
  await cloud.tool("agents_prompt", prompt(worker, "interrupt", "interrupt"));
  await barrier(host, worker);
  const waiting = await read(cloud);
  await cloud.disconnect(host);
  return waiting.mailbox.length === 1 && !host.heard.some(m => m.type === "stop" || m.type === "deliver");
}

async function attempts(cloud) {
  const a = Account.team();
  const { projectId, worker, orchestrator } = a;
  const other = a.open(projectId);
  // The Worker expires attempts after a day. Start them on the Worker's clock.
  a.clock = Date.now();
  a.tick = 0;
  const issue = (id, text, delivery) => {
    a.ready(id);
    assert.ok(a.prompt(id, text, delivery));
    return a.delivery().key;
  };
  const retry = issue(worker, "unanswered", "turn");
  const late = issue(other, "late", "followUp");
  const role = issue(orchestrator, "uncertain", "followUp");
  a.offline();
  await load(cloud, { ...a.state, roles: new Map() });
  assert.ok((await update(cloud, projectId, { archived: true })).project.archived);
  await cloud.restart();
  const host = await cloud.host("h");
  await barrier(host, worker);
  if (deliveries(host).length) return false;
  assert.deepEqual((await read(cloud)).inFlight.map(p => p.key), [retry, late, role]);
  // Receipt ownership survives suspension even though asking again is forbidden.
  host.say({ type: "taken", key: late });
  host.say({ type: "unresolved", key: role });
  const { prompts } = await barrier(host, orchestrator);
  assert.deepEqual(prompts.map(p => p.key), [role]);
  assert.deepEqual(await cloud.post("/api/settle", { ...role, action: "read", seen: prompts[0].seen }), [200]);
  await barrier(host, worker);
  const settled = await read(cloud);
  assert.deepEqual(settled.inFlight.map(p => p.key), [retry]);
  for (const key of [late, role]) {
    const saved = settled.submissions.get(key.message);
    assert.equal(saved.status, "delivered");
    assert.deepEqual(saved.key, key);
  }
  const tab = new Tab(host, worker, null);
  host.tabs.set(worker, tab);
  tab.ready();
  await barrier(host, worker);
  if (deliveries(host).length) return false;
  assert.equal((await update(cloud, projectId, { archived: false })).project.archived, false);
  await barrier(host, worker);
  if (deliveries(host).length !== 1) return false;
  const saved = await eventually(async () => {
    const now = await read(cloud);
    return !now.inFlight.length && now.submissions.get(retry.message);
  }, "the original attempt settled");
  await cloud.disconnect(host);
  return saved.status === "delivered" && same(saved.key, retry) && same(tab.texts, ["unanswered"])
    && deliveries(host)[0].attempt === retry.attempt;
}

async function parked(cloud) {
  const a = Account.team();
  const { projectId, worker } = a;
  a.offline();
  assert.ok(a.prompt(worker, "pending"));
  await load(cloud, { ...a.state, roles: new Map() });
  assert.ok((await update(cloud, projectId, { archived: true })).project.archived);
  const state = await read(cloud);
  state.sessions.get(worker).compute = "parked";
  await load(cloud, state);
  const host = await cloud.host("h");
  await barrier(host, worker);
  const asleep = await read(cloud);
  await cloud.disconnect(host);
  return asleep.sessions.get(worker).compute === "parked" && same(asleep.mailbox, state.mailbox)
    && !host.heard.some(m => m.type === "host_command" || m.type === "deliver");
}

// Drop the first command before the host opens anything. Only the Worker knows its request.
async function lostOpen(cloud, mode = "ok") {
  const a = Account.team();
  const { projectId, worker, orchestrator } = a;
  const other = a.project("Other");
  a.offline();
  a.state.sessions.get(worker).compute = "parked";
  await load(cloud, mode === "legacy" ? a.state : { ...a.state, roles: new Map() });
  const host = await cloud.host("h");
  host.answers = false;
  const opens = () => host.heard.filter(m => m.type === "host_command" && m.command.name === "agents_wake");
  await cloud.tool("agents_prompt", prompt(worker, "reopen", "followUp"));
  await barrier(host, orchestrator);
  const [open] = opens();
  assert.equal(opens().length, 1);
  assert.equal(open.command.args.agentId, worker);
  assert.notEqual(open.session, worker);
  assert.equal(host.tabs.size, 0);
  await cloud.disconnect(host);
  if (!(await update(cloud, other, { archived: true })).project?.archived) return false;
  const pending = await read(cloud);
  const [mail] = pending.mailbox;
  assert.equal(pending.pendingHostCommands.get(open.request).worker, worker);
  assert.equal(pending.sessions.get(worker).compute, "resuming");
  const result = await update(cloud, projectId, { archived: true, instructions: "Must be atomic" });
  const attempted = await read(cloud);
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, orchestrator);
  assert.deepEqual(opens(), [open, open]);
  const replayed = await read(cloud);
  assert.deepEqual(replayed.pendingHostCommands, pending.pendingHostCommands);
  if (mode === "disabled" || mode === "legacy") {
    assert.ok(result.project.archived && replayed.projects.get(projectId).archived);
    await cloud.disconnect(host);
    return true;
  }
  if (replayed.projects.get(projectId).archived || result.code !== "unavailable" || !same(pending, attempted)) return false;

  await cloud.disconnect(host);
  await cloud.connect(host);
  await barrier(host, orchestrator);
  assert.deepEqual(opens(), [open, open, open]);
  if (!await refused(cloud, "projects_update", { projectId, archived: true }, "viewer", "unavailable")) return false;
  if (mode === "failed") host.refusal = "Cannot open this tab";
  host.carryOut(open);
  await barrier(host, orchestrator);
  const settled = await read(cloud);
  assert.ok(!settled.pendingHostCommands.has(open.request));
  assert.ok((await update(cloud, projectId, { archived: true })).project.archived);
  if (mode === "failed") {
    assert.equal(settled.submissions.get(mail.message).status, "failed");
    assert.equal(settled.sessions.get(worker).compute, "parked");
    await cloud.tool("agents_prompt", prompt(worker, "replacement", "followUp"));
  } else {
    // The result settled the request before the new tab was ready.
    assert.deepEqual(settled.mailbox, pending.mailbox);
    host.tab(open.session).ready();
  }
  await barrier(host, orchestrator);
  await cloud.disconnect(host);
  await cloud.restart();
  await cloud.connect(host);
  await barrier(host, orchestrator);
  if (opens().length !== 3 || deliveries(host).length) return false;
  const asleep = await read(cloud);
  assert.ok(asleep.projects.get(projectId).archived);
  // On refusal the supervisor also has a failure signal waiting.
  const prompts = asleep.mailbox.filter(m => m.source.type === "prompt");
  assert.equal(prompts.length, 1);
  assert.deepEqual(prompts[0].target, { session: worker });
  assert.equal((await update(cloud, projectId, { archived: false })).project.archived, false);
  await barrier(host, orchestrator);
  if (mode === "failed") {
    const replacement = opens()[3];
    assert.notEqual(replacement.request, open.request);
    host.refusal = null;
    host.carryOut(replacement);
    host.tab(replacement.session).ready();
  }
  await eventually(async () => (await read(cloud)).submissions.get(prompts[0].message)?.status === "delivered",
    "only the queued prompt delivered after return");
  await cloud.disconnect(host);
  return opens().length === (mode === "failed" ? 4 : 3) && host.tabs.size === 1
    && same(deliveries(host).map(d => d.text), [mode === "failed" ? "replacement" : "reopen"]);
}

const actions = {
  dormant, immediate, attempts, parked, lost_open: c => lostOpen(c), refused_open: c => lostOpen(c, "failed"),
  compete, fallback, atomic, forward: c => batch(c, edits), reverse: c => batch(c, reverse),
  repair, history, activation, removal, inbox,
};
async function checkDisabled() {
  const cloud = await Worker.start({ after: fn => cleanup.push(fn) },
    { script: await bundled(entry), access: accessFor(["vera"], ["h"]) });
  await load(cloud, fixture().state);
  const before = await read(cloud);
  const { result } = await cloud.rpc("tools/list", {}, tokenOf("vera", "viewer"));
  assert.ok(!result.tools.some(tool => tool.name.startsWith("roles_")));
  for (const name of ["roles_set", "roles_remove"]) {
    const args = { role: "alpha", digest: digest("Old"), ...(name === "roles_set" && { text: "New" }) };
    const result = await call(cloud, name, args);
    assert.ok(result.code, JSON.stringify(result));
  }
  assert.deepEqual(await read(cloud), before);
  await dormant(cloud, "disabled");
  assert.ok(await lostOpen(cloud, "disabled"));
}

let cloud, state;
try {
  if (!fault) await checkDisabled();
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      for (const close of cleanup.splice(0)) await close();
      cloud = await Worker.start({ after: fn => cleanup.push(fn) }, { script, access: accessFor(["vera"], ["h"]) });
      if (!fault) {
        await dormant(cloud, "legacy");
        assert.ok(await lostOpen(cloud, "legacy"));
      }
      state = Object.fromEntries(Object.keys(actions).map(name => [name, false]));
      console.log(JSON.stringify({ state }));
      continue;
    }
    const name = action.split("::").pop().replace(/^check_/, "");
    state[name] = await actions[name](cloud);
    console.log(JSON.stringify({ outcome: "took", state }));
  }
} finally {
  for (const close of cleanup) await close();
}
