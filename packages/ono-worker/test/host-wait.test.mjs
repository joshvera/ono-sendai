// Focused regression tests for AccountOtp.#hostAnswer (M2, Option A):
// effect-scoped waits for agents_delete/agents_configure, replay waits for agents_adopt/agents_wake/agents_create,
// tab matching, and Option A 30 s bounded-wait semantics.
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { breaking } from "./support/breaking.mjs";
import { acknowledged, bundled, eventually, team, tokenOf, Worker } from "./support/worker.mjs";

const listWorkerTmp = () => new Set(readdirSync(tmpdir()).filter(name => name.startsWith("ono-worker-")));

/** Cleans up any leaked ono-worker-* dir if Worker.start throws partway through boot before t.after runs. */
async function startClean(fn) {
  const before = listWorkerTmp();
  try {
    return await fn();
  } catch (error) {
    for (const name of listWorkerTmp()) {
      if (!before.has(name)) await rm(join(tmpdir(), name), { recursive: true, force: true }).catch(() => {});
    }
    throw error;
  }
}

const raceTimeout = (promise, ms) => Promise.race([
  promise.then(value => ({ settled: true, value })),
  new Promise(resolve => setTimeout(() => resolve({ settled: false }), ms)),
]);

const offered = async cloud => (await cloud.tool("agents_adoptable")).hosts.flatMap(({ agents }) => agents);
const isOffered = (cloud, session) => eventually(async () =>
  (await offered(cloud)).find(({ id }) => id.endsWith(`:${session}`)), `${session} on the list`);

test("ended agents_delete (archive) answers immediately while an earlier live delete is pending and ignores its failure", async t => {
  const { worker: cloud, onod, project, boss, crew: [member] } = await startClean(() => team(t, 1));
  await cloud.tool("projects_update", { projectId: project.id, workerRoles: { build: "Build" } });
  await cloud.asViewer("projects_role", { projectId: project.id, role: "build", session: member.agentId });
  onod.answers = false;

  // 1. Live delete stays unanswered.
  const first = cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: member.agentId, mode: "archive" } }, tokenOf("vera", "viewer"));
  const cmd = await eventually(() => onod.heard.find(({ command }) => command?.name === "agents_delete"));

  // 2. Session ends before the host answers the first delete.
  member.end("normal", false);
  await acknowledged(onod);

  // 3. Ended archive via WS role_change AND via /mcp must return immediately without waiting for `cmd`.
  onod.say({
    type: "role_change", request: "rc-ended-archive", session: boss.session, project: project.id,
    change: { name: "agents_delete", arguments: { agentId: member.agentId, mode: "archive" } },
  });
  const wsArchive = await raceTimeout(
    eventually(() => onod.heard.find(m => m.type === "role_change_result" && m.request === "rc-ended-archive"), "ended archive ws reply", 1_500),
    500,
  );
  assert.equal(wsArchive.settled, true, "ended archive over WS must not wait for earlier pending live delete");
  assert.equal(wsArchive.value.error, null);

  const mcpArchive = await raceTimeout(
    cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: member.agentId, mode: "archive" } }, tokenOf("vera", "viewer")),
    500,
  );
  assert.equal(mcpArchive.settled, true, "ended archive over /mcp must not wait for earlier pending live delete");
  assert.equal(mcpArchive.value.result.isError, undefined);
  assert.equal(mcpArchive.value.result.structuredContent.agent.status, "archived");

  // 4. Earlier live delete now fails: Call 1 gets agentUnavailable, while ended archive stays archived.
  onod.say({ type: "host_result", request: cmd.request, session: cmd.session, result: { type: "failed", reason: "earlier close failed" } });
  const firstRes = await first;
  assert.equal(firstRes.result.isError, true);
  assert.equal(firstRes.result.structuredContent.error.message, "earlier close failed");
  assert.equal((await cloud.tool("agents_get", { agentId: member.agentId })).agent.status, "archived");
});

