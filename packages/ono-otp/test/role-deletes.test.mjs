import assert from "node:assert/strict";
import { test } from "node:test";
import { ENDED, setup } from "./role-deletes.ts";

test("confirmed archive before end survives a late failure of an overlapping delete and then settles", () => {
  const { w, worker, askDelete, hostCommands, hostResult, endWorker, session, project } = setup();
  const first = askDelete("archive");
  const second = askDelete("archive");

  hostResult(first.request, true);
  endWorker();
  // Confirmed entry must stay while the second delete is still unanswered.
  assert.equal(w.state.pendingHostCommands.get(first.request)?.confirmed, true);
  assert.equal(w.state.pendingHostCommands.get(second.request)?.confirmed, false);
  assert.equal(session()?.archived, true);
  assert.equal(project()?.lastHolders?.build, worker);

  // Reconnect must resend only the unanswered delete, never the confirmed one.
  w.must({ type: "connection", host: { id: "h", online: false } });
  w.online();
  assert.deepEqual(
    hostCommands().map(e => e.request),
    [second.request],
  );

  hostResult(second.request, false);
  assert.equal(session()?.archived, true);
  assert.equal(project()?.lastHolders?.build, worker);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("confirmed archive after end survives a late failure of an overlapping delete and then settles", () => {
  const { w, worker, askDelete, hostResult, endWorker, session, project } = setup();
  const first = askDelete("archive");
  const second = askDelete("archive");

  endWorker();
  hostResult(first.request, true);
  assert.equal(w.state.pendingHostCommands.get(first.request)?.confirmed, true);
  assert.equal(session()?.archived, true);

  hostResult(second.request, false);
  assert.equal(session()?.archived, true);
  assert.equal(project()?.lastHolders?.build, worker);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("manual archive of an ended session while a delete is pending survives late failure without resending", () => {
  const { w, worker, askDelete, hostCommands, hostResult, endWorker, session, project } = setup();
  const pending = askDelete("archive");
  endWorker();

  // Manual archive by hand while `pending` is still unanswered.
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
  assert.equal(hostCommands().length, 0);
  assert.equal(w.state.pendingHostCommands.size, 2);

  // Repeated manual archive must not append duplicate confirmed marks (review finding 3).
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
  assert.equal(w.state.pendingHostCommands.size, 2);
  assert.equal(project()?.lastHolders?.build, worker);

  // Reconnect must never send the synthetic confirmed archive mark.
  w.must({ type: "connection", host: { id: "h", online: false } });
  w.online();
  assert.deepEqual(
    hostCommands().map(e => e.request),
    [pending.request],
  );

  hostResult(pending.request, false);
  assert.equal(session()?.archived, true);
  assert.equal(project()?.lastHolders?.build, worker);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("manual archive of an ended session adds no extra mark when another delete is already confirmed", () => {
  const { w, worker, askDelete, hostResult, endWorker, session } = setup();
  const first = askDelete("archive");
  const second = askDelete("archive");
  hostResult(first.request, true);
  endWorker();

  assert.equal(w.state.pendingHostCommands.size, 2);
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
  // Finding 3: `mark` stays false when `first` is already confirmed.
  assert.equal(w.state.pendingHostCommands.size, 2);
  assert.deepEqual(
    [...w.state.pendingHostCommands.keys()].sort(),
    [first.request, second.request].sort(),
  );

  hostResult(second.request, false);
  assert.equal(session()?.archived, true);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("manual erase of an ended session erases immediately and settles confirmed deletes once unanswered ones finish", () => {
  const { w, worker, askDelete, hostResult, endWorker, session, project } = setup();
  const first = askDelete("archive");
  const second = askDelete("archive");
  hostResult(first.request, true);
  endWorker();

  // Manual erase while `second` is still unanswered.
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "erase" } });
  assert.equal(session(), undefined);
  assert.equal(project()?.roleBindings?.build, undefined);
  assert.equal(project()?.lastHolders?.build, undefined);
  // Confirmed entry stays until the unanswered delete answers, then settles cleanly.
  assert.equal(w.state.pendingHostCommands.size, 2);

  hostResult(second.request, false);
  assert.equal(session(), undefined);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("manual erase of an ended session settles leftover confirmed deletes when no unanswered delete remains", () => {
  const { w, worker, askDelete, hostResult, endWorker, session, project, pendingHostCommand, restorePendingHostCommand } = setup();
  const first = askDelete("archive");
  hostResult(first.request, true);
  const confirmed = pendingHostCommand(first.request);
  assert.ok(confirmed?.confirmed);
  endWorker();
  // Already settled on end when no unanswered deletes exist.
  assert.equal(w.state.pendingHostCommands.size, 0);

  // Re-inject a leftover confirmed delete (e.g. from an older release) to verify erase settles it directly.
  restorePendingHostCommand(first.request, confirmed);
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "erase" } });
  assert.equal(session(), undefined);
  assert.equal(project()?.lastHolders?.build, undefined);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("confirmed erase before end erases on end and settles once an overlapping delete answers", () => {
  for (const lateOk of [true, false]) {
    const { w, worker, askDelete, hostResult, endWorker, session, project } = setup();
    const eraseCmd = askDelete("erase");
    const archiveCmd = askDelete("archive");
    hostResult(eraseCmd.request, true);
    endWorker();

    assert.equal(session(), undefined);
    assert.equal(project()?.lastHolders?.build, undefined);
    // Settled once the overlapping archive answers (either ok or failed).
    hostResult(archiveCmd.request, lateOk);
    assert.equal(session(), undefined);
    assert.equal(w.state.pendingHostCommands.size, 0);
  }
});

test("all overlapping deletes failing restores both live and ended sessions", () => {
  // Live session restores archived=false and role.
  {
    const { w, worker, askDelete, hostResult, session, project } = setup();
    const first = askDelete("archive");
    const second = askDelete("erase");
    hostResult(first.request, false);
    assert.equal(session()?.archived, true);
    hostResult(second.request, false);
    assert.equal(session()?.archived, false);
    assert.equal(project()?.roleBindings?.build, worker);
    assert.equal(w.state.pendingHostCommands.size, 0);
  }

  // Ended session restores archived=false while keeping lastHolders.
  {
    const { w, worker, askDelete, hostResult, endWorker, session, project } = setup();
    const first = askDelete("archive");
    const second = askDelete("erase");
    endWorker();
    hostResult(first.request, false);
    assert.equal(session()?.archived, true);
    hostResult(second.request, false);
    assert.equal(session()?.archived, false);
    assert.equal(project()?.lastHolders?.build, worker);
    assert.equal(w.state.pendingHostCommands.size, 0);
  }
});

test("a second conflicting host_result on a confirmed delete is ignored", () => {
  const { w, askDelete, hostResult, endWorker, session } = setup();
  const first = askDelete("archive");
  hostResult(first.request, true);
  hostResult(first.request, false);
  assert.equal(session()?.archived, true);
  assert.equal(w.state.pendingHostCommands.get(first.request)?.confirmed, true);

  endWorker();
  assert.equal(session()?.archived, true);
  assert.equal(w.state.pendingHostCommands.size, 0);
});

test("manual archive on a resumed tab matches its worker and survives a pending delete failure", () => {
  const { w, worker, askDelete, hostResult, session, setWorkerTabs } = setup();
  const current = session();
  assert.ok(current);
  // Give the worker a second tab so `tabOf(session) !== worker`.
  setWorkerTabs([worker, "tab-2"]);

  const pending = askDelete("archive");
  assert.equal(pending.session, "tab-2");
  assert.equal(w.state.pendingHostCommands.get(pending.request)?.worker, worker);

  w.must({ type: "event", event: { id: "ev-end", session: "tab-2", sequence: 1, event: ENDED } });
  w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
  assert.equal(w.state.pendingHostCommands.size, 2);

  hostResult(pending.request, false, "tab-2");
  assert.equal(session()?.archived, true);
  assert.equal(w.state.pendingHostCommands.size, 0);
});
