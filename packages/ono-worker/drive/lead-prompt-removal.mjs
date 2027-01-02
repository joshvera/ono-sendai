import assert from "node:assert/strict";
import { acknowledged, eventually, team, tokenOf } from "../test/support/worker.mjs";

const duty = () => ({ vacantSince: null, toldVacant: false });
const request = (tab, text) => ({ agentId: tab.agentId, requestId: text, text });

// Seed only the team. Authenticate the prompt, handovers and removal through
// the Worker, and restart workerd over the same SQLite database.
async function setup(t, options) {
  const run = await team(t, 2, options);
  const { worker, onod, project: { id: projectId }, boss, crew: [a, b] } = run;
  await worker.change("projects", projectId, project => ({
    ...project, workerRoles: { eng: "Engineering.", research: "Research." },
    roleBindings: { eng: boss.session, research: a.session },
    team: { orchestrator: "eng", leads: { eng: duty(), research: duty() } },
  }));
  const connect = async () => {
    await worker.connect(onod);
    await eventually(() => onod.isGreeted, "Worker hello");
  };
  await connect();
  const bind = tab => worker.asViewer("projects_role", { projectId, role: "research", session: tab?.agentId ?? null });
  const removal = async () => {
    const { teamDigest } = await worker.tool("projects_get", { projectId });
    return { projectId, team: null, digest: teamDigest };
  };
  async function reload() {
    await acknowledged(onod);
    await worker.restart();
    await connect();
  }
  async function remove() {
    await acknowledged(onod);
    await worker.asViewer("projects_team_set", await removal());
    await reload();
    assert.equal((await worker.stored("projects")).find(p => p.id === projectId).team, undefined);
  }
  a.takes = b.takes = false;
  return { ...run, a, b, projectId, remove, removal, bind, connect, reload };
}

async function attempt(tab) {
  await eventually(() => tab.gate.state === "typing", "paste to " + tab.session);
  return tab.gate.key;
}

async function pair({ a, b, worker, works, bind, projectId }) {
  const turn = await works(a);
  const args = request(a, "decision");
  const { submission, waitsOn } = await worker.tool("agents_prompt", args);
  assert.equal(submission.state, "queued");
  assert.equal(waitsOn.turnId, turn);
  const [queued] = await worker.stored("mailbox");
  assert.deepEqual(queued.target, { leadOf: projectId, lead: "research" });
  a.finish();
  const first = await attempt(a);
  // Use comparable clocks even when both sends could fit in one millisecond.
  const [pending] = await worker.stored("inFlight");
  await eventually(() => Date.now() > pending.startedAt);
  await bind(b);
  const last = await attempt(b);
  assert.equal(first.message, last.message);
  assert.notEqual(first.attempt, last.attempt);
  return { first, last, args };
}

// The host gives up just this paste, leaving the other attempt outstanding.
async function abandon({ onod }, tab) {
  const { key } = tab.gate;
  onod.receipts.set(key.attempt, "unconfirmed");
  tab.gate = { state: "unconfirmed", key };
  onod.say({ type: "unresolved", key });
  await eventually(() => onod.heard.some(m => m.type === "ack_unresolved" && m.key.attempt === key.attempt));
}

async function decision(run) {
  const { first, last, args } = await pair(run);
  await run.bind(run.a);
  await abandon(run, run.a);
  const [question] = await run.worker.stored("unresolved");
  const [other] = await run.worker.stored("inFlight");
  assert.deepEqual(await prompts(run.worker), []);
  assert.deepEqual(question.key, first);
  assert.deepEqual(other.key, last);
  assert.ok(question.attemptOrder < other.attemptOrder);
  return { first, last, args, question, other };
}

const status = async worker => (await worker.stored("submissions")).find(s => s.requestId === "decision");
const settle = (worker, key, action) => worker.post("/api/settle", { ...key, action });
const redirected = (pending, session) => ({ ...pending, mail: { ...pending.mail, target: { session } } });

