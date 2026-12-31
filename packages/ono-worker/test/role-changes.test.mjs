import assert from "node:assert/strict";
import { test } from "node:test";
import { acknowledged, bundled, eventually, team } from "./support/worker.mjs";
import { breaking } from "./support/breaking.mjs";

async function setup(t, options) {
  const { worker: cloud, onod, project: { id: projectId }, boss, crew: [member] } = await team(t, 1, options);
  await cloud.tool("projects_update", { projectId, workerRoles: { build: "Build" } });
  const role = session => ({ name: "projects_role", arguments: { projectId, role: "build", session } });
  const promote = session => ({ name: "projects_orchestrate", arguments: { projectId, session } });
  let n = 0;
  const ask = async (session, change, host = onod, project = projectId) => {
    const request = "change-" + ++n;
    host.say({ type: "role_change", session, project, request, change });
    const reply = await eventually(() => host.heard.find(r => r.type === "role_change_result" && r.request === request));
    return reply.error;
  };
  const read = async () => (await cloud.tool("projects_get", { projectId })).project;
  return { cloud, onod, projectId, boss, member, ask, read, role, promote };
}

test("a token supplies neither a viewer nor a tab, even with the right session and an invented principal", async t => {
  const { cloud, onod, projectId, boss, member, read, role, promote } = await setup(t);
  const give = role(member.agentId);
  const { result } = await cloud.rpc("tools/call", {
    ...give, caller: "viewer", _meta: { host: "mac", session: boss.session },
  }, undefined, { "ono-principal": JSON.stringify({ account: "example", role: "viewer" }) });
  assert.equal(result.structuredContent.error.code, "forbidden");
  const handover = promote(member.agentId);
  assert.equal(await cloud.refused(handover.name, handover.arguments), "forbidden");
  await cloud.asViewer(give.name, give.arguments);
  for (const [name, args] of [
    ["projects_create", { name: "New", sessions: [member.agentId] }],
    ["projects_move", { projectId: null, sessions: [member.agentId] }],
    ["projects_update", { projectId, archived: true }],
    ["agents_delete", { agentId: member.agentId, mode: "archive" }],
  ]) assert.equal(await cloud.refused(name, args), "forbidden");
  assert.equal((await read()).roleBindings.build.id, member.agentId);
  member.end();
  await acknowledged(onod);
  assert.equal(await cloud.refused("projects_update", { projectId, workerRoles: { build: null } }), "forbidden");
  assert.equal(await cloud.refused("agents_delete", { agentId: member.agentId, mode: "erase" }), "forbidden");
  assert.equal(await cloud.refused("projects_role", role(null).arguments), "forbidden");
});

test("the worker checks the speaking host, current tab and project on each write, including after handover", async t => {
  const { cloud, onod, projectId, boss, member, ask, read, role, promote } = await setup(t);
  const give = role(member.agentId);
  const linux = await cloud.host("linux");
  assert.match(await ask(boss.session, give, linux), /current tab/);
  assert.match(await ask("missing", give), /current tab/);
  assert.match(await ask(boss.session, give, onod, "elsewhere"), /current tab/);
  assert.match(await ask(member.session, { ...give, caller: "viewer" }), /forbidden/);
  assert.match(await ask(member.session, promote(member.agentId)), /forbidden/);
  assert.match(await ask(boss.session, { ...give, arguments: { ...give.arguments, caller: "viewer" } }), /invalid_argument/);
  assert.match(await ask(boss.session, { name: "projects_update", arguments: { projectId, roleBindings: { build: member.session } } }), /invalid_argument/);
  assert.equal((await read()).roleBindings?.build, undefined);
  await cloud.asViewer("projects_role", role(boss.agentId).arguments);
  assert.match(await ask(member.session, { ...give, arguments: { ...give.arguments, expectedSession: boss.agentId } }), /forbidden/);
  assert.equal(await ask(boss.session, give), null);
  assert.equal((await read()).roleBindings.build.id, member.agentId);
  assert.match(await ask(member.session, role(boss.agentId)), /forbidden/);
  assert.equal(await ask(member.session, role(null)), null);
  assert.equal(await ask(boss.session, promote(member.agentId)), null);
  assert.match(await ask(boss.session, give), /forbidden/);
  assert.equal(await ask(member.session, give), null);
  assert.equal((await read()).orchestrator.id, member.agentId);
  assert.equal(await ask(member.session, role(boss.agentId)), null);
  assert.equal(await ask(member.session, { name: "projects_update", arguments: { projectId, archived: true } }), null);
  assert.match(await ask(member.session, { name: "projects_move", arguments: { projectId: null, sessions: [member.agentId] } }), /forbidden/);
  assert.match(await ask(member.session, { name: "projects_move", arguments: { projectId: null, sessions: [boss.agentId] } }), /forbidden/);
});

