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
  await cloud.asViewer("projects_role", { projectId: id, role: "reviewer", session: worker.agentId });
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

/** Another agent, on any host and in any project or none, with a prompt that it has finished. */
async function working({ worker: cloud }, onod, name, projectId) {
  const { agent } = await cloud.tool("agents_create", {
    idempotencyKey: `create-${name}`, harness: "claude-code", workspace: `file://${onod.host}/w`, name, ...(projectId && { projectId }),
  });
  const tab = onod.tab(agent.id.slice(agent.id.indexOf(":") + 1));
  tab.ready();
  await finished(cloud, onod, tab);
  return tab;
}
async function finished(cloud, onod, tab) {
  await cloud.tool("agents_prompt", { agentId: tab.agentId, requestId: "the-prompt", text: "build it" });
  await eventually(() => tab.turn !== null, "the prompt to be taken");
  tab.finish();
  await acknowledged(onod);
  // Not with agents_submission, which stores a record of the turn.
  await eventually(async () => (await cloud.stored("submissions")).some(({ key, outcome }) =>
    key.session === tab.session && outcome === "completed"), "the turn to be over");
}
const aboutAgent = ({ agentId }) => ({ tool: "agents_get", agentId });
const aboutPrompt = ({ agentId }) => ({ tool: "agents_submission", agentId, submissionId: "the-prompt" });

test("an agent outside of the project is as unknown as one that is not there, and so are its prompts, on every host", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  const id = await projectOf(cloud);
  const { project: other } = await cloud.tool("projects_create", { name: "Other", instructions: "Theirs." });
  const linux = await cloud.host("linux");
  const ask = (...tabs) => lookUp(onod, worker.session, id, ...tabs.flatMap(tab => [aboutAgent(tab), aboutPrompt(tab)]));
  const unknown = { error: { code: "unknownAgent" } };
  const nobody = { agentId: "mac:nobody" };
  const foreign = [
    await working(all, onod, "near", other.id), await working(all, linux, "far", other.id),
    await working(all, onod, "alone", null), await working(all, linux, "far-alone", null),
  ];
  assert.deepEqual(await ask(nobody, ...foreign), [nobody, ...foreign].flatMap(() => [unknown, unknown]));

  // Where its tab is does not matter, and neither does whether it lives.
  const mate = await working(all, linux, "mate", id);
  const told = status => [
    { agent: { id: mate.agentId, status } },
    { submission: { agentId: mate.agentId, requestId: "the-prompt", delivery: "followUp", state: "completed" } },
  ];
  assert.deepEqual(await ask(mate), told("idle"));
  mate.end();
  await acknowledged(linux);
  assert.deepEqual(await ask(mate), told("unavailable"));
  await cloud.tool("agents_delete", { agentId: mate.agentId, mode: "archive" });
  assert.deepEqual(await ask(mate), told("archived"));
  await cloud.tool("projects_move", { sessions: [mate.agentId], projectId: other.id });
  assert.deepEqual(await ask(mate), [unknown, unknown]);
});

test("a look-up stores nothing, whoever asks", async t => {
  const { worker: cloud, onod, crew: [worker] } = await team(t);
  const id = await projectOf(cloud);
  const { project: other } = await cloud.tool("projects_create", { name: "Other", instructions: "Theirs." });
  await finished(cloud, onod, worker);
  const before = await cloud.everything();
  for (const [session, project] of [["nobody", id], [worker.session, other.id], [worker.session, id]]) {
    const answers = await lookUp(onod, session, project, PROJECT, aboutAgent(worker), aboutPrompt(worker));
    assert.equal(answers?.[2].submission.state, project === id && session === worker.session ? "completed" : undefined);
    assert.deepEqual(await cloud.everything(), before, `${session} in ${project}`);
  }
});

test("a session that has ended is told nothing, also if nobody has archived it", async t => {
  const { worker: cloud, onod, crew: [worker] } = await team(t);
  const id = await projectOf(cloud);
  assert.equal((await lookUp(onod, worker.session, id, PROJECT)).length, 1);
  worker.end();
  await acknowledged(onod);
  assert.equal((await cloud.tool("agents_get", { agentId: worker.agentId })).agent.status, "unavailable");
  assert.equal(await lookUp(onod, worker.session, id, PROJECT), null);
});

test("one question has a limit, and nothing of a longer one is looked at", () => {
  // onod keeps to the same one: see a_record_with_many_starts_is_asked_about_in_parts in crates/onod/tests/handoff.rs.
  const read = count => parseHostMessage(JSON.stringify({
    type: "look_up", request: "r", session: "s", project: "p", wanted: Array.from({ length: count }, () => PROJECT),
  }));
  assert.equal(read(100).wanted.length, 100);
  assert.throws(() => read(101), /message\.wanted must be a list of at most 100/);
});

test("onod is told that this worker takes the question, and can ask with nothing but these tools", () => {
  const read = message => parseHostMessage(JSON.stringify({ type: "look_up", request: "r", session: "s", project: "p", ...message }));
  assert.deepEqual(read({ wanted: [{ ...PROJECT, projectId: "q" }] }), { type: "look_up", request: "r", session: "s", project: "p", wanted: [PROJECT] });
  for (const wanted of [undefined, {}, [{}], [{ tool: "agents_prompt", agentId: "a", text: "x" }], [{ tool: "agents_get" }],
    [{ tool: "agents_submission", agentId: "a" }]]) {
    assert.throws(() => read({ wanted }), /must be/);
  }
});
