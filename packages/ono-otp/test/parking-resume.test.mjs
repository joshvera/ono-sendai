// RFD 0014 §5 and §7. No setting or input opens the gate in a deployed worker.
import assert from "node:assert/strict";
import { test } from "node:test";
import { patch } from "../drive/mutations.mjs";
patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
const { answer, change, end, features, finish, parked, parking, pending, project, read, ready, say, worker } =
  await import("../drive/parking-world.mjs");
const { tabOf, tabsOf } = await import("#otp/tabs");
const { agents, sessionStatus } = await import("#otp/queries");
const { AccountOtp } = await import("../../ono-worker/src/otp.ts");
const { decode, encode } = await import("../../ono-worker/src/store.ts");

const wake = a => a.run("agents_wake", { agentId: a.worker });
const remove = (a, mode = "archive") => a.command({ name: "agents_delete", args: { agentId: a.worker, mode } });
const opening = a => pending(a, "agents_wake");
const resuming = () => {
  const a = parked();
  assert.equal(wake(a), true);
  return a;
};
const role = a => {
  a.command({ name: "projects_update", args: { projectId: a.projectId, workerRoles: { checks: "verify" } } });
  a.command({ name: "projects_role", args: { projectId: a.projectId, role: "checks", session: a.worker } });
};
const again = a => {
  wake(a);
  answer(a, opening(a));
  finish(a);
  read(a);
  a.pass(5);
  end(a);
};

test("the stored worker survives a refusal, park and resume with exactly the same fields", () => {
  const a = parking();
  const reload = () => {
    const restored = decode(encode(a.state));
    assert.deepEqual(restored, a.state);
    a.state = restored;
  };
  reload();
  answer(a, pending(a, "agents_park"), "busy");
  reload();
  a.pass(60);
  answer(a, pending(a, "agents_park"));
  end(a);
  reload();
  wake(a);
  reload();
  answer(a, opening(a));
  ready(a);
  reload();
  assert.equal(sessionStatus(worker(a)), "idle");
});