async function recovery(t, options, action) {
  const run = await setup(t, options);
  const { worker, onod, remove, a, b } = run;
  const { first, last, args, question, other } = await decision(run);
  const holds = await worker.stored("uncleared");
  await remove();
  assert.deepEqual(await worker.stored("uncleared"), holds);
  assert.deepEqual(await worker.stored("pendingSettles"), []);
  assert.deepEqual(await prompts(worker), []);
  const [asked] = await worker.stored("unresolved");
  const [sent] = await worker.stored("inFlight");
  assert.deepEqual(a.gate, { state: "unconfirmed", key: first });
  assert.deepEqual(b.gate, { state: "typing", key: last });
  assert.deepEqual([a.texts, b.texts], [["decision"], ["decision"]]);
  const turn = b.take();
  await eventually(() => onod.heard.some(m => m.type === "confirm" && m.key.attempt === last.attempt));
  const receipt = await status(worker);
  const [linked] = await worker.stored("inFlight");
  b.finish();
  await acknowledged(onod);
  assert.deepEqual(await settle(worker, first, action), [200]);
  await eventually(() => a.gate.state === "dirty");
  a.freeItself();
  b.ready();
  await acknowledged(onod);
  if (action !== "read") await eventually(() => a.gate.state === "typing" || b.gate.state === "typing", "the retry");
  // Observe the actual replay before inspecting the removal snapshot.
  assert.deepEqual(b.texts, ["decision"], "B received a second paste after taking its original attempt");
  assert.deepEqual(asked, redirected(question, a.session));
  assert.deepEqual(sent, redirected(other, a.session));
  assert.deepEqual(receipt.key, first);
  assert.equal(receipt.status, "unconfirmed");
  assert.deepEqual(linked.key, last);
  assert.equal(linked.turn, turn);
  assert.deepEqual(await settle(worker, first, "resend"), [409, "stale_attempt"]);
  if (action === "read") {
    assert.deepEqual((await status(worker)).key, first);
  } else {
    const retry = await attempt(a);
    assert.equal(retry.message, first.message);
    assert.notEqual(retry.attempt, first.attempt);
    a.take();
    a.finish();
    await acknowledged(onod);
    assert.deepEqual((await status(worker)).key, retry);
  }
  const done = await status(worker);
  assert.equal(done.status, "delivered");
  await confirmed(onod, first);
  await confirmed(onod, last);
  await run.reload();
  assert.equal((await worker.tool("agents_prompt", args)).duplicate, true);
  assert.equal(await worker.refused("agents_prompt", { ...args, text: "different" }), "idempotencyConflict");
  assert.deepEqual(await prompts(worker), []);
  assert.deepEqual(await status(worker), done);
  assert.deepEqual(a.texts, action === "read" ? ["decision"] : ["decision", "decision"]);
  assert.deepEqual(b.texts, ["decision"]);
  return { pastes: a.texts.length + b.texts.length };
}

export const resend = (t, options) => recovery(t, options, "resend");
export const release = (t, options) => recovery(t, options, "release");
export const read = (t, options) => recovery(t, options, "read");

const prompts = async worker => (await worker.stored("mailbox")).filter(m => m.source.type === "prompt");

async function confirmed(onod, key) {
  const start = onod.heard.length;
  onod.say({ type: "taken", key });
  const receipt = await eventually(() => onod.heard.slice(start).find(m => m.type === "confirm" && m.key.attempt === key.attempt));
  assert.deepEqual(receipt.key, key);
}

export async function abandon_other(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { first, last, question } = await decision(run);
  await run.remove();
  await abandon(run, b);
  await eventually(() => b.gate.state === "dirty", "release B");
  const releases = onod.heard.filter(m => m.type === "settle").map(m => m.settle);
  assert.deepEqual(releases, [{ ...last, action: "release" }]);
  b.freeItself();
  await confirmed(onod, last);
  assert.deepEqual(await worker.stored("inFlight"), []);
  assert.deepEqual(await worker.stored("unresolved"), [redirected(question, a.session)]);
  for (const wrong of [last, { ...first, attempt: last.attempt }, { ...first, session: b.session }, { ...first, message: "wrong" }]) {
    assert.deepEqual(await settle(worker, wrong, "read"), [409, "stale_attempt"]);
  }
  a.takeLate(first);
  await eventually(async () => (await status(worker)).status === "delivered", "late A receipt");
  assert.deepEqual((await status(worker)).key, first);
  assert.deepEqual(await settle(worker, first, "resend"), [409, "stale_attempt"]);
  assert.deepEqual(await worker.stored("unresolved"), []);
  assert.deepEqual(await prompts(worker), []);
  return { pastes: a.texts.length + b.texts.length };
}

