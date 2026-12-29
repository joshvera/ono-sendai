// Project-defined worker roles with durable instructions (issue #100).
import { prepare } from "#drive/world";
import assert from "node:assert/strict";
import { test } from "node:test";
import { transition } from "#otp/transition";
import { restartable, restored } from "../src/restart.ts";
import { Account } from "./helpers.mjs";

function refuses(account, input, error) {
  const before = structuredClone(account.state);
  const result = transition(account.state, prepare(input), { now: 1e6, inputId: "refused", mailboxLimit: 50 });
  assert.deepEqual(result, { ok: false, error });
  assert.deepEqual(account.state, before);
}
const command = (name, args) => ({ type: "command", command: { name, args } });

const SHARED = "Keep builds green.";
const LEAD = "Merge what is green.";
const CREW = "Push to a branch.";
const DIRECTOR = "Run the show.";
const CRITIC = "Find real bugs.";
const forOrchestrator = `${SHARED}\n\nFor this project's orchestrator only:\n${LEAD}`;
const forWorkers = `${SHARED}\n\nFor this project's workers only:\n${CREW}`;
const forDirector = `${forWorkers}\n\nFor the director role only:\n${DIRECTOR}`;
const forCritic = `${forWorkers}\n\nFor the critic role only:\n${CRITIC}`;

function teamWithRoles() {
  const account = Account.team();
  const w2 = account.open(account.projectId);
  account.run("projects_update", {
    projectId: account.projectId,
    instructions: SHARED,
    orchestratorInstructions: LEAD,
    workerInstructions: CREW,
    workerRoles: { director: DIRECTOR, critic: CRITIC },
  });
  const told = id => account.state.sessions.get(id).assignment;
  const proj = () => account.state.projects.get(account.projectId);
  const newestSession = () => [...account.state.sessions.keys()].at(-1);
  return Object.assign(account, { w2, told, proj, newestSession });
}
const sentTo = account => account.sent("assign").map(({ session }) => session);

test("bound worker gets shared + worker + role text; unassigned worker and orchestrator do not", () => {
  const account = teamWithRoles();
  const { projectId, orchestrator, worker, w2, told } = account;
  assert.equal(told(orchestrator).instructions, forOrchestrator);
  assert.equal(told(worker).instructions, forWorkers);
  assert.equal(told(w2).instructions, forWorkers);

  account.run("projects_role", { projectId, role: "director", session: worker });
  assert.equal(told(worker).instructions, forDirector);
  assert.equal(told(w2).instructions, forWorkers);
  assert.equal(told(orchestrator).instructions, forOrchestrator);
  assert.deepEqual(sentTo(account), [worker]);

  // Updating director only notifies director.
  account.run("projects_update", { projectId, workerRoles: { director: "Lead carefully." } });
  assert.equal(told(worker).instructions, `${forWorkers}\n\nFor the director role only:\nLead carefully.`);
  assert.deepEqual(sentTo(account), [worker]);
});

test("atomic transfer updates both holders once, self-reassign is a no-op, and expectedSession guards CAS", () => {
  const account = teamWithRoles();
  const { projectId, worker, w2, told, proj } = account;
  account.run("projects_role", { projectId, role: "director", session: worker });

  // Self-reassign is a no-op.
  const revBefore = told(worker).revision;
  account.run("projects_role", { projectId, role: "director", session: worker });
  assert.equal(told(worker).revision, revBefore);
  assert.deepEqual(sentTo(account), []);

  // Wrong expectedSession refuses on both assign and unassign.
  refuses(account, command("projects_role", { projectId, role: "director", session: w2, expectedSession: w2 }), {
    code: "invalid_argument", field: "expectedSession",
    reason: `Role "director" is bound to ${worker}, not ${w2}.`,
  });
  refuses(account, command("projects_role", { projectId, role: "director", session: null, expectedSession: w2 }), {
    code: "invalid_argument", field: "expectedSession",
    reason: `Role "director" is bound to ${worker}, not ${w2}.`,
  });

  // Valid expectedSession transfers atomically in one step.
  account.run("projects_role", { projectId, role: "director", session: w2, expectedSession: worker });
  assert.equal(proj().roleBindings.director, w2);
  assert.equal(told(w2).instructions, forDirector);
  assert.equal(told(worker).instructions, forWorkers);
  assert.deepEqual(sentTo(account), [w2, worker]);

  // Unassign with matching expectedSession.
  account.run("projects_role", { projectId, role: "director", session: null, expectedSession: w2 });
  assert.equal(proj().roleBindings, undefined);
  assert.equal(told(w2).instructions, forWorkers);
});