test("ended agents_delete (erase) answers immediately while an earlier live delete is pending and ignores its failure", async t => {
  const { worker: cloud, onod, project, boss, crew: [member] } = await startClean(() => team(t, 1));
  await cloud.tool("projects_update", { projectId: project.id, workerRoles: { build: "Build" } });
  await cloud.asViewer("projects_role", { projectId: project.id, role: "build", session: member.agentId });
  onod.answers = false;

  const first = cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: member.agentId, mode: "archive" } }, tokenOf("vera", "viewer"));
  const cmd = await eventually(() => onod.heard.find(({ command }) => command?.name === "agents_delete"));

  member.end("normal", false);
  await acknowledged(onod);

  // Ended erase over WS role_change must return immediately without waiting on `cmd`.
  onod.say({
    type: "role_change", request: "rc-ended-erase", session: boss.session, project: project.id,
    change: { name: "agents_delete", arguments: { agentId: member.agentId, mode: "erase" } },
  });
  const wsErase = await raceTimeout(
    eventually(() => onod.heard.find(m => m.type === "role_change_result" && m.request === "rc-ended-erase"), "ended erase ws reply", 1_500),
    500,
  );
  assert.equal(wsErase.settled, true, "ended erase must not wait for earlier pending live delete");
  assert.equal(wsErase.value.error, null);
  assert.equal(await cloud.refused("agents_get", { agentId: member.agentId }), "unknownAgent");

  // Earlier live delete still answers Call 1 cleanly and drains pendingHostCommands.
  onod.say({ type: "host_result", request: cmd.request, session: cmd.session, result: { type: "failed", reason: "earlier close failed" } });
  const firstRes = await first;
  assert.equal(firstRes.result.isError, true);
  assert.equal(firstRes.result.structuredContent.error.message, "earlier close failed");
  assert.equal((await cloud.stored("pendingHostCommands")).length, 0);
});

test("overlapping live deletes isolate by emitted request and live erase after ended does not trigger adoption error", async t => {
  const { worker: cloud, onod, project, crew: [m1, m2] } = await startClean(() => team(t, 2));
  await cloud.tool("projects_update", { projectId: project.id, workerRoles: { build: "Build" } });
  await cloud.asViewer("projects_role", { projectId: project.id, role: "build", session: m1.agentId });
  onod.answers = false;

  // Overlapping archive + erase on m1.
  const call1 = cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: m1.agentId, mode: "archive" } }, tokenOf("vera", "viewer"));
  const cmd1 = await eventually(() => onod.heard.find(({ command, session }) => command?.name === "agents_delete" && session === m1.session));
  const call2 = cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: m1.agentId, mode: "erase" } }, tokenOf("vera", "viewer"));
  const cmd2 = await eventually(() => {
    const all = onod.heard.filter(({ command, session }) => command?.name === "agents_delete" && session === m1.session);
    return all.length === 2 && all[1];
  });
  assert.notEqual(cmd1.request, cmd2.request);

  onod.say({ type: "host_result", request: cmd1.request, session: cmd1.session, result: { type: "failed", reason: "first failed" } });
  const r1 = await call1;
  assert.equal(r1.result.isError, true);
  assert.equal(r1.result.structuredContent.error.message, "first failed");
  assert.equal((await raceTimeout(call2, 150)).settled, false, "second live delete must keep waiting for its own request");
  assert.equal((await cloud.tool("agents_get", { agentId: m1.agentId })).agent.status, "archived");
  onod.carryOut(cmd2);
  const r2 = await call2;
  assert.equal(r2.result.isError, undefined);

  // Live erase on m2 where `ended` arrives BEFORE `host_result: ok`.
  const call3 = cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: m2.agentId, mode: "erase" } }, tokenOf("vera", "viewer"));
  const cmd3 = await eventually(() => onod.heard.find(({ command, session }) => command?.name === "agents_delete" && session === m2.session));
  m2.end("normal", false);
  await acknowledged(onod);
  onod.say({ type: "host_result", request: cmd3.request, session: cmd3.session, result: { type: "ok" } });
  const r3 = await call3;
  assert.equal(r3.result.isError, undefined);
  assert.deepEqual(r3.result.structuredContent, {});
  assert.equal((await cloud.stored("pendingHostCommands")).length, 0);
});

