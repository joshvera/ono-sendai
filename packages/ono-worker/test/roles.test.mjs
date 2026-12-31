// Who holds a role (RFD 0018), as clients, the viewer and onod hear it from the shipped Worker.
import assert from "node:assert/strict";
import { test } from "node:test";
import { acknowledged, eventually, team } from "./support/worker.mjs";

const roles = async (cloud, project) => {
  const { orchestrator, roleBindings } = (await cloud.tool("projects_get", { projectId: project.id })).project;
  return { orchestrator: orchestrator === "vacant" ? orchestrator : orchestrator.id, ...Object.fromEntries(Object.entries(roleBindings).map(([role, { id }]) => [role, id])) };
};
const define = (cloud, project) => cloud.tool("projects_update", { projectId: project.id, workerRoles: { eng: "Eng.", ops: "Ops." } });
const give = (cloud, project, role, session) => cloud.asViewer("projects_role", { projectId: project.id, role, session });

let requests = 0;
async function restart(onod, session) {
  const request = `roles-${++requests}`;
  onod.say({ type: "restart", session, apply: true, request });
  return eventually(() => onod.heard.find(heard => heard.type === "restart_result" && heard.request === request), "the answer");
}

test("a custom role has no holder and no key once its session has ended, and a restart gives it back", async t => {
  const { worker: cloud, onod, project, boss, crew: [worker] } = await team(t);
  await define(cloud, project);
  const { project: given } = await give(cloud, project, "eng", worker.agentId);
  assert.equal(given.roleBindings.eng.id, worker.agentId);
  await give(cloud, project, "ops", boss.agentId);
  worker.end("normal", false);
  await acknowledged(onod);
  assert.deepEqual(await roles(cloud, project), { orchestrator: boss.agentId, ops: boss.agentId });
  const { projects } = await cloud.view();
  assert.doesNotMatch(JSON.stringify(projects), /lastHolders|roleBindings|workerRoles/);
  assert.doesNotMatch(JSON.stringify(await cloud.tool("projects_list")), /lastHolders/);
  assert.equal(await cloud.refusedAsViewer("projects_role", {
    projectId: project.id, role: "eng", session: boss.agentId, expectedSession: worker.agentId,
  }), "invalid_argument");

  const { successor, role, error } = await restart(onod, worker.session);
  assert.deepEqual([role, error], ["new", null]);
  assert.deepEqual(await roles(cloud, project), { orchestrator: boss.agentId, eng: `mac:${successor}`, ops: boss.agentId });
  const tab = await eventually(() => onod.tabs.get(successor), "its tab");
  await eventually(() => /For the eng role only:\nEng\./.test(tab.assignment?.instructions ?? ""), "its text");
});

test("an archived project shows no holders, tells them so, and has them again", async t => {
  const { worker: cloud, project, boss, crew: [worker] } = await team(t);
  await define(cloud, project);
  await give(cloud, project, "eng", worker.agentId);
  const archive = archived => cloud.asViewer("projects_update", { projectId: project.id, archived });
  await archive(true);
  assert.deepEqual(await roles(cloud, project), { orchestrator: "vacant" });
  assert.equal((await cloud.view()).projects[0].orchestrator, null);
  await eventually(() => boss.assignment.role === "worker", "the orchestrator to be told");
  assert.equal(await cloud.refused("agents_delete", { agentId: boss.agentId, mode: "archive" }), "forbidden");
  await archive(false);
  assert.deepEqual(await roles(cloud, project), { orchestrator: boss.agentId, eng: worker.agentId });
  await eventually(() => boss.assignment.role === "orchestrator", "the orchestrator to be told again");
});

test("what an older ono-worker has stored is put right by the first load, and told to the hosts", async t => {
  const { worker: cloud, onod, project, boss, crew: [worker] } = await team(t);
  await define(cloud, project);
  worker.end("normal", false);
  await acknowledged(onod);
  await cloud.disconnect(onod);
  await cloud.change("projects", project.id, stored => ({ ...stored, roleBindings: { eng: worker.session, ops: boss.session } }));
  await cloud.connect(onod);
  assert.deepEqual(await roles(cloud, project), { orchestrator: boss.agentId, ops: boss.agentId });
  await eventually(() => /For the ops role only:/.test(boss.assignment.instructions), "the orchestrator to be told of its other role");
  // The rows were written by the load, and not only read so.
  const [stored] = await cloud.stored("projects");
  assert.match(JSON.stringify(stored), /lastHolders/);
});
