// RFD 0014 §§1, 2, 5, 7 and 8. Open the gate in this test process only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { patch } from "../drive/mutations.mjs";
patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
const { alarm, answer, change, end, features, finish, finished, parked, parking, pending, read, ready, say, setting, team, worker } =
  await import("../drive/parking-world.mjs");
const { block, chain, erase, group, late, older, opening, questions, reconnect, reload, split, transfer, wake } =
  await import("../drive/parking-recovery.mjs");
const { restartable, restored } = await import("#otp/restart");
const { tabOf } = await import("#otp/tabs");
const { AccountOtp } = await import("../../ono-worker/src/otp.ts");
const { Machine } = await import("../../ono-worker/src/machine.ts");

const createFrom = (a, sessionId) => a.run("agents_create", { sessionId, projectId: a.projectId, idempotencyKey: "from-" + sessionId });
const failures = a => a.state.mailbox.filter(m => m.source.kind === "failed" && m.source.worker === a.worker);

test("a live owner reserves every predecessor and tab, even when the new worker has no process", () => {
  const { a, first, alias, middle, create } = chain();
  end(a);
  reconnect(a);
  assert.equal(worker(a).compute, "parked");
  a.command({ name: "agents_create", args: create });
  assert.equal(a.response.created, false);
  assert.equal(a.response.session.id, a.worker);
  assert.equal(a.run("agents_create", { ...create, name: "Changed" }), false);
  assert.equal(a.refused, "idempotencyConflict");
  for (const name of [middle, first, alias]) {
    assert.equal(createFrom(a, name), false, name);
    assert.equal(a.error.field, "sessionId");
    assert.deepEqual(a.sent("host_command"), []);
  }
  wake(a);
  assert.equal(createFrom(a, alias), false);
  answer(a, opening(a));
  ready(a);
  assert.equal(createFrom(a, alias), false);
  end(a);
  assert.equal(createFrom(a, alias), true);
  assert.equal(a.sent("host_command")[0].resumedFrom, alias);
});

test("wake returns the owner several generations away and restart cannot open another tab", async () => {
  const { a, first } = chain();
  end(a);
  reconnect(a);
  const machine = new Machine({ load: () => a.state, commit() {} });
  const otp = new AccountOtp({ machine, run: command => machine.apply({ type: "command", command }, () => {}) });
  const result = otp.command("agents_wake", { agentId: first });
  assert.equal(machine.state.pendingHostCommands.size, 0);
  assert.equal((await result).value.id, a.worker);
  assert.equal(a.send({ type: "restart", session: first }), false);
  assert.match(a.error.reason, /Wake it first/);
  assert.equal(restored(a.state, first).successor, null);
  wake(a);
  answer(a, opening(a));
  ready(a);
  a.must({ type: "restart", session: first });
  assert.equal(restored(a.state, first).successor, a.worker);
  assert.deepEqual(a.sent("host_command"), []);
});

test("an erased middle or an ended sibling cannot hide the conversation's owner", () => {
  const { a, first, middle } = chain();
  end(a);
  erase(a, middle);
  reconnect(a);
  assert.equal(createFrom(a, first), false);
  const last = a.worker;
  erase(a, last);
  assert.equal(createFrom(a, first), true);
  const sibling = a.response.session.id;
  answer(a, pending(a, "agents_create", sibling));
  end(a, "normal", sibling);
  wake(a, first);
  const [open] = a.sent("host_command");
  assert.equal(createFrom(a, sibling), false);
  assert.equal(a.error.field, "sessionId");
  wake(a, sibling);
  assert.deepEqual(a.sent("host_command"), []);
  answer(a, open, "missing");
  assert.equal(createFrom(a, sibling), true);
});

test("a legacy branch of the same conversation still owns it after a reload", () => {
  const { a, first, middle } = chain();
  // Old rows have only the predecessor. The older worker could also store its tab's name.
  change(a, { resumedFrom: tabOf(a.state.sessions.get(first)) }, middle);
  const sessions = new Map(a.state.sessions);
  for (const id of [middle, a.worker]) {
    const { resumeRoot: _root, ...old } = sessions.get(id);
    sessions.set(id, old);
  }
  a.state = { ...a.state, sessions };
  reload(a);
  assert.equal(wake(a, first), true);
  assert.deepEqual(a.sent("host_command"), []);
  erase(a, middle);
  reconnect(a);
  assert.equal(createFrom(a, first), false);
});