test("agents_adopt, agents_wake, and agents_create replays join in-flight waits for both ok and failed", async t => {
  const { worker: cloud, onod, project, crew: [endedWorker] } = await startClean(() => team(t, 1));
  endedWorker.end("normal", false);
  await acknowledged(onod);
  const guest = onod.start("s1", "Guest");
  await isOffered(cloud, "s1");
  onod.answers = false;

  // 1. agents_adopt replay while pending -> ok
  const adopt1 = cloud.rpc("tools/call", { name: "agents_adopt", arguments: { agentId: "mac:s1", projectId: project.id } });
  const adoptCmd = await eventually(() => onod.heard.find(({ command }) => command?.name === "agents_adopt"));
  const adopt2 = cloud.rpc("tools/call", { name: "agents_adopt", arguments: { agentId: "mac:s1", projectId: project.id } });
  assert.equal((await raceTimeout(adopt2, 150)).settled, false, "adopt replay must wait while pending");
  onod.carryOut(adoptCmd);
  const [ar1, ar2] = await Promise.all([adopt1, adopt2]);
  assert.equal(ar1.result.structuredContent.adopted, true);
  assert.equal(ar2.result.structuredContent.adopted, false);
  assert.equal(ar2.result.structuredContent.agent.status, "idle");

  // 2. agents_adopt replay while pending -> older onod without adopt drops both
  onod.start("s2", "Guest2");
  await isOffered(cloud, "s2");
  const old1 = cloud.rpc("tools/call", { name: "agents_adopt", arguments: { agentId: "mac:s2" } });
  await eventually(() => onod.heard.some(({ command, session }) => command?.name === "agents_adopt" && session === "s2"));
  const old2 = cloud.rpc("tools/call", { name: "agents_adopt", arguments: { agentId: "mac:s2" } });
  assert.equal((await raceTimeout(old2, 150)).settled, false);
  onod.disconnect();
  onod.features = "effort,names";
  await cloud.connect(onod);
  const [or1, or2] = await Promise.all([old1, old2]);
  assert.equal(or1.result.structuredContent.error.code, "agentUnavailable");
  assert.deepEqual(or2.result.structuredContent.error, or1.result.structuredContent.error);
  onod.disconnect();
  onod.features = "effort,names,adopt";
  await cloud.connect(onod);

  // 3. agents_wake replay while pending -> failed, then retry -> ok
  const wake1 = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: endedWorker.agentId } });
  const wakeCmd = await eventually(() => onod.heard.findLast(({ command }) => command?.name === "agents_wake"));
  const wake2 = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: endedWorker.agentId } });
  assert.equal((await raceTimeout(wake2, 150)).settled, false, "wake replay must wait while pending");
  onod.refusal = "Rex refused wake";
  onod.carryOut(wakeCmd);
  const [wr1, wr2] = await Promise.all([wake1, wake2]);
  assert.equal(wr1.result.structuredContent.error.message, "Rex refused wake");
  assert.equal(wr2.result.structuredContent.error.message, "Rex refused wake");
  onod.refusal = null;

  const wake3 = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: endedWorker.agentId } });
  const wakeCmd2 = await eventually(() => onod.heard.findLast(({ command, request }) => command?.name === "agents_wake" && request !== wakeCmd.request));
  const wake4 = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: endedWorker.agentId } });
  assert.equal((await raceTimeout(wake4, 150)).settled, false);
  onod.carryOut(wakeCmd2);
  const [wr3, wr4] = await Promise.all([wake3, wake4]);
  assert.equal(wr3.result.structuredContent.agent.id, wr4.result.structuredContent.agent.id);

  // 4. agents_create replay while pending -> failed clears creations, retry -> ok
  const createArgs = { idempotencyKey: "create-host-wait-replay", harness: "codex", workspace: "file://mac/w" };
  const create1 = cloud.rpc("tools/call", { name: "agents_create", arguments: createArgs });
  const createCmd = await eventually(() => onod.heard.findLast(({ command }) => command?.name === "agents_create" && command.args?.idempotencyKey === createArgs.idempotencyKey));
  const create2 = cloud.rpc("tools/call", { name: "agents_create", arguments: createArgs });
  assert.equal((await raceTimeout(create2, 150)).settled, false, "create replay must wait while pending");
  onod.refusal = "Rex refused create";
  onod.carryOut(createCmd);
  const [cr1, cr2] = await Promise.all([create1, create2]);
  assert.equal(cr1.result.structuredContent.error.message, "Rex refused create");
  assert.equal(cr2.result.structuredContent.error.message, "Rex refused create");
  onod.refusal = null;

  const create3 = cloud.rpc("tools/call", { name: "agents_create", arguments: createArgs });
  const createCmd2 = await eventually(() => onod.heard.findLast(({ command, request }) => command?.name === "agents_create" && command.args?.idempotencyKey === createArgs.idempotencyKey && request !== createCmd.request));
  const create4 = cloud.rpc("tools/call", { name: "agents_create", arguments: createArgs });
  assert.equal((await raceTimeout(create4, 150)).settled, false);
  onod.carryOut(createCmd2);
  const [cr3, cr4] = await Promise.all([create3, create4]);
  assert.equal(cr3.result.structuredContent.created, true);
  assert.equal(cr4.result.structuredContent.created, false);
  assert.equal(cr3.result.structuredContent.agent.id, cr4.result.structuredContent.agent.id);
  assert.equal(guest.isFound, false);
});