for (const [phase, start] of Object.entries({ parking, parked, resuming })) {
  const isParked = phase === "parked";
  const isClosing = phase === "parking";

  for (const delivery of ["followUp", "steer", "interrupt"]) {
    test(phase + " queues " + delivery + " and opens exactly once before delivering", () => {
      const a = start();
      assert.equal(a.prompt(a.worker, "job", delivery), true);
      assert.equal(a.response.submission.status, "queued");
      assert.equal(a.response.waitsOn.reason, isClosing ? "parking" : "resuming");
      assert.deepEqual(a.sent("deliver"), []);
      assert.equal(a.sent("host_command").length, Number(isParked));
      if (isClosing) {
        answer(a, pending(a, "agents_park"));
        assert.equal(worker(a).compute, "parking");
        assert.equal(opening(a), undefined);
        const ended = end(a);
        assert.deepEqual(a.sent("ack_event"), [{ type: "ack_event", session: a.worker, id: ended }]);
      }
      const open = opening(a);
      assert.equal(open.resumedFrom, a.worker);
      assert.notEqual(open.session, a.worker);
      assert.equal(worker(a).compute, "resuming");
      answer(a, open);
      assert.deepEqual(a.sent("deliver"), []);
      ready(a);
      assert.equal(worker(a).compute, undefined);
      assert.equal(a.delivery().key.session, open.session);
      assert.equal(a.delivery().text, "job");
    });
  }

  test(phase + " has its own status, refuses an immediate turn and handles wake", () => {
    const a = start();
    assert.equal(sessionStatus(worker(a)), phase);
    assert.deepEqual(agents(a.state, { status: [phase] }).value.items.map(s => s.id), [a.worker]);
    assert.equal(a.prompt(a.worker, "immediate", "turn"), false);
    assert.match(a.error.reason, isClosing ? /is being parked/ : isParked ? /is parked/ : /is being reopened/);
    assert.equal(a.status("immediate"), undefined);
    assert.equal(wake(a), !isClosing);
    if (isClosing) assert.match(a.error.reason, /few seconds/i);
    assert.equal(a.sent("host_command").length, Number(isParked));
  });

  test(phase + " needs a tab for configuration, promotion, moves, supervision, a split or restart", () => {
    const a = start();
    const { worker: id, projectId, orchestrator } = a;
    const newAgent = { idempotencyKey: "another", harness: "claude", workspace: "file://h/w" };
    a.must({ type: "found", host: "h", agents: [{ session: "outside", harness: "claude", workspace: null, label: null }] });
    const before = a.state;
    for (const [command, args] of [
      ["agents_configure", { agentId: id, modelId: "large" }],
      ["projects_orchestrate", { session: id, projectId }],
      ["projects_move", { sessions: [id], projectId: null }],
      ["projects_create", { sessions: [orchestrator, id], name: "Elsewhere" }],
      ["agents_supervise", { worker: orchestrator, supervisor: id }],
      ["agents_create", { ...newAgent, supervisor: id }],
      ["agents_adopt", { agentId: "outside", host: "h", supervisor: id }],
      ["agents_create", { ...newAgent, placement: { splitWith: id } }],
    ]) {
      assert.equal(a.run(command, args), false, command);
      assert.match(a.error.reason, /wake it first/i, command);
      assert.equal(a.state, before, command);
    }
    assert.equal(a.send({ type: "restart", session: id }), false);
    assert.match(a.error.reason, /wake it first/i);
  });

  test(phase + " stores renames, worker roles and project instructions and tells any tab", () => {
    const a = start();
    const tab = tabOf(worker(a));
    a.command({ name: "agents_update", args: { agentId: a.worker, name: "Flint" } });
    assert.equal(worker(a).name, "Flint");
    assert.deepEqual(a.sent("name").map(e => e.session), isParked ? [] : [tab]);
    role(a);
    assert.equal(project(a).roleBindings.checks, a.worker);
    assert.deepEqual(a.sent("assign").map(e => e.session), isParked ? [] : [tab]);
    a.command({ name: "projects_update", args: { projectId: a.projectId, instructions: "new text" } });
    assert.match(worker(a).assignment.instructions, /new text/);
    assert.match(worker(a).assignment.instructions, /verify/);
    assert.deepEqual(a.sent("assign").filter(e => e.session === tab).map(e => e.assignment), isParked ? [] : [worker(a).assignment]);
    if (isParked) {
      change(a, { requested: { model: "large", effort: "high" } });
      wake(a);
      const [assignment, open] = a.effects.filter(e => ["assign", "host_command"].includes(e.type));
      assert.equal(assignment.type, "assign");
      assert.equal(assignment.session, open.session);
      assert.deepEqual(assignment.assignment, worker(a).assignment);
      assert.deepEqual(open.command.args, { agentId: a.worker, model: "large", effort: "high" });
      assert.match(open.label, /Flint/);
    }
  });

  test(phase + " lets the sender cancel a queued prompt without undoing an open", () => {
    const a = start();
    if (isParked) a.offline();
    assert.equal(a.prompt(a.worker, "cancel"), true);
    a.command({ name: "agents_cancel", args: { agentId: a.worker, submissionId: "cancel" } });
    assert.equal(a.status("cancel"), "cancelled");
    if (isClosing) end(a);
    if (isParked) a.online("h", features);
    if (phase === "resuming") {
      answer(a, opening(a));
      ready(a);
      assert.equal(worker(a).compute, undefined);
    } else assert.equal(worker(a).compute, "parked");
    assert.deepEqual(a.sent("deliver"), []);
    assert.equal(opening(a), undefined);
  });

  test(phase + " deletes behind an open command, or immediately when parked offline", () => {
    const a = start();
    if (isParked) a.offline();
    const tab = tabOf(worker(a));
    remove(a);
    assert.equal(worker(a).archived, true);
    if (isParked) assert.deepEqual(a.sent("host_command"), []);
    else {
      const del = pending(a, "agents_delete");
      assert.equal(del.session, tab);
      assert.deepEqual([...a.state.pendingHostCommands.keys()].at(-1), del.request);
      assert.equal(worker(a).ended, null);
      if (!isClosing) answer(a, opening(a));
      end(a);
      answer(a, del);
    }
    assert.ok(worker(a).ended);
    assert.equal(worker(a).compute, undefined);
    assert.equal(a.state.pendingHostCommands.size, 0);
  });
}