test("a tab can change roles only in its own project and a closed tab loses its proof", async t => {
  const { cloud, onod, boss, member, ask, role } = await setup(t);
  const { project } = await cloud.tool("projects_create", { name: "Other" });
  const rename = { name: "projects_update", arguments: { projectId: project.id, name: "Renamed" } };
  assert.match(await ask(boss.session, rename), /forbidden/);
  assert.equal((await cloud.tool("projects_get", { projectId: project.id })).project.name, "Other");
  assert.equal(await ask(boss.session, role(member.agentId)), null);
  assert.equal(await ask(member.session, { name: "projects_create", arguments: { name: "New", sessions: [member.agentId] } }), null);
  assert.match(await ask(member.session, role(null)), /current tab/);
  boss.end();
  await acknowledged(onod);
  assert.match(await ask(boss.session, role(null)), /current tab/);
});

// Run the same calls against workers with exactly one broken rule. Assert the unauthorized transition, not just a different reply.
const broken = async (t, fault, mutation) => setup(t, {
  script: await bundled("../../src/index.ts", [breaking(fault, mutation)]),
});

test("control: treating the token as a viewer lets the member promote itself", async t => {
  const { cloud, member, promote, read } = await broken(t, "token as viewer",
    ["ono-worker/src/account.ts", "caller: reader", 'caller: "viewer"']);
  const change = promote(member.agentId);
  await cloud.tool(change.name, change.arguments);
  assert.equal((await read()).orchestrator.id, member.agentId);
});

test("control: believing the named previous holder lets a different tab transfer the role", async t => {
  const { cloud, member, boss, ask, role, read } = await broken(t, "claimed tab",
    ["ono-worker/src/account.ts", "caller: { host, tab: session }", 'caller: { host, tab: change.arguments.expectedSession.split(":")[1] }']);
  await cloud.asViewer("projects_role", role(boss.agentId).arguments);
  const claim = role(member.agentId);
  claim.arguments.expectedSession = boss.agentId;
  assert.equal(await ask(member.session, claim), null);
  assert.equal((await read()).roleBindings.build.id, member.agentId);
});

test("control: unchecked adoption fills a vacancy with only a token", async t => {
  const { cloud, boss, onod, projectId, read } = await broken(t, "adopt a lead",
    ["ono-otp/src/adoption.ts", "if (orchestrator) {", "if (false) {"]);
  boss.end();
  await acknowledged(onod);
  const guest = onod.start("guest", "Guest");
  guest.ready();
  await eventually(async () => (await cloud.tool("agents_adoptable")).hosts.some(h => h.agents.some(a => a.id === guest.agentId)));
  await cloud.tool("agents_adopt", { projectId, agentId: guest.agentId, orchestrator: true });
  assert.equal((await read()).orchestrator.id, guest.agentId);
});