test("overlapping live agents_configure calls isolate by emitted request", async t => {
  const { worker: cloud, onod, crew: [member] } = await startClean(() => team(t, 1));
  onod.answers = false;

  const cfg1 = cloud.rpc("tools/call", { name: "agents_configure", arguments: { agentId: member.agentId, thinkingLevel: "low" } });
  const cmd1 = await eventually(() => onod.heard.find(({ command }) => command?.name === "agents_configure"));
  const cfg2 = cloud.rpc("tools/call", { name: "agents_configure", arguments: { agentId: member.agentId, thinkingLevel: "high" } });
  const cmd2 = await eventually(() => {
    const all = onod.heard.filter(({ command }) => command?.name === "agents_configure");
    return all.length === 2 && all[1];
  });
  assert.notEqual(cmd1.request, cmd2.request);

  // Wrong-session answer must be ignored by both.
  onod.say({ type: "host_result", request: cmd1.request, session: "wrong-tab", result: { type: "failed", reason: "wrong" } });
  assert.equal((await raceTimeout(cfg1, 100)).settled, false);

  // Fail cmd1 while cmd2 stays waiting, then confirm cmd2.
  onod.say({ type: "host_result", request: cmd1.request, session: cmd1.session, result: { type: "failed", reason: "cfg1 failed" } });
  const r1 = await cfg1;
  assert.equal(r1.result.isError, true);
  assert.equal(r1.result.structuredContent.error.message, "cfg1 failed");
  assert.equal((await raceTimeout(cfg2, 150)).settled, false);

  onod.say({ type: "host_result", request: cmd2.request, session: cmd2.session, result: { type: "ok" } });
  const r2 = await cfg2;
  assert.equal(r2.result.isError, undefined);
  assert.equal(r2.result.structuredContent.agent.id, member.agentId);
});

test("Option A bounded wait keeps pending commands on timeout and late delete failure restores state and roles", async t => {
  const shortWait = await bundled("../../src/index.ts", [
    breaking("short HOST_WAIT_MS", ["ono-worker/src/otp.ts", "const HOST_WAIT_MS = 30_000;", "const HOST_WAIT_MS = 120;"]),
  ]);
  const { worker: cloud, onod, project, boss, crew: [m1, m2] } = await startClean(() => team(t, 2, { script: shortWait }));
  await cloud.tool("projects_update", { projectId: project.id, workerRoles: { build: "Build", qa: "QA" } });
  await cloud.asViewer("projects_role", { projectId: project.id, role: "build", session: m1.agentId });
  await cloud.asViewer("projects_role", { projectId: project.id, role: "qa", session: m2.agentId });
  onod.answers = false;

  // Live erase timeout over /mcp returns {} while session remains archived and pending.
  const delErase = await cloud.rpc("tools/call", { name: "agents_delete", arguments: { agentId: m1.agentId, mode: "erase" } }, tokenOf("vera", "viewer"));
  assert.equal(delErase.result.isError, undefined);
  assert.deepEqual(delErase.result.structuredContent, {});
  assert.equal((await cloud.tool("agents_get", { agentId: m1.agentId })).agent.status, "archived");
  const cmd1 = await eventually(() => onod.heard.findLast(({ command, session }) => command?.name === "agents_delete" && session === m1.session));

  // Live archive timeout over WS role_change returns { error: null } while still pending.
  onod.say({
    type: "role_change", request: "rc-opt-a-timeout", session: boss.session, project: project.id,
    change: { name: "agents_delete", arguments: { agentId: m2.agentId, mode: "archive" } },
  });
  const wsReply = await eventually(() => onod.heard.find(m => m.type === "role_change_result" && m.request === "rc-opt-a-timeout"));
  assert.equal(wsReply.error, null);
  const cmd2 = await eventually(() => onod.heard.findLast(({ command, session }) => command?.name === "agents_delete" && session === m2.session));
  assert.equal((await cloud.stored("pendingHostCommands")).length, 2);

  // Late failures restore both sessions and their roles.
  onod.say({ type: "host_result", request: cmd1.request, session: cmd1.session, result: { type: "failed", reason: "late erase fail" } });
  onod.say({ type: "host_result", request: cmd2.request, session: cmd2.session, result: { type: "failed", reason: "late archive fail" } });
  await eventually(async () => (await cloud.stored("pendingHostCommands")).length === 0);
  assert.equal((await cloud.tool("agents_get", { agentId: m1.agentId })).agent.status, "idle");
  const proj = (await cloud.tool("projects_get", { projectId: project.id })).project;
  assert.equal(proj.roleBindings.build.id, m1.agentId);
  assert.equal(proj.roleBindings.qa.id, m2.agentId);
});