test("deleting a parked role holder requires authority and sends no host command", () => {
  const a = parked();
  role(a);
  const peer = a.open(a.projectId);
  const command = { name: "agents_delete", args: { agentId: a.worker, mode: "archive" } };
  const before = a.state;
  assert.equal(a.send({ type: "command", caller: { host: "h", tab: peer }, command }), false);
  assert.equal(a.error.code, "forbidden");
  assert.equal(a.state, before);
  assert.equal(project(a).roleBindings.checks, a.worker);
  a.must({ type: "command", caller: { host: "h", tab: a.orchestrator }, command });
  assert.ok(worker(a).ended);
  assert.equal(project(a).roleBindings?.checks, undefined);
  assert.deepEqual(a.sent("host_command"), []);
});

test("offline mail stays stuck until reconnect, then resumes even on an older onod", () => {
  const a = parked();
  a.offline();
  assert.equal(wake(a), false);
  assert.equal(a.refused, "host_offline");
  assert.equal(a.prompt(a.worker, "later"), true);
  assert.equal(a.response.waitsOn.reason, "host_offline");
  a.pass(6);
  assert.ok(a.state.mailbox.some(m => m.source.kind === "stuck"));
  assert.equal(opening(a), undefined);
  a.online();
  const open = opening(a);
  assert.equal(open.resumedFrom, a.worker);
  answer(a, open);
  ready(a);
  assert.equal(a.delivery().key.session, open.session);
});

test("an old host must not silently drop a requested effort on wake or a prompt", () => {
  const a = parked();
  change(a, { requested: { model: "large", effort: "high" } });
  a.online();
  assert.equal(wake(a), false);
  assert.equal(a.refused, "unsupported");
  assert.equal(a.prompt(a.worker, "job"), true);
  assert.equal(a.response.submission.status, "failed");
  assert.equal(opening(a), undefined);
});

test("a pending close is replayed on a capable host, and a downgrade waits for evidence", () => {
  for (const evidence of ["ready", "blocked", "working", "ended"]) {
    const a = parking();
    const close = pending(a, "agents_park");
    a.offline();
    a.online("h", features);
    assert.equal(a.sent("host_command")[0].request, close.request);
    a.online();
    assert.equal(pending(a, "agents_park"), undefined);
    a.pass(70);
    assert.equal(worker(a).compute, "parking");
    say(a, { type: evidence, record: null, on: "permission", reason: "normal", stranded: false, evidence: null });
    assert.equal(worker(a).compute, evidence === "ended" ? "parked" : undefined);
    answer(a, close, "late refusal");
    assert.equal(worker(a).parkAt, undefined);
  }
});

test("a new turn makes a close an ordinary end, a refusal lets waiting mail go through", () => {
  const a = parking();
  say(a, { type: "working" });
  end(a);
  assert.ok(worker(a).ended);
  const b = parking();
  b.prompt(b.worker, "waiting");
  answer(b, pending(b, "agents_park"), "busy");
  assert.equal(b.delivery().text, "waiting");
  assert.equal(worker(b).parkAt, undefined);
});

test("a wake alone cannot park again and a subsequent turn must earn its own done", () => {
  const a = resuming();
  const open = opening(a);
  answer(a, open);
  ready(a);
  a.pass(70);
  assert.equal(worker(a).done, undefined);
  assert.equal(worker(a).compute, undefined);
  finish(a);
  read(a);
  a.pass(5);
  assert.equal(pending(a, "agents_park").session, open.session);
  end(a, "crashed");
  assert.equal(worker(a).compute, "parked");
  wake(a);
  assert.equal(opening(a).resumedFrom, open.session);
});

