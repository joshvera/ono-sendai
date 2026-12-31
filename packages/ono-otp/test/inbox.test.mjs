import assert from "node:assert/strict";
import { test } from "node:test";
import { Desk } from "../drive/inbox.mjs";

test("the holder is checked at commit, but a receipt survives a transfer and a project move", () => {
  const d = new Desk();
  const { eng, worker, first, w } = d;
  const accept = d.call(eng, { kind: "accept", head: first.digest, challenges: [] });
  const decline = d.call(worker, { ...accept.write, kind: "decline" });
  d.assign("eng", worker);
  assert.equal(d.submit(accept), "Refused");
  assert.equal(w.refused, "forbidden");
  d.assign("eng", eng);
  assert.equal(d.submit(accept), "Written");
  const receipt = w.response.receipt;
  d.assign("eng", worker);
  assert.equal(d.submit(decline), "Refused");
  assert.equal(d.book().status, "accepted");
  assert.equal(d.submit(d.call(worker, accept.write)), "Refused");
  assert.equal(w.error.field, "head");
  assert.ok(w.error.reason.includes(accept.digest));
  assert.equal(d.submit(accept), "SameReceipt");
  w.command({ name: "projects_move", args: { sessions: [eng], projectId: null } });
  assert.equal(d.submit(accept), "SameReceipt");
  assert.deepEqual(w.response.receipt, receipt);
  d.end(eng);
  assert.equal(d.submit(accept), "Refused");
  assert.equal(w.refused, "session_ended");
});

test("an erased author still owns the offer across two wakes, even in another conversation", () => {
  const d = new Desk();
  const { w, first, lead } = d;
  const second = d.wake(lead);
  const third = d.wake(second);
  for (const agentId of [lead, second]) {
    w.command({ name: "agents_delete", args: { agentId, mode: "erase" } });
    assert.ok(!w.state.sessions.has(agentId));
  }
  d.assign("eng", third);
  for (const kind of ["accept", "decline"]) {
    const call = d.call(third, { kind, head: first.digest, challenges: [] }, { first: lead });
    assert.equal(d.submit(call), "Refused");
    assert.match(w.error.reason, /own offer/);
  }
  d.assign("research", third);
  assert.equal(d.submit(d.call(third, { kind: "close", head: first.digest, challenges: [], deliveries: [] },
    { first: lead })), "Written");
});

test("two roles on a session do not permit a single answer to challenges addressed to both", () => {
  const d = new Desk();
  const { lead, ops, eng, first } = d;
  const head = d.write(eng, { kind: "accept", head: first.digest, challenges: [] });
  const challenge = target => d.write(ops, { kind: "challenge", target, as: "ops" });
  const a = challenge(first.digest), b = challenge(head);
  d.assign("eng", lead);
  for (const challenges of [[a, b], [b, a], [a, a]]) {
    assert.equal(d.submit(d.call(lead, { kind: "answer", challenges })), "Refused");
  }
  const answer = d.write(lead, { kind: "answer", challenges: [b] });
  const result = d.write(lead, { kind: "result", head, offer: first.digest, challenges: [], deliveries: [] });
  const close = d.write(lead, { kind: "close", head: result, challenges: [a], deliveries: [] });
  assert.equal(d.wrong, false);
  const task = d.book();
  assert.equal(task.questions.size, 0);
  assert.equal(task.entries.get(answer).role, "eng");
  assert.equal(task.entries.get(close).role, "research");
  assert.equal(task.head, result);
  assert.equal(task.status, "closed");
});

test("a correction races a verdict, a result leaves it open, a successor delivers separately", () => {
  const d = new Desk();
  const { w, worker, eng, lead, first } = d;
  const head = d.write(eng, { kind: "accept", head: first.digest, challenges: [] });
  const latest = d.write(lead, { kind: "amend", head, challenges: [] });
  const delivery = { kind: "deliver", offer: first.digest };
  const old = d.write(worker, delivery);
  const verdict = d.call(eng, { kind: "decide", deliveries: [{ delivery: old, verdict: "taken" }] });
  const live = d.write(worker, { ...delivery, previous: old });
  assert.equal(d.submit(verdict), "Refused");
  const result = d.call(eng, { kind: "result", head: latest, offer: first.digest, challenges: [], deliveries: [live] });
  assert.equal(d.submit(result), "Written");
  const next = d.wake(worker);
  assert.equal(d.submit(d.call(next, { ...delivery, previous: live }, { first: worker })), "Refused");
  const late = d.write(next, { ...delivery, offer: latest }, { first: worker });
  d.assign("eng", lead);
  assert.deepEqual([...d.book().deliveries], [[live, worker], [late, next]]);
  const close = d.call(lead, { kind: "close", head: result.digest, challenges: [], deliveries: [live] });
  assert.equal(d.submit(close), "Refused");
  assert.ok(w.error.reason.includes(late));
  const decision = d.call(lead, { kind: "decide", deliveries: [{ delivery: late, verdict: "sent_back" }] });
  assert.equal(d.submit(decision), "Written");
  assert.equal(d.submit(close), "Written");
  assert.equal(d.submit(decision), "SameReceipt");
  assert.equal(d.wrong, false);
  assert.equal(d.book().deliveries.size, 0);
  assert.equal(d.book().accepted, first.digest);
});

test("role deletion names every open task and leaves the entire role patch unapplied", () => {
  const d = new Desk();
  d.write(d.lead, d.first.write, { task: "snow" });
  d.assign("eng", null);
  const before = d.w.state;
  const args = { projectId: d.project, workerRoles: { field: "Measure", eng: null } };
  assert.equal(d.w.send({ type: "command", command: { name: "projects_update", args } }), false);
  assert.ok(d.w.error.reason.includes("rain") && d.w.error.reason.includes("snow"));
  assert.equal(d.w.state, before);
});