test("validates role slugs, reserved names, duplicate bindings, stale/foreign/orchestrator targets, delete-while-bound, and size limit", () => {
  const account = teamWithRoles();
  const { projectId, orchestrator, worker, w2 } = account;
  const other = account.project("Other");
  const outsider = account.open(other);

  for (const bad of ["orchestrator", "worker", "Director", "1role", "a b", ""]) {
    const res = account.send(command("projects_update", { projectId, workerRoles: { [bad]: "x" } }));
    assert.equal(res, false, `expected ${bad} to be rejected`);
    assert.equal(account.refused, "invalid_argument");
  }

  // Stale revision takes precedence over invalid workerRoles on both create and update.
  refuses(account, command("projects_create", { name: "Stale", revision: 0, workerRoles: { BadRole: "x" } }), {
    code: "revision_conflict", current: account.state.revision,
  });
  refuses(account, command("projects_update", { projectId, revision: 0, workerRoles: { BadRole: "x" } }), {
    code: "revision_conflict", current: account.state.revision,
  });

  // Cannot bind orchestrator or foreign session.
  refuses(account, command("projects_role", { projectId, role: "director", session: orchestrator }), {
    code: "orchestrator_protected", session: orchestrator,
  });
  refuses(account, command("projects_role", { projectId, role: "director", session: outsider }), {
    code: "not_a_member",
  });

  // Bind worker to director; cannot bind same worker to critic or delete director while bound.
  account.run("projects_role", { projectId, role: "director", session: worker });
  refuses(account, command("projects_role", { projectId, role: "critic", session: worker }), {
    code: "invalid_argument", field: "session",
    reason: `Session ${worker} already holds role "director". Unassign or transfer it first.`,
  });
  refuses(account, command("projects_update", { projectId, workerRoles: { director: null } }), {
    code: "invalid_argument", field: "workerRoles",
    reason: `Role "director" is bound to session ${worker}. Unassign it with projects_role before deleting.`,
  });

  // Cannot bind an ended session.
  account.end(w2);
  refuses(account, command("projects_role", { projectId, role: "critic", session: w2 }), {
    code: "session_ended", session: w2,
  });

  // Size limit checked on role edit, shared/worker edit pushing role over limit, and combined edit.
  const room = 8_000 - JSON.stringify({ name: "Ono", instructions: `${forWorkers}\n\nFor the critic role only:\n` }).length;
  assert.equal(account.send(command("projects_update", { projectId, workerRoles: { critic: "x".repeat(room + 1) } })), false);
  assert.equal(account.refused, "invalid_argument");
  account.run("projects_update", { projectId, workerRoles: { critic: "x".repeat(room) } });
  assert.equal(account.send(command("projects_update", { projectId, instructions: `${SHARED}!` })), false);
  assert.equal(account.refused, "invalid_argument");
  assert.equal(account.send(command("projects_update", { projectId, workerInstructions: `${CREW}!`, workerRoles: { director: "New." } })), false);
  assert.equal(account.refused, "invalid_argument");
  // State untouched after atomic refusal.
  assert.equal(account.proj().workerRoles.director, DIRECTOR);
});