test("each name of a parked worker is reserved until the worker ends", () => {
  for (const index of [0, 1, 2]) {
    const a = parked();
    again(a);
    again(a);
    const tabs = tabsOf(worker(a));
    assert.equal(tabs.length, 3);
    const args = { idempotencyKey: "reopen", sessionId: tabs[index] };
    assert.equal(a.run("agents_create", args), false);
    wake(a);
    assert.equal(a.run("agents_create", args), false);
    answer(a, opening(a));
    ready(a);
    assert.equal(a.run("agents_create", args), false);
    end(a);
    assert.equal(a.run("agents_create", args), true);
    assert.equal(a.sent("host_command")[0].resumedFrom, tabOf(worker(a)));
    assert.equal(a.response.session.resumedFrom, a.worker);
    assert.equal(wake(a), true);
    assert.deepEqual(a.sent("host_command"), []);
  }
});

test("a question on resume is reported and blocks delivery until ready or working", () => {
  for (const event of ["ready", "working"]) {
    const a = resuming();
    answer(a, opening(a));
    say(a, { type: "blocked", record: null, on: "permission" });
    assert.equal(worker(a).compute, "resuming");
    assert.equal(sessionStatus(worker(a)), "input_required");
    assert.ok(a.state.mailbox.some(m => m.source.kind === "blocked"));
    a.prompt(a.worker, "job");
    assert.equal(a.status("job"), "queued");
    assert.equal(a.response.waitsOn.reason, "resuming");
    say(a, { type: "unblocked", record: null });
    say(a, { type: event });
    assert.equal(worker(a).compute, undefined);
    assert.equal(a.sent("deliver").length, Number(event === "ready"));
  }
});

test("an end after ready leaves an attempted prompt unconfirmed", () => {
  const a = resuming();
  answer(a, opening(a));
  a.prompt(a.worker, "job");
  ready(a);
  assert.equal(a.delivery().text, "job");
  end(a);
  assert.equal(a.status("job"), "unconfirmed");
  assert.ok(worker(a).ended);
});

for (const how of ["refused", "ended", "blocked then ended"]) {
  test(how + " fails all waiting mail, keeps roles and subscriptions and tells each interested reader once", async () => {
    const a = parked();
    role(a);
    const lead = a.open(a.projectId);
    const quiet = a.open(a.projectId);
    a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
    for (const [supervisor, on] of [[lead, ["failed"]], [quiet, ["completed"]], [a.orchestrator, ["failed"]]]) {
      a.command({ name: "agents_supervise", args: { worker: a.worker, supervisor, on } });
    }
    const links = a.state.supervisions;
    a.prompt(a.worker, "first");
    const open = opening(a);
    a.prompt(a.worker, "second");
    if (how === "refused") answer(a, open, "folder missing");
    else {
      if (how === "blocked then ended") {
        answer(a, open);
        say(a, { type: "blocked", record: null, on: "permission" });
      }
      end(a, "crashed");
    }
    const otp = new AccountOtp({ machine: { state: a.state, until() { assert.fail("failed submissions must settle immediately"); } } });
    for (const submissionId of ["first", "second"]) {
      const { value } = await otp.query("agents_submission", { agentId: a.worker, submissionId, waitMs: 5000 });
      assert.equal(value.status, "failed");
      assert.match(value.reason, how === "refused" ? /could not reopen the worker: folder missing/ : /ended before it was ready/);
      assert.equal(value.waitsOn, null);
    }
    assert.deepEqual(a.state.supervisions, links);
    assert.equal(project(a).roleBindings.checks, a.worker);
    assert.equal(worker(a).compute, "parked");
    assert.equal(worker(a).ended, null);
    const failures = a.state.mailbox.filter(m => m.source.worker === a.worker && m.source.kind === "failed");
    assert.deepEqual(failures.map(m => m.target), [{ orchestratorOf: a.projectId }, { session: lead }]);
    a.online("h", features);
    a.pass(65);
    assert.equal(opening(a), undefined);
    assert.equal(a.prompt(a.worker, "again"), true);
    assert.equal(opening(a).resumedFrom, how === "refused" ? a.worker : open.session);
    assert.notEqual(opening(a).session, open.session);
  });
}

