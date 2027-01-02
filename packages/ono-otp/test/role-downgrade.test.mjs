import assert from "node:assert/strict";
import { test } from "node:test";
import { todayRoleIssues } from "#otp/role-downgrade";
import { Account } from "./helpers.mjs";

test("a local definition covers the address, not somebody else's work as the role", () => {
  const a = Account.team();
  const { projectId, worker, orchestrator } = a;
  a.command({ name: "projects_update", args: { projectId, workerRoles: { review: "Local" } } });
  a.command({ name: "projects_role", args: { projectId, role: "review", session: worker } });
  const sessions = new Map(a.state.sessions);
  for (const id of [worker, orchestrator]) sessions.set(id, { ...sessions.get(id), worksAs: "review" });
  const state = { ...a.state, sessions, roles: new Map([["review", { text: "Shared" }]]) };
  const before = structuredClone(state);
  assert.deepEqual(todayRoleIssues(state), {
    account: "populated", pendingResumes: [],
    projects: [{ projectId, archived: false, team: false, missingLocal: [], overLimit: [],
      workOnly: [{ role: "review", session: orchestrator }] }],
  });
  assert.deepEqual(state, before);
});

test("both base readers and vacant definitions count, even without an account map", () => {
  const a = Account.team();
  const project = a.state.projects.get(a.projectId);
  const excess = changes => todayRoleIssues({ ...a.state,
    projects: new Map([[project.id, { ...project, ...changes }]]),
  }).projects[0].overLimit;
  const long = '"'.repeat(4000);
  assert.deepEqual(excess({ workerInstructions: long }), [{ holder: null, roles: [] }]);
  assert.deepEqual(excess({ orchestratorInstructions: long }), [{ holder: null, roles: ["orchestrator"] }]);
  assert.deepEqual(excess({ workerRoles: { vacant: long } }), [{ holder: null, roles: ["vacant"] }]);
  assert.deepEqual(excess({ instructions: long }), [{ holder: null, roles: [] }, { holder: null, roles: ["orchestrator"] }]);
});

test("a suspended orchestrator gets its entire bundle, a last holder needs definitions but no live budget", () => {
  const a = Account.team();
  const { projectId, orchestrator } = a;
  const long = "x".repeat(4050);
  const project = { ...a.state.projects.get(projectId), archived: true, orchestratorInstructions: long,
    workerRoles: { review: long }, roleBindings: { review: orchestrator } };
  const issues = p => todayRoleIssues({ ...a.state, projects: new Map([[projectId, p]]) }).projects[0];
  assert.deepEqual(issues(project).overLimit, [{ holder: orchestrator, roles: ["orchestrator", "review"] }]);
  a.end(orchestrator);
  const last = { ...project, orchestrator: "vacant", roleBindings: {},
    lastHolders: { orchestrator, review: orchestrator, missing: orchestrator } };
  assert.deepEqual(issues(last).overLimit, []);
  assert.deepEqual(issues(last).missingLocal, [
    { role: "missing", holder: null, suspended: false, last: orchestrator, tasks: [] },
  ]);
});

test("a conversation opened by create blocks Today, an unrelated fresh open does not", () => {
  const a = Account.team();
  a.end(a.worker);
  a.command({ name: "agents_create", args: { idempotencyKey: "fresh", harness: "claude", workspace: "file://h/w" } });
  a.command({ name: "agents_create", args: { idempotencyKey: "linked", sessionId: a.worker } });
  const [{ session, request, host }] = a.sent("host_command");
  assert.equal(a.state.pendingHostCommands.size, 2);
  const pending = () => todayRoleIssues(a.state).pendingResumes;
  assert.deepEqual(pending(), [{ session, request, host, predecessor: a.worker }]);
  a.must({ type: "host_result", request, session: a.worker, result: { type: "ok" } });
  assert.equal(pending().length, 1);
  a.must({ type: "host_result", request, session, result: { type: "failed", reason: "refused" } });
  assert.deepEqual(pending(), []);
});

test("a parked worker reopening its own tab has no failed-open handback", () => {
  const a = Account.team();
  const worker = a.state.sessions.get(a.worker);
  a.state = { ...a.state, sessions: new Map(a.state.sessions).set(a.worker, { ...worker, compute: "parked" }) };
  a.command({ name: "agents_wake", args: { agentId: a.worker } });
  const [opening] = a.state.pendingHostCommands.values();
  assert.equal(opening.worker, a.worker);
  assert.equal(opening.resumedFrom, a.worker);
  assert.deepEqual(todayRoleIssues(a.state).pendingResumes, []);
});