test("a conflicting live owner left in storage prevents a prompt or wake from reopening", () => {
  const { a, first } = chain();
  end(a);
  change(a, { ended: null }, first);
  reconnect(a);
  assert.equal(wake(a), false);
  assert.equal(a.prompt(a.worker, "again"), true);
  assert.equal(a.status("again"), "failed");
  assert.equal(opening(a), undefined);
  assert.equal(worker(a).compute, "parked");
  assert.equal(failures(a).length, 1);
});

for (const how of ["refusal", "early end", "downgraded host"]) {
  test(how + " reaches the transferred subscription immediately and only once per reader", () => {
    const a = parked();
    const { other, reader } = transfer(a);
    a.promote(other, reader);
    a.command({ name: "agents_supervise", args: { supervisor: reader, worker: a.worker, on: ["failed"] } });
    a.ready(reader);
    if (how === "downgraded host") {
      change(a, { requested: { model: "large", effort: "high" } });
      a.offline();
      a.prompt(a.worker, "job");
      reload(a);
      a.online("h", features.filter(f => f !== "effort"));
    } else {
      a.prompt(a.worker, "job");
      reconnect(a);
      if (how === "early end") end(a, "crashed");
      else answer(a, opening(a), "missing");
    }
    assert.equal(a.status("job"), "failed");
    const mail = failures(a);
    assert.equal(mail.length, 2);
    assert.ok(mail.some(m => m.target.orchestratorOf === a.projectId));
    assert.ok(mail.some(m => m.target.orchestratorOf === other && m.delivery === "steer"));
    assert.equal(a.delivery().key.session, reader);
    a.answer(a.delivery().key, { type: "delivered" });
    reconnect(a);
    assert.deepEqual(failures(a).map(m => m.target), [{ orchestratorOf: a.projectId }]);
  });
}

test("a vacancy holds one failure for each interested role and none for a filtered role", () => {
  const a = parked();
  const { other, reader } = transfer(a);
  const excluded = a.project("Meadow");
  const supervisor = a.open(excluded);
  a.command({ name: "agents_supervise", args: { supervisor, worker: a.worker, on: ["completed"] } });
  end(a, "normal", supervisor);
  end(a, "normal", a.orchestrator);
  a.prompt(a.worker, "job");
  answer(a, opening(a), "missing");
  reconnect(a);
  assert.deepEqual(failures(a).map(m => m.target.orchestratorOf).sort(), [other, a.projectId].sort());
  a.promote(other, reader);
  a.ready(reader);
  assert.match(a.delivery().text, /could not reopen/);
});

for (const first of ["ok", "ready", "working"]) {
  test(first + " records the requested group, even if the project changes before the reply", () => {
    const a = split();
    const before = worker(a).placement;
    assert.ok(before.splitWith);
    wake(a);
    answer(a, opening(a), "missing");
    reload(a);
    assert.deepEqual(worker(a).placement, before);
    wake(a);
    const open = opening(a);
    group(a, "Later");
    reconnect(a);
    assert.deepEqual(a.sent("host_command")[0].placement, { group: "Updated" });
    if (first === "ok") answer(a, open);
    else say(a, { type: first });
    assert.deepEqual(worker(a).placement, { group: "Updated" });
    reload(a);
    assert.deepEqual(worker(a).placement, { group: "Updated" });
    if (first !== "ok") answer(a, open);
    if (first === "ok") ready(a);
    assert.equal(restartable(a.state, a.worker).error, null);
    end(a);
    reload(a);
    wake(a);
    assert.deepEqual(a.sent("host_command")[0].placement, { group: "Updated" });
  });
}

for (const result of ["refusal", "accepted", "ready", "ended"]) {
  test("a question leaves the open pending through reconnect until " + result, () => {
    const a = split();
    const before = worker(a).placement;
    const original = tabOf(worker(a));
    a.prompt(a.worker, "check");
    const open = opening(a);
    say(a, block[0]);
    assert.equal(questions(a).length, 1);
    group(a, "Later");
    reconnect(a);
    assert.deepEqual(worker(a).placement, before);
    if (result === "refusal") {
      answer(a, open, "missing");
      assert.equal(a.status("check"), "failed");
      assert.equal(worker(a).compute, "parked");
      assert.equal(questions(a).length, 0);
      assert.equal(failures(a).length, 1);
      assert.equal(tabOf(worker(a)), original);
      assert.deepEqual(worker(a).placement, before);
      return;
    }
    if (result === "accepted") answer(a, open);
    if (result === "ended") end(a, "crashed");
    if (result === "ready") {
      say(a, block[1]);
      ready(a);
    }
    assert.deepEqual(worker(a).placement, { group: "Updated" });
    assert.equal(tabOf(worker(a)), open.session);
    assert.equal(questions(a).length, result === "accepted" ? 1 : 0);
  });
}