export async function late_during_retry(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { first, last } = await decision(run);
  await run.remove();
  assert.deepEqual(await settle(worker, first, "release"), [200]);
  await eventually(() => a.gate.state === "dirty");
  a.freeItself();
  const retry = await attempt(a);
  assert.notEqual(retry.attempt, first.attempt);
  await abandon(run, a);
  assert.deepEqual(await settle(worker, first, "read"), [409, "stale_attempt"]);
  assert.deepEqual((await status(worker)).key, retry);
  await confirmed(onod, first);
  await eventually(() => a.gate.state === "dirty", "release newer decision");
  assert.deepEqual(onod.heard.filter(m => m.type === "settle").at(-1).settle, { ...retry, action: "release" });
  await confirmed(onod, last);
  await confirmed(onod, retry);
  const done = await status(worker);
  assert.equal(done.status, "delivered");
  assert.deepEqual(done.key, first);
  assert.deepEqual(await worker.stored("inFlight"), []);
  assert.deepEqual(await worker.stored("unresolved"), []);
  assert.deepEqual(await prompts(worker), []);
  return { pastes: a.texts.length + b.texts.length };
}

export async function taken_current(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { last, args } = await pair(run);
  b.take();
  await eventually(async () => (await status(worker)).status === "delivered");
  await run.bind(a);
  await abandon(run, a);
  await eventually(() => a.gate.state === "dirty");
  await run.remove();
  b.finish();
  a.freeItself();
  await acknowledged(onod);
  assert.equal((await worker.tool("agents_prompt", args)).duplicate, true);
  assert.deepEqual((await status(worker)).key, last);
  assert.deepEqual(await prompts(worker), []);
  assert.deepEqual(await worker.stored("unresolved"), []);
  return { pastes: a.texts.length + b.texts.length };
}

export async function released_first(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { first, last } = await decision(run);
  assert.deepEqual(await settle(worker, first, "release"), [200]);
  await eventually(() => a.gate.state === "dirty");
  await worker.tool("agents_prompt", request(a, "second-prompt"));
  await run.remove();
  const queued = await prompts(worker);
  assert.deepEqual(queued.map(m => [m.text, m.target]), [
    ["decision", { session: b.session }], ["second-prompt", { session: a.session }],
  ]);
  await confirmed(onod, first);
  assert.deepEqual(await prompts(worker), queued);
  b.take();
  await eventually(async () => (await status(worker)).status === "delivered");
  assert.deepEqual((await status(worker)).key, last);
  a.freeItself();
  const second = await attempt(a);
  assert.equal(second.message, queued[1].message);
  assert.deepEqual(a.texts, ["decision", "second-prompt"]);
  return { pastes: a.texts.length + b.texts.length };
}

async function originalOrder(t, options, legacy) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { first, last } = await pair(run);
  await run.bind(a);
  const [older, newer] = await worker.stored("inFlight");
  assert.deepEqual([older.key, newer.key], [first, last]);
  assert.ok(older.attemptOrder < newer.attemptOrder);
  if (legacy) {
    // Comparable pre-order rows, stored in the opposite order from the sends.
    assert.ok(older.startedAt < newer.startedAt);
    const withoutOrder = ({ attemptOrder, ...rest }) => rest;
    await worker.change("inFlight", "0", () => withoutOrder(newer));
    await worker.change("inFlight", "1", () => withoutOrder(older));
    await run.connect();
  } else {
    // An earlier attempt's late Busy answer changes its clock, not its order.
    await eventually(() => Date.now() > newer.attemptOrder);
    onod.say({ type: "reply", key: first, result: { type: "busy", state: "working" } });
    await eventually(async () => {
      const [retry] = await worker.stored("inFlight");
      return retry.refused && retry.startedAt > newer.startedAt;
    }, "late Busy");
  }
  const before = await worker.stored("inFlight");
  await run.remove();
  const after = await worker.stored("inFlight");
  assert.deepEqual((await prompts(worker)).map(m => m.target), [{ session: b.session }], "latest original send wins");
  assert.deepEqual(after.map(p => [p.key, p.attemptOrder, p.mail.target]),
    before.map(p => [p.key, p.attemptOrder, { session: b.session }]));
  await confirmed(onod, first);
  assert.equal((await status(worker)).status, "queued");
  b.take();
  await eventually(async () => (await status(worker)).status === "delivered");
  assert.deepEqual((await status(worker)).key, last);
  return { pastes: a.texts.length + b.texts.length };
}

