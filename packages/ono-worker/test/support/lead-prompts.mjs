import assert from "node:assert/strict";
import { acknowledged, eventually, lose, team } from "./worker.mjs";

const lead = () => ({ vacantSince: null, toldVacant: false });
const prompts = async worker => (await worker.stored("mailbox")).filter(mail => mail.source.type === "prompt");
const deliveries = (onod, text) => onod.heard
  .filter(m => m.type === "deliver" && m.delivery.text === text)
  .map(({ delivery: { message, session, attempt } }) => ({ message, session, attempt }));
const stops = onod => onod.heard.filter(m => m.type === "stop").map(m => m.stop);

async function reconnect(worker, onod) {
  await worker.connect(onod);
  await eventually(() => onod.isGreeted, "a fresh Worker hello");
}

// Only the initial team state is seeded. Membership changes, prompts and receipts
// go through the viewer, MCP and host connections of the shipped Worker.
async function held(t, options, extra) {
  const run = await team(t, 2, options);
  const { worker, onod, project: { id }, boss, crew: [old, next] } = run;
  await extra?.(run);
  await worker.change("projects", id, project => ({
    ...project, workerRoles: { eng: "Engineering.", research: "Research." },
    roleBindings: { eng: boss.session, research: old.session },
    team: { orchestrator: "eng", leads: { eng: lead(), research: lead() } },
  }));
  await reconnect(worker, onod);
  const assign = tab => worker.asViewer("projects_role", { projectId: id, role: "research", session: tab?.agentId ?? null });
  const reload = async () => {
    await acknowledged(onod);
    await worker.restart();
    await reconnect(worker, onod);
  };
  return { ...run, id, old, next, assign, reload };
}

async function otherProject({ worker, onod }) {
  const { project: { id } } = await worker.tool("projects_create", { name: "Elsewhere" });
  const { agent } = await worker.tool("agents_create", {
    idempotencyKey: "elsewhere", harness: "claude-code", workspace: "file://mac/w", name: "Else", projectId: id,
  });
  const other = onod.tab(agent.id.slice("mac:".length));
  other.ready();
  await acknowledged(onod);
  await worker.asViewer("projects_orchestrate", { projectId: id, session: agent.id });
  await worker.change("projects", id, project => ({
    ...project, workerRoles: { research: "Elsewhere." }, roleBindings: { research: other.session },
    team: { orchestrator: "research", leads: { research: lead() } },
  }));
}

export async function handover(t, options) {
  const { worker, onod, id, old, next, works, assign, reload } = await held(t, options, otherProject);
  const turn = await works(old);
  const args = { agentId: old.agentId, requestId: "follow-up", text: "waiting" };
  const { submission, waitsOn } = await worker.tool("agents_prompt", args);
  assert.equal(submission.state, "queued");
  assert.equal(waitsOn.turnId, turn);
  const [mail] = await prompts(worker);
  assert.deepEqual(mail.target, { leadOf: id, lead: "research" });
  assert.equal(mail.source.agentId, old.session);
  const original = { agentId: old.agentId, submissionId: submission.id };
  const read = () => worker.tool("agents_submission", original);
  const cancel = await worker.tool("agents_prompt", { ...args, requestId: "separate", text: "cancel me" });

  await assign(null);
  old.finish();
  await reload();
  for (const tab of onod.tabs.values()) tab.ready();
  await acknowledged(onod);
  assert.deepEqual(deliveries(onod, args.text), [], "no delivery to any session during vacancy");
  assert.deepEqual((await read()).waitsOn, { reason: "vacant" });
  assert.deepEqual((await prompts(worker))[0], mail);

  const busy = await works(next);
  await assign(next);
  await reload();
  assert.equal((await read()).waitsOn?.turnId, busy);
  const replay = await worker.tool("agents_prompt", args);
  assert.equal(replay.duplicate, true);
  assert.deepEqual(replay.submission, submission);
  assert.equal(await worker.refused("agents_prompt", { ...args, text: "changed" }), "idempotencyConflict");
  const second = { ...original, submissionId: cancel.submission.id };
  const cancelled = await worker.tool("agents_cancel", second);
  assert.deepEqual([cancelled.stopped, cancelled.status, cancelled.submission.id], [true, "cancelled", second.submissionId]);
  assert.deepEqual(await prompts(worker), [mail]);

  next.finish();
  await eventually(() => next.texts.includes(args.text), "replacement to receive the follow-up");
  const [key] = deliveries(onod, args.text);
  assert.deepEqual(key, { message: mail.message, session: next.session, attempt: next.pasted.at(-1).attempt });
  next.finish();
  await reload();
  const done = await read();
  assert.equal(done.submission.state, "completed");
  assert.equal(done.submission.agentId, old.agentId);
  assert.equal((await worker.tool("agents_submission", second)).submission.state, "cancelled");
  assert.deepEqual((await worker.stored("submissions")).find(s => s.requestId === args.requestId).key, key);
  assert.deepEqual((await worker.tool("agents_prompt", args)).submission, done.submission);
  assert.deepEqual(await prompts(worker), []);
  assert.deepEqual(deliveries(onod, args.text), [key]);
  assert.deepEqual(deliveries(onod, "cancel me"), []);
  return { pasted: next.texts.filter(text => text === args.text).length };
}

