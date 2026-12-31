// RFD 0018 §4. The caller comes from the transport, outside the tool and its arguments.
import assert from "node:assert/strict";
import { test } from "node:test";
import { transition } from "#otp/transition";
import { Account } from "./helpers.mjs";

const agent = (tab, host = "h") => ({ tab, host });

function team() {
  const a = Account.team();
  const { projectId, worker, orchestrator } = a;
  const other = a.open(projectId);
  const project = () => a.state.projects.get(projectId);
  const run = (caller, name, args) => {
    const result = transition(a.state, { type: "command", command: { name, args }, caller },
      { now: ++a.clock, inputId: "test" + a.clock, mailboxLimit: 50 });
    if (result.ok) a.state = result.value.state;
    return result;
  };
  const allow = (...args) => {
    const result = run(...args);
    assert.ok(result.ok, JSON.stringify(result.error));
  };
  function deny(...args) {
    const before = structuredClone(a.state);
    const result = run(...args);
    assert.equal(result.ok, false, "accepted " + JSON.stringify(args));
    assert.equal(result.error.code, "forbidden", JSON.stringify(result.error));
    assert.deepEqual(a.state, before);
  }
  allow("viewer", "projects_update", { projectId, workerRoles: { build: "Build", check: "Check" } });
  const build = session => ({ projectId, role: "build", session });
  allow("viewer", "projects_role", build(worker));
  return { a, projectId, worker, orchestrator, other, project, build, allow, deny };
}

test("only the viewer or the current orchestrator gives a role, even to oneself or into a vacancy", () => {
  const { a, projectId, worker, orchestrator, other, project, build, allow, deny } = team();
  const lead = agent(orchestrator);
  const give = { projectId, session: other };
  for (const caller of [undefined, "mcp", agent(worker), agent(other), agent(orchestrator, "wrong"), agent("unknown")]) {
    deny(caller, "projects_orchestrate", give);
    deny(caller, "projects_role", build(other));
    deny(caller, "projects_role", { ...build(worker), role: "check" });
  }
  deny("mcp", "projects_orchestrate", { projectId, session: orchestrator });
  deny("mcp", "projects_role", { ...build(worker), caller: lead });
  allow(lead, "projects_role", build(orchestrator));
  allow(lead, "projects_orchestrate", give);
  deny(lead, "projects_role", build(other));
  allow(lead, "projects_role", build(null));
  deny(lead, "projects_role", build(null));
  allow(agent(other), "projects_role", build(worker));
  a.end(other);
  deny(agent(other), "projects_role", build(null));
  deny(agent(worker), "projects_orchestrate", { projectId, session: worker });
  allow("viewer", "projects_orchestrate", { projectId, session: worker });
  assert.equal(project().orchestrator.session, worker);
});

test("adoption with the role is protected, including a retry. Ordinary adoption stays open", () => {
  const { a, projectId, orchestrator, worker, allow, deny } = team();
  a.end(orchestrator);
  const args = { projectId, host: "h", agentId: "guest", orchestrator: true };
  a.online("h", ["adopt"]);
  a.must({ type: "found", host: "h", agents: ["guest", "friend"].map(session =>
    ({ session, harness: "codex", workspace: "file://h/w", label: null })) });
  deny("mcp", "agents_adopt", args);
  deny(agent(worker), "agents_adopt", args);
  allow("viewer", "agents_adopt", args);
  deny("mcp", "agents_adopt", args);
  allow("mcp", "agents_adopt", { ...args, agentId: "friend", orchestrator: false });
});

test("a move checks every source in the original state, including create with sessions, or moves nobody", () => {
  const { a, projectId, worker, orchestrator, other, allow, deny } = team();
  const elsewhere = a.project("Other");
  const away = a.open(elsewhere);
  a.promote(elsewhere, away);
  for (const [name, args] of [["projects_move", { projectId: null }], ["projects_create", { name: "New" }]]) {
    deny("mcp", name, { ...args, sessions: [other, worker] });
    deny(agent(worker), name, { ...args, sessions: [worker, orchestrator] });
    deny(agent(orchestrator), name, { ...args, sessions: [orchestrator, away] });
  }
  allow("mcp", "projects_move", { projectId, sessions: [worker] });
  allow("mcp", "projects_move", { projectId: null, sessions: [other] });
  allow(agent(orchestrator), "projects_create", { name: "New", sessions: [orchestrator, worker] });
});