test("a failed open cannot consume the delete of a tab that never was", () => {
  for (const mode of ["archive", "erase"]) {
    const a = resuming();
    const open = opening(a);
    remove(a, mode);
    const del = pending(a, "agents_delete");
    answer(a, open, "missing");
    assert.equal(worker(a).compute, undefined);
    assert.ok(worker(a).ended);
    assert.equal(tabOf(worker(a)), a.worker);
    assert.equal(pending(a, "agents_delete").session, open.session);
    answer(a, del);
    assert.equal(pending(a, "agents_delete"), undefined);
    assert.equal(worker(a) === undefined, mode === "erase");
  }
  const a = parked();
  a.offline();
  remove(a, "erase");
  assert.equal(worker(a), undefined);
});

test("a real wake waits on the new tab and returns the existing worker, or reports an early end", async () => {
  const { Machine } = await import("../../ono-worker/src/machine.ts");
  for (const early of [true, false]) {
    const a = parked();
    const machine = new Machine({ load: () => a.state, commit() {} });
    const apply = input => machine.apply(input, () => {});
    const otp = new AccountOtp({ machine, run: command => apply({ type: "command", command }) });
    const result = otp.command("agents_wake", { agentId: a.worker });
    const [open] = machine.state.pendingHostCommands.values();
    assert.notEqual(open.session, a.worker);
    const input = early ? {
      type: "event", event: { id: open.session + ":1", session: open.session, sequence: 1,
        event: { type: "ended", reason: "crashed", stranded: false, evidence: null } },
    } : { type: "host_result", request: open.request, session: open.session, result: { type: "ok" } };
    assert.equal(apply(input).ok, true);
    const reply = await result;
    assert.equal(reply.ok, !early);
    if (early) assert.match(reply.error.reason, /ended before it was ready/);
    else assert.equal(reply.value.id, a.worker);
  }
});

test("without a supervision the project's role still hears of a failed resume once", () => {
  const a = parked();
  a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
  wake(a);
  const open = opening(a);
  answer(a, open, "missing");
  answer(a, open, "missing");
  assert.deepEqual(a.state.mailbox.filter(m => m.source.kind === "failed").map(m => m.target), [{ orchestratorOf: a.projectId }]);
});

test("a pending open keeps the original tab IDs across a reconnect and an offline edit", () => {
  const a = parked();
  again(a);
  wake(a);
  const [original] = a.sent("host_command");
  assert.deepEqual(original.placement, { group: project(a).name });
  assert.equal(original.resumedFrom, worker(a).tabs[1]);
  a.offline();
  a.command({ name: "projects_update", args: { projectId: a.projectId, instructions: "edited offline" } });
  assert.deepEqual(a.sent("assign"), []);
  a.online("h", features);
  assert.deepEqual(a.sent("host_command"), [original]);
  assert.deepEqual(a.sent("assign").find(e => e.session === original.session).assignment, worker(a).assignment);
  assert.match(worker(a).assignment.instructions, /edited offline/);
});

test("a prompt waiting on a close prevents another worker on that conversation", () => {
  const a = parking();
  assert.equal(a.run("agents_create", { idempotencyKey: "new", sessionId: a.worker }), false);
  a.prompt(a.worker, "wait");
  assert.equal(a.run("agents_create", { idempotencyKey: "new", sessionId: a.worker }), false);
  end(a);
  assert.equal(a.run("agents_create", { idempotencyKey: "new", sessionId: tabOf(worker(a)) }), false);
});

test("resume opens in the project's current group, never in the old split", () => {
  const a = parked();
  change(a, { placement: { splitWith: "gone" } });
  a.command({ name: "projects_update", args: { projectId: a.projectId, placement: { group: "Updated" } } });
  assert.equal(wake(a), true);
  assert.deepEqual(opening(a).placement, { group: "Updated" });
});
