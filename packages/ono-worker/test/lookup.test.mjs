// What onod asks for an agent that reads the record of a task (RFD 0017), over its own connection.
import assert from "node:assert/strict";
import { test } from "node:test";
import { parseHostMessage } from "../src/protocol.ts";
import { acknowledged, eventually, got, team } from "./support/worker.mjs";

let requests = 0;
async function lookUp(onod, session, project, ...wanted) {
  const request = `look-${++requests}`;
  onod.say({ type: "look_up", request, session, project, wanted });
  const { answers } = await eventually(() => onod.heard.find(heard => heard.type === "look_up_result" && heard.request === request), "an answer");
  return answers;
}
const PROJECT = { tool: "projects_get" };
const projectOf = async cloud => (await cloud.tool("projects_list")).projects[0].id;

test("an agent's onod is told who has the roles, and nothing of what the project's agents are told", async t => {
  const { worker: cloud, onod, boss, crew: [worker] } = await team(t);
  const id = await projectOf(cloud);
  await cloud.tool("projects_update", { projectId: id, workerRoles: { reviewer: "Be strict." } });
  await cloud.tool("projects_role", { projectId: id, role: "reviewer", session: worker.agentId });
  const { revision } = await cloud.tool("projects_get", { projectId: id });
  const answers = await lookUp(onod, worker.session, id, PROJECT, { tool: "agents_get", agentId: boss.agentId });
  assert.deepEqual(answers, [
    { revision, project: {
      id, orchestrator: { id: boss.agentId, host: "mac" }, roleBindings: { reviewer: { id: worker.agentId, host: "mac" } },
      workerRoles: { reviewer: true },
    } },
    { agent: { id: boss.agentId, status: "idle" } },
  ]);
});

test("a prompt is told as agents_submission has it, without its text", async t => {
  const { worker: cloud, onod, crew: [worker], prompt, submission } = await team(t);
  const id = await projectOf(cloud);
  const sent = await prompt(worker, "build it");
  await got(worker, "build it");
  await acknowledged(onod);
  const wanted = { tool: "agents_submission", agentId: worker.agentId, submissionId: sent.requestId };
  const full = await eventually(async () => {
    const found = await submission(worker, sent);
    return found.state === "running" && !found.error && found;
  }, "the turn to be linked");
  const { agentId, requestId, delivery, state } = full;
  assert.deepEqual(await lookUp(onod, worker.session, id, wanted), [{ submission: { agentId, requestId, delivery, state } }]);
});

test("what is not there is a code, and one question without an answer leaves the others theirs", async t => {
  const { worker: cloud, onod, crew: [worker] } = await team(t);
  const id = await projectOf(cloud);
  const [submission, agent, malformed, project] = await lookUp(onod, worker.session, id,
    { tool: "agents_submission", agentId: worker.agentId, submissionId: "never-sent" }, { tool: "agents_get", agentId: "mac:nobody" },
    { tool: "agents_get", agentId: "" }, PROJECT);
  assert.deepEqual(submission, { error: { code: "unknownSubmission" } });
  assert.deepEqual(agent, { error: { code: "unknownAgent" } });
  assert.deepEqual(Object.keys(malformed), ["error"]);
  assert.equal(project.project.id, id);
});

test("only a session of this host that is in the project now is answered, and the others hear nothing of why", async t => {
  const { worker: cloud, onod, crew: [worker] } = await team(t);
  const id = await projectOf(cloud);
  const { project: other } = await cloud.tool("projects_create", { name: "Other", instructions: "Theirs." });
  assert.equal(await lookUp(onod, worker.session, other.id, PROJECT), null);
  assert.equal(await lookUp(onod, "nobody", id, PROJECT), null);
  const linux = await cloud.host("linux");
  assert.equal(await lookUp(linux, worker.session, id, PROJECT), null);
  assert.deepEqual([...onod.closes, ...linux.closes], []);

  await cloud.tool("projects_move", { sessions: [worker.agentId], projectId: other.id });
  assert.equal(await lookUp(onod, worker.session, id, PROJECT), null);
  assert.equal((await lookUp(onod, worker.session, other.id, PROJECT))[0].project.id, other.id);

  await cloud.tool("agents_delete", { agentId: worker.agentId, mode: "archive" });
  assert.equal(await lookUp(onod, worker.session, other.id, PROJECT), null);
});

test("onod is told that this worker takes the question, and can ask with nothing but these tools", () => {
  const read = message => parseHostMessage(JSON.stringify({ type: "look_up", request: "r", session: "s", project: "p", ...message }));
  assert.deepEqual(read({ wanted: [{ ...PROJECT, projectId: "q" }] }), { type: "look_up", request: "r", session: "s", project: "p", wanted: [PROJECT] });
  for (const wanted of [undefined, {}, [{}], [{ tool: "agents_prompt", agentId: "a", text: "x" }], [{ tool: "agents_get" }],
    [{ tool: "agents_submission", agentId: "a" }]]) {
    assert.throws(() => read({ wanted }), /must be/);
  }
});