test("rename and host reconnect preserve binding and text; promote and move (live or ended) vacate custom role", () => {
  const account = teamWithRoles();
  const { projectId, worker, w2, told, proj } = account;
  account.run("projects_role", { projectId, role: "director", session: worker });

  // Rename preserves binding and does not re-send assignment.
  account.run("agents_update", { agentId: worker, name: "New Name" });
  assert.equal(proj().roleBindings.director, worker);
  assert.equal(told(worker).instructions, forDirector);
  assert.deepEqual(sentTo(account), []);

  // Reconnect re-sends composed assignment.
  account.must({ type: "connection", host: { id: "h", online: false } });
  account.must({ type: "connection", host: { id: "h", online: true } });
  const resent = account.sent("assign").find(({ session }) => session === worker);
  assert.equal(resent?.assignment.instructions, forDirector);

  // Promote vacates custom role so orchestrator never gets custom worker text.
  account.run("projects_orchestrate", { projectId, session: worker });
  assert.equal(proj().roleBindings, undefined);
  assert.equal(told(worker).instructions, forOrchestrator);

  // Move out (live) vacates custom role.
  account.run("projects_role", { projectId, role: "critic", session: w2 });
  account.run("projects_move", { sessions: [w2], projectId: null });
  assert.equal(proj().roleBindings, undefined);
  assert.equal(told(w2).instructions, "");

  // Move out (ended) also vacates custom role without emitting assign.
  account.run("projects_move", { sessions: [w2], projectId });
  account.run("projects_role", { projectId, role: "critic", session: w2 });
  account.end(w2);
  account.run("projects_move", { sessions: [w2], projectId: null });
  assert.equal(proj().roleBindings, undefined);
  assert.deepEqual(sentTo(account), []);
});

test("plain wake leaves stale binding on old ID while erase drops only the erased ID; restart transfers atomically", () => {
  // Plain wake + distinct old/live IDs + erase(old) vs erase(new).
  const a1 = teamWithRoles();
  a1.run("projects_role", { projectId: a1.projectId, role: "director", session: a1.worker });
  a1.end(a1.worker);
  a1.run("agents_wake", { agentId: a1.worker });
  const s1 = a1.worker;
  const s2 = a1.newestSession();
  assert.notEqual(s1, s2);
  assert.equal(a1.told(s2).instructions, forWorkers);
  assert.equal(a1.proj().roleBindings.director, s1);

  // expectedSession: s2 does not match stale s1.
  refuses(a1, command("projects_role", { projectId: a1.projectId, role: "director", session: null, expectedSession: s2 }), {
    code: "invalid_argument", field: "expectedSession",
    reason: `Role "director" is bound to ${s1}, not ${s2}.`,
  });

  // Erasing ended s2 must not drop s1's binding.
  a1.run("projects_role", { projectId: a1.projectId, role: "critic", session: s2 });
  a1.end(s2);
  a1.run("agents_delete", { agentId: s2, mode: "erase" });
  assert.deepEqual(a1.proj().roleBindings, { director: s1 });

  // Erasing s1 drops director.
  a1.run("agents_delete", { agentId: s1, mode: "erase" });
  assert.equal(a1.proj().roleBindings, undefined);

  // Restart transfers binding atomically in a single assign ahead of host_command.
  const a2 = teamWithRoles();
  a2.run("projects_role", { projectId: a2.projectId, role: "director", session: a2.worker });
  assert.equal(restartable(a2.state, a2.worker).role, "same");
  assert.equal(restartable(a2.state, a2.worker).error, null);
  a2.end(a2.worker);
  a2.must({ type: "restart", session: a2.worker });
  const successor = a2.newestSession();
  assert.equal(a2.proj().roleBindings.director, successor);
  assert.equal(a2.told(successor).instructions, forDirector);
  assert.equal(restored(a2.state, a2.worker).role, "new");
  const forSuccessor = a2.effects.filter(e => (e.session ?? e.delivery?.session) === successor);
  assert.deepEqual(forSuccessor.map(e => e.type), ["assign", "host_command"]);

  // Restart when successor already exists reuses it without opening a second tab.
  const a3 = teamWithRoles();
  a3.run("projects_role", { projectId: a3.projectId, role: "director", session: a3.worker });
  a3.end(a3.worker);
  a3.run("agents_wake", { agentId: a3.worker });
  const woken = a3.newestSession();
  assert.equal(a3.told(woken).instructions, forWorkers);
  a3.must({ type: "restart", session: a3.worker });
  assert.equal(a3.newestSession(), woken);
  assert.equal(a3.proj().roleBindings.director, woken);
  assert.equal(a3.told(woken).instructions, forDirector);
  assert.equal(a3.effects.some(e => e.type === "host_command"), false);
});

test("existing projects with no custom roles stay clean", () => {
  const account = Account.team();
  const project = account.state.projects.get(account.projectId);
  assert.equal("workerRoles" in project, false);
  assert.equal("roleBindings" in project, false);
  assert.equal(account.state.sessions.get(account.worker).assignment.instructions, "");
});