test("a stored failure keeps the notice and discards the question from the lost tab", () => {
  const a = split();
  wake(a);
  say(a, block[0]);
  const held = questions(a);
  assert.equal(held.length, 1);
  end(a, "crashed");
  a.state = { ...a.state, mailbox: [...held, ...a.state.mailbox] };
  reload(a);
  assert.equal(questions(a).length, 0);
  assert.equal(failures(a).length, 1);
  assert.equal(worker(a).compute, "parked");
});

test("a resumed tab stored with a stale split can be restarted after an upgrade", () => {
  const a = split();
  const placement = worker(a).placement;
  wake(a);
  answer(a, opening(a));
  ready(a);
  change(a, { placement });
  reload(a);
  assert.equal(restartable(a.state, a.worker).error, null);
  end(a);
  a.must({ type: "restart", session: a.worker });
  assert.deepEqual(a.sent("host_command")[0].placement, { group: "Updated" });
});

for (const [what, events] of Object.entries({
  block, rest: [{ type: "resting", turn: "past" }, { type: "ready" }],
  background: [{ type: "subagents_ended", turn: "past", outcome: "finished" }],
})) {
  test("a " + what + " only seen during rollback invalidates the completion, even across another ready", () => {
    const a = finished();
    setting(a, false);
    a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
    older(a, events);
    ready(a);
    reconnect(a);
    setting(a, true);
    alarm(a);
    a.pass(6);
    assert.equal(pending(a, "agents_park"), undefined);
    assert.equal(worker(a).parkAt, undefined);
    a.command({ name: "agents_supervise", args: { supervisor: a.orchestrator, worker: a.worker } });
    finish(a);
    read(a);
    a.pass(5);
    assert.ok(pending(a, "agents_park"));
  });
}

test("a completion from before event tracking cannot be made current by a late link or receipt", () => {
  const a = team();
  const { turn, key } = finish(a, { late: true });
  const { sequence } = worker(a).done;
  change(a, { done: { turn, sequence, prompted: false, read: false } });
  reload(a);
  read(a);
  a.must({ type: "turn_linked", key, turn });
  ready(a);
  a.pass(6);
  assert.equal(worker(a).compute, undefined);
});

test("ready, receipt and reload with no missing event keep the completion eligible", () => {
  const a = team();
  finish(a);
  reload(a);
  ready(a);
  read(a);
  reconnect(a);
  a.pass(5);
  assert.ok(pending(a, "agents_park"));
});

for (const how of ["ordinary end", "park", "early end"]) {
  test("a late clear failure cannot recreate composer state after " + how, () => {
    const a = how === "ordinary end" ? team() : parking();
    if (how === "early end") {
      end(a);
      wake(a);
      answer(a, opening(a));
    }
    const tab = tabOf(worker(a));
    a.must({ type: "tab_hold", state: "dirty", key: { session: tab, attempt: "typed" } });
    late(a, tab);
    assert.equal(a.state.failedClears.get(a.worker), "typed");
    end(a);
    reconnect(a);
    late(a, tab);
    assert.equal(a.state.failedClears.has(a.worker), false);
    if (how !== "ordinary end") {
      wake(a);
      late(a, tab);
      assert.equal(a.state.failedClears.has(a.worker), false);
    }
  });
}

test("upgrade drops a closed tab's stored composer state and keeps live tabs alone", () => {
  const a = parked();
  a.must({ type: "tab_hold", state: "dirty", key: { session: a.orchestrator, attempt: "typed" } });
  late(a, a.orchestrator);
  a.state = { ...a.state, failedClears: new Map(a.state.failedClears).set(a.worker, "old"),
    pendingClears: [{ session: a.worker, attempt: "old" }], refusals: new Map([[a.worker, 0]]),
    uncleared: [...a.state.uncleared, { key: { session: a.worker, hold: "old" }, state: "held" }] };
  reconnect(a);
  assert.deepEqual([...a.state.failedClears], [[a.orchestrator, "typed"]]);
  assert.deepEqual(a.state.uncleared, [{ state: "dirty", key: { session: a.orchestrator, attempt: "typed" } }]);
  assert.deepEqual([a.sent("clear"), [...a.state.refusals]], [[], []]);
});

test("upgrade drops a parked tab's lone Clear sequence and keeps a live tab's sequence", () => {
  const a = parked();
  a.state = { ...a.state, clearSeqs: new Map([[a.worker, 3], [a.orchestrator, 5]]) };
  reload(a);
  assert.deepEqual([...a.state.clearSeqs], [[a.orchestrator, 5]]);
});