test("control: protecting projects_move alone lets projects_create take a role", async t => {
  const { cloud, member, boss, read } = await broken(t, "create with sessions",
    ["ono-otp/src/projects.ts", "checkRemoval(draft, source, id)", "projectId && !draft.before.projects.has(projectId) ? undefined : checkRemoval(draft, source, id)"]);
  await cloud.tool("projects_create", { name: "New", sessions: [member.agentId, boss.agentId] });
  assert.equal((await read()).orchestrator, "vacant");
});

test("control: a holder allowed more than resignation can transfer a custom role to another session", async t => {
  const { cloud, member, boss, ask, role, read } = await broken(t, "holder can transfer",
    ["ono-otp/src/role-changes.ts", "to === null && holderOf", "holderOf"]);
  await cloud.asViewer("projects_role", role(member.agentId).arguments);
  assert.equal(await ask(member.session, role(boss.agentId)), null);
  assert.equal((await read()).roleBindings.build.id, boss.agentId);
});

test("control: taking the host from the named tab lets another host hand over its project", async t => {
  const { cloud, boss, member, promote, ask, read } = await broken(t, "claimed host",
    ["ono-worker/src/account.ts", "this.#changeRole(socket, host, message)",
      "this.#changeRole(socket, workerOf(this.#machine.state, message.session).host, message)"]);
  assert.equal(await ask(boss.session, promote(member.agentId), await cloud.host("linux")), null);
  assert.equal((await read()).orchestrator.id, member.agentId);
});

test("control: trusting a stored orchestrator lets a suspended tab strip another session of its role", async t => {
  const { cloud, projectId, boss, member, role, ask, read } = await broken(t, "suspended orchestrator",
    ["ono-otp/src/role-changes.ts", "holderOf(before, project, ORCHESTRATOR)", "storedIn(before.projects.get(project)).held.get(ORCHESTRATOR)"]);
  await cloud.asViewer("projects_role", role(member.agentId).arguments);
  await cloud.asViewer("projects_update", { projectId, archived: true });
  const move = { name: "projects_move", arguments: { projectId: null, sessions: [member.agentId] } };
  assert.equal(await ask(boss.session, move), null);
  await cloud.tool("projects_update", { projectId, archived: false });
  assert.equal((await read()).roleBindings.build, undefined);
});

for (const [action, mutation, call] of [
  ["deleting the vacant role", ["ono-otp/src/projects.ts", "checkChange(draft, old.id, role, null)", "undefined"],
    ({ projectId }) => ["projects_update", { projectId, workerRoles: { build: null } }]],
  ["clearing the vacant role", ["ono-otp/src/projects.ts", "checkChange(draft, projectId, role, targetId)",
    "targetId === null ? undefined : checkChange(draft, projectId, role, targetId)"],
    ({ role }) => ["projects_role", role(null).arguments]],
  ["erasing the ended session", ["ono-otp/src/agents.ts", '(!session.ended || mode === "erase")', "!session.ended"],
    ({ member }) => ["agents_delete", { agentId: member.agentId, mode: "erase" }]],
]) {
  test("control: the token wipes the last holder by " + action + " without permission", async t => {
    const state = await broken(t, action, mutation);
    const { cloud, member, role, onod } = state;
    await cloud.asViewer("projects_role", role(member.agentId).arguments);
    member.end();
    await acknowledged(onod);
    const [before] = await cloud.stored("projects");
    assert.equal(before.lastHolders.build, member.session);
    await cloud.tool(...call(state));
    const [after] = await cloud.stored("projects");
    assert.equal(after.lastHolders?.build, undefined);
  });
}

test("control: counting only current roles lets a token archive the project before a restart", async t => {
  const { cloud, projectId, boss, onod } = await broken(t, "archive before restart",
    ["ono-otp/src/projects.ts", "!old.archived && fields.archived", "!old.archived && fields.archived && storedIn(old).held.size > 0"]);
  boss.end();
  await acknowledged(onod);
  await cloud.tool("projects_update", { projectId, archived: true });
  const [stored] = await cloud.stored("projects");
  assert.equal(stored.lastHolders.orchestrator, boss.session);
  assert.equal(stored.archived, true);
});