export async function addresses(t, options) {
  const { worker, id, boss, old, next, works, prompt } = await held(t, options, async ({ worker, project, crew: [, member] }) => {
    await worker.change("sessions", member.session, session => ({ ...session, belongs: { project: project.id, lead: "research" } }));
  });
  assert.deepEqual((await worker.stored("sessions")).find(s => s.id === next.session).belongs, { project: id, lead: "research" });
  await works(boss);
  await works(next);
  await works(old);
  await prompt(boss, "designated", "steer");
  await prompt(next, "member");
  await worker.asViewer("projects_update", { projectId: id, archived: true });
  await prompt(old, "suspended");
  const mail = await prompts(worker);
  assert.deepEqual(mail.map(m => m.target), [{ leadOf: id, lead: "eng" }, { session: next.session }, { session: old.session }]);
  return { queued: mail.length };
}

export async function legacy(t, options) {
  const { worker, project, boss, crew: [tab], works, prompt } = await team(t, 1, options);
  await worker.tool("projects_update", { projectId: project.id, workerRoles: { audit: "Audit." } });
  await worker.asViewer("projects_role", { projectId: project.id, role: "audit", session: tab.agentId });
  await works(boss);
  await works(tab);
  await prompt(boss, "boss");
  await prompt(tab, "worker");
  const mail = await prompts(worker);
  assert.deepEqual(mail.map(m => m.target), [{ orchestratorOf: project.id }, { session: tab.session }]);
  return { queued: mail.length };
}

export async function attempts(t, options) {
  const { worker, onod, id, old, next, assign, prompt, submission, reload } = await held(t, options);
  old.takes = next.takes = false;
  const sent = await prompt(old, "first", "steer");
  await eventually(() => old.gate.state === "typing");
  const first = old.gate.key;
  assert.deepEqual((await prompts(worker))[0].target, { leadOf: id, lead: "research" });
  await reload();
  await eventually(() => deliveries(onod, "first").length >= 2, "retry of the open attempt");
  assert.deepEqual(deliveries(onod, "first"), [first, first]);
  assert.deepEqual(old.texts, ["first"]);
  const waiting = await prompt(old, "second");
  await assign(next);
  await eventually(() => next.gate.state === "typing");
  const replacement = next.gate.key;
  assert.equal(replacement.session, next.session);
  assert.equal(replacement.message, first.message);
  assert.notEqual(replacement.attempt, first.attempt);

  old.take();
  const confirmation = await eventually(() => onod.heard.find(m => m.type === "confirm" && m.key.attempt === first.attempt));
  assert.deepEqual(confirmation.key, first);
  assert.equal((await submission(old, sent)).state, "queued");
  assert.deepEqual((await worker.stored("inFlight")).map(p => p.key), [first, replacement]);
  assert.deepEqual((await prompts(worker)).map(m => m.text), ["first", "second"]);
  next.take();
  await eventually(async () => (await submission(old, sent)).state === "running");
  next.finish();
  await eventually(() => next.gate.state === "typing");
  const second = next.gate.key;
  assert.notEqual(second.message, first.message);
  assert.deepEqual(deliveries(onod, "second"), [second]);
  next.take();
  next.finish();
  await reload();
  for (const request of [sent, waiting]) assert.equal((await submission(old, request)).state, "completed");
  assert.deepEqual((await worker.stored("submissions")).map(s => s.key), [replacement, second]);
  assert.deepEqual(next.texts, ["first", "second"]);
  assert.deepEqual(deliveries(onod, "first"), [first, first, replacement]);
  assert.deepEqual(await prompts(worker), []);
  return { pasted: next.texts.length };
}