test("a custom holder may give up its own roles, and may archive only if it speaks for all of them", () => {
  const { projectId, worker, other, orchestrator, allow, deny, build } = team();
  const self = agent(worker);
  const archive = { projectId, archived: true };
  deny(self, "projects_update", archive);
  allow(agent(orchestrator), "projects_move", { projectId: null, sessions: [orchestrator] });
  allow(self, "projects_update", archive);
  deny(self, "projects_move", { projectId: null, sessions: [worker] });
  deny("mcp", "agents_delete", { agentId: worker, mode: "erase" });
  allow("mcp", "projects_update", { projectId, archived: false });
  deny(self, "projects_role", build(other));
  allow(self, "agents_delete", { agentId: worker, mode: "archive" });
  deny(self, "projects_role", build(null));
  deny(self, "agents_delete", { agentId: worker, mode: "erase" });
  allow("viewer", "projects_role", build(other));
});

test("archiving does not empower a suspended orchestrator, even in a combined update", () => {
  const { a, projectId, worker, orchestrator, other, allow, deny } = team();
  const lead = agent(orchestrator);
  a.end(worker);
  allow(lead, "projects_update", { projectId, archived: true });
  deny(lead, "projects_update", { projectId, archived: false, workerRoles: { build: "" } });
  deny(lead, "projects_move", { projectId: null, sessions: [orchestrator] });
  allow("mcp", "projects_update", { projectId, workerRoles: { build: "New" } });
  allow("mcp", "projects_update", { projectId, archived: false });
  allow(lead, "projects_role", { projectId, role: "check", session: other });
});

test("ending a session protects its last roles until a handover, while archiving it and waking it stay open", () => {
  const { a, projectId, worker, orchestrator, other, allow, deny, build } = team();
  a.end(worker);
  const lead = agent(orchestrator);
  allow("mcp", "agents_delete", { agentId: worker, mode: "archive" });
  for (const caller of ["mcp", agent(other)]) {
    deny(caller, "agents_delete", { agentId: worker, mode: "erase" });
    deny(caller, "projects_move", { projectId: null, sessions: [worker] });
    deny(caller, "projects_role", { ...build(null), expectedSession: null });
    for (const build of [null, ""]) deny(caller, "projects_update", { projectId, workerRoles: { check: null, build } });
  }
  allow(lead, "projects_update", { projectId, workerRoles: { build: null } });
  allow("mcp", "agents_delete", { agentId: worker, mode: "erase" });
  a.end(orchestrator);
  allow("mcp", "agents_wake", { agentId: orchestrator });
  deny("mcp", "projects_update", { projectId, archived: true });
  deny(agent(other), "agents_delete", { agentId: orchestrator, mode: "erase" });
  a.must({ type: "restart", session: orchestrator });
  const successor = a.state.projects.get(projectId).orchestrator.session;
  assert.equal(a.state.sessions.get(successor).resumedFrom, orchestrator);
});

test("a project without protected roles, plain text changes and deletion of a worker remain open", () => {
  const { a, other, projectId, allow } = team();
  allow("mcp", "projects_update", { projectId, orchestratorInstructions: "Lead", workerRoles: { build: "Build again", check: "" } });
  allow("mcp", "agents_delete", { agentId: other, mode: "erase" });
  allow("mcp", "projects_update", { projectId: a.project("Empty"), archived: true });
});

test("a failed delete does not open the way to giving a role to a worker that a token is still erasing", () => {
  const { a, other, project, build } = team();
  a.caller = "mcp";
  assert.ok(a.run("agents_delete", { agentId: other, mode: "archive" }));
  const [archive] = a.sent("host_command");
  assert.ok(a.run("agents_delete", { agentId: other, mode: "erase" }));
  const [erase] = a.sent("host_command");
  a.must({ type: "host_result", request: archive.request, session: other, result: { type: "failed", reason: "busy" } });
  a.caller = "viewer";
  assert.equal(a.run("projects_role", build(other)), false, "gave a role while an earlier erase could still wipe it");
  assert.equal(a.refused, "session_ended");
  a.must({ type: "host_result", request: erase.request, session: other, result: { type: "failed", reason: "busy" } });
  assert.ok(a.run("projects_role", build(other)));
  a.end(other);
  assert.equal(project().lastHolders.build, other);
});

for (const mode of ["archive", "erase"]) {
  test("a failed second delete cannot give a closing holder its say back after successful " + mode, () => {
    const { a, worker, build, deny, project } = team();
    assert.ok(a.run("agents_delete", { agentId: worker, mode }));
    const [first] = a.sent("host_command");
    assert.ok(a.run("agents_delete", { agentId: worker, mode: "archive" }));
    const [second] = a.sent("host_command");
    a.must({ type: "host_result", request: first.request, session: worker, result: { type: "ok" } });
    a.must({ type: "host_result", request: second.request, session: worker, result: { type: "failed", reason: "busy" } });
    deny(agent(worker), "projects_role", build(null));
    a.end(worker);
    assert.equal(project().lastHolders?.build, mode === "archive" ? worker : undefined);
    assert.equal(a.state.pendingHostCommands.size, 0);
  });
}