export const busy = (t, options) => originalOrder(t, options, false);
export const legacy = (t, options) => originalOrder(t, options, true);

export async function waiting(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b, boss, projectId, works, bind, remove, removal } = run;
  await works(a);
  await works(b);
  await works(boss);
  const prompt = (tab, text) => worker.tool("agents_prompt", request(tab, text));
  await prompt(a, "research");
  await prompt(boss, "own-lead");
  await prompt(b, "ordinary");
  await bind(null);
  const args = await removal();
  const rows = await worker.everything();
  const sent = onod.heard.filter(m => m.type === "deliver");
  const refused = await worker.rpc("tools/call", { name: "projects_team_set", arguments: args });
  assert.equal(refused.result.structuredContent.error.code, "forbidden");
  const reply = await worker.rpc("tools/call", { name: "projects_team_set", arguments: args }, tokenOf("vera", "viewer"));
  const { error } = reply.result.structuredContent;
  assert.equal(error.code, "invalid_argument");
  assert.match(error.message, /research/);
  assert.deepEqual(await worker.everything(), rows);
  assert.deepEqual(onod.heard.filter(m => m.type === "deliver"), sent);
  await run.reload();
  assert.deepEqual(await removal(), args);
  await bind(b);
  await remove();
  const byText = new Map((await prompts(worker)).map(m => [m.text, m.target]));
  assert.deepEqual(byText, new Map([
    ["research", { session: b.session }], ["own-lead", { orchestratorOf: projectId }], ["ordinary", { session: b.session }],
  ]));
  return { pastes: a.texts.length + b.texts.length + boss.texts.length };
}

export async function addresses(t, options) {
  const { worker, onod, boss, projectId, connect, remove } = await setup(t, options);
  const { project } = await worker.tool("projects_create", { name: "Other" });
  const { agent } = await worker.tool("agents_create", {
    idempotencyKey: "other-worker", harness: "claude-code", workspace: "file://mac/w", name: "Other", projectId: project.id,
  });
  const other = onod.tab(agent.id.slice("mac:".length));
  other.ready();
  await acknowledged(onod);
  await worker.asViewer("projects_orchestrate", { projectId: project.id, session: agent.id });
  await worker.change("projects", project.id, p => ({
    ...p, workerRoles: { research: "Other." }, roleBindings: { research: other.session },
    team: { orchestrator: "research", leads: { research: duty() } },
  }));
  await connect();
  boss.takes = other.takes = false;
  for (const tab of [boss, other]) {
    await worker.tool("agents_prompt", request(tab, "same-name"));
    await attempt(tab);
  }
  await eventually(async () => (await worker.stored("inFlight")).every(p => p.typingSince !== undefined), "both Busy replies");
  const [own, foreign] = await worker.stored("inFlight");
  assert.deepEqual(own.mail.target, { leadOf: projectId, lead: "eng" });
  assert.deepEqual(foreign.mail.target, { leadOf: project.id, lead: "research" });
  const before = (await worker.stored("projects")).find(p => p.id === project.id);
  await remove();
  const [after, unchanged] = await worker.stored("inFlight");
  assert.deepEqual(after.key, own.key);
  assert.deepEqual(after.mail.target, { orchestratorOf: projectId });
  assert.deepEqual(unchanged, foreign);
  assert.deepEqual((await worker.stored("projects")).find(p => p.id === project.id), before);
  assert.deepEqual((await prompts(worker)).map(m => m.target), [after.mail.target, foreign.mail.target]);
  return { pastes: boss.texts.length + other.texts.length };
}

export async function newer_decision(t, options) {
  const run = await setup(t, options);
  const { worker, onod, a, b } = run;
  const { first, last } = await pair(run);
  await abandon(run, b);
  await run.remove();
  await confirmed(onod, first);
  const [pending] = await worker.stored("unresolved");
  assert.deepEqual(pending.key, last);
  assert.deepEqual(pending.mail.target, { session: b.session });
  assert.deepEqual(await settle(worker, last, "read"), [200]);
  assert.deepEqual((await status(worker)).key, last);
  assert.deepEqual(await worker.stored("inFlight"), []);
  assert.deepEqual(await worker.stored("unresolved"), []);
  return { pastes: a.texts.length + b.texts.length };
}