// The same logical prompt, retried in the same tab. Delay a copy of the first
// clear answer until the second attempt has a dirty composer of its own.
export async function stale(t, options) {
  const run = await held(t, options);
  const { worker, onod, boss, old } = run;
  const { open: { key, seen } } = await lose(run, old, "again");
  const dirty = async () => (await worker.view()).uncleared[0]?.clear;
  assert.deepEqual(await worker.post("/api/settle", { ...key, action: "resend", seen }), [200]);
  const previous = await eventually(dirty);
  assert.equal(previous.attempt, key.attempt);
  old.takes = false;
  assert.deepEqual(await worker.post("/api/clear", previous), [200]);
  await eventually(() => old.gate.state === "typing");
  const retry = old.gate.key;
  assert.equal(retry.message, key.message);
  assert.equal(retry.session, key.session);
  assert.notEqual(retry.attempt, key.attempt);
  onod.crash();
  await reconnect(worker, onod);
  const open = await eventually(async () => (await worker.view()).unresolved[0]);
  assert.deepEqual(open.key, retry);
  assert.deepEqual(await worker.post("/api/settle", { ...retry, action: "read", seen: open.seen }), [200]);
  const current = await eventually(dirty);
  assert.deepEqual(current, { session: old.session, attempt: retry.attempt, state: "dirty" });
  old.clear(previous);
  boss.ready();
  await acknowledged(onod);
  assert.deepEqual(await dirty(), current);
  await worker.restart();
  assert.deepEqual(await worker.stored("uncleared"), [{ state: "dirty", key: { session: old.session, attempt: retry.attempt } }]);
  return { pasted: old.texts.length };
}

// Keep a real busy answer on the host side until the role or the turn moves.
function delayReply(onod) {
  const say = onod.say.bind(onod);
  let answer;
  onod.say = message => {
    if (message.type !== "reply") return say(message);
    onod.say = say;
    answer = message;
  };
  return async () => {
    await eventually(() => answer, "a delivery reply");
    assert.deepEqual(answer.result, { type: "busy", state: "working" });
    return () => say(answer);
  };
}

export async function immediate(t, options) {
  const { worker, onod, old, next, works, assign, reload } = await held(t, options);
  await works(old);
  const receive = delayReply(onod);
  const args = { agentId: old.agentId, requestId: "immediate", delivery: "turn", text: "now" };
  const result = worker.rpc("tools/call", { name: "agents_prompt", arguments: args });
  const reply = await receive();
  const [pending] = await worker.stored("inFlight");
  assert.equal(pending.key.session, old.session);
  await assign(next);
  reply();
  const refusal = (await result).result.structuredContent.error;
  assert.deepEqual(pending.mail.target, { session: old.session });
  assert.equal(refusal.code, "busy");
  assert.equal(refusal.data.state, "working");
  await reload();
  assert.equal(await worker.refused("agents_prompt", args), "busy");
  assert.deepEqual(await worker.stored("inFlight"), []);
  assert.deepEqual(await prompts(worker), []);
  assert.deepEqual(deliveries(onod, "now"), [pending.key]);
  return { pasted: next.texts.length };
}

export async function interrupt(t, options) {
  const { worker, onod, old, next, id, works, assign, prompt, reload } = await held(t, options);
  const turn = await works(old);
  const unrelated = await works(next);
  await prompt(old, "ordinary");
  await prompt(old, "urgent", "interrupt");
  await eventually(async () => (await worker.view()).stops.some(stop => stop.turn === turn && stop.result === "sent"));
  const [first] = await prompts(worker);
  assert.deepEqual(first.target, { leadOf: id, lead: "research" });
  assert.equal(first.delivery, "interrupt");
  await assign(next);
  await reload();
  assert.equal(next.turn, unrelated);
  assert.deepEqual(next.texts, []);
  assert.deepEqual(stops(onod), [{ session: old.session, turn }]);
  old.finish("interrupted");
  await acknowledged(onod);
  next.finish();
  await eventually(() => next.texts.length > 0);
  assert.deepEqual(next.texts, ["urgent"]);
  next.finish();
  await eventually(() => next.texts.length === 2);
  assert.deepEqual(next.texts, ["urgent", "ordinary"]);
  assert.deepEqual(stops(onod), [{ session: old.session, turn }]);
  return { pasted: next.texts.length };
}

export async function later(t, options) {
  const { worker, onod, old, boss, works, prompt } = await held(t, options);
  const first = await works(old);
  // The open turn was at rest when reported and is working again when asked.
  old.log({ type: "ready" });
  await acknowledged(onod);
  const receive = delayReply(onod);
  await prompt(old, "delayed", "interrupt");
  const reply = await receive();
  const [pending] = await worker.stored("inFlight");
  assert.equal(pending.atRestIn, first);
  old.log({ type: "turn_ended", turn: first, outcome: "completed", subagents: 0, asked: false });
  const later = await works(old);
  reply();
  boss.ready();
  await acknowledged(onod);
  assert.equal(old.turn, later);
  assert.deepEqual(stops(onod), []);
  old.finish();
  await eventually(() => old.texts.length > 0);
  assert.deepEqual(deliveries(onod, "delayed"), [pending.key, pending.key]);
  return { pasted: old.texts.length };
}
