// Who holds a role of a project (RFD 0018, sections 1 to 3). The drives in specs/custom-worker-roles.spock go through the steps in any order.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ASSIGNMENT_LIMIT } from "#otp/assignment";
import { project as projectOf, projects as projectsOf } from "ono-otp/queries";
import { upgrade } from "ono-otp/upgrade";
import { restartable, restored } from "../src/restart.ts";
import { Account, completed } from "./helpers.mjs";

/** boss, one and two, and the roles `eng` and `ops`. */
function team(texts = {}) {
  const a = Account.team();
  const { projectId, orchestrator: boss, worker: one } = a;
  const two = a.open(projectId);
  a.run("projects_update", { projectId, workerRoles: { eng: "Eng.", ops: "Ops." }, ...texts });
  assert.equal(a.refused, null);
  const stored = () => a.state.projects.get(projectId);
  const session = id => a.state.sessions.get(id);
  return Object.assign(a, {
    boss, one, two, stored, session,
    role: (role, session, more = {}) => a.run("projects_role", { projectId, role, session, ...more }),
    update: fields => a.run("projects_update", { projectId, ...fields }),
    lead: session => a.run("projects_orchestrate", { projectId, session }),
    restart: id => a.send({ type: "restart", session: id }),
    remove: (agentId, mode = "archive") => a.run("agents_delete", { agentId, mode }),
    shown: () => projectOf(a.state, { projectId }).value.project,
    told: id => session(id).assignment,
    /** The names of the roles in what it was told last. */
    roles: id => {
      const { role, instructions } = session(id).assignment;
      return [...role === "orchestrator" ? ["orchestrator"] : [], ...[...instructions.matchAll(/^For the (\S+) role only:$/gm)].map(([, name]) => name)];
    },
    why: () => a.error.reason,
    last: () => stored().lastHolders,
    opened: () => a.sent("host_command")[0],
  });
}
const failed = (a, { request, session }) => a.must({ type: "host_result", request, session, result: { type: "failed", reason: "no" } });
/** The most that a text of this project can have beside what is told already. */
const long = length => "x".repeat(length);

// ─── Roles compose ───────────────────────────────────────────────────────────

test("a session is told the shared text, that of its kind, and that of each custom role by name", () => {
  const a = team({ instructions: "All.", orchestratorInstructions: "Lead.", workerInstructions: "Work." });
  a.role("ops", a.one);
  a.role("eng", a.one);
  const custom = "For the eng role only:\nEng.\n\nFor the ops role only:\nOps.";
  assert.equal(a.told(a.one).instructions, `All.\n\nFor this project's workers only:\nWork.\n\n${custom}`);
  a.lead(a.one);
  assert.equal(a.told(a.one).instructions, `All.\n\nFor this project's orchestrator only:\nLead.\n\n${custom}`);
  assert.equal(a.told(a.one).role, "orchestrator");
});

test("whoever hands over one role keeps the others, and only who gets or loses one is told", () => {
  const a = team();
  a.role("eng", a.boss);
  a.role("ops", a.boss);
  a.lead(a.one);
  assert.deepEqual([a.roles(a.boss), a.roles(a.one)], [["eng", "ops"], ["orchestrator"]]);
  a.role("eng", a.one, { expectedSession: a.boss });
  assert.deepEqual([a.roles(a.boss), a.roles(a.one)], [["ops"], ["orchestrator", "eng"]]);
  assert.deepEqual(a.sent("assign").map(({ session }) => session).sort(), [a.boss, a.one].sort());
  a.role("ops", null);
  assert.deepEqual(a.sent("assign").map(({ session }) => session), [a.boss]);
  assert.deepEqual([a.roles(a.boss), a.stored().roleBindings], [[], { eng: a.one }]);
});

// ─── Lost ────────────────────────────────────────────────────────────────────

test("a session that has ended holds nothing, and the revision says so", () => {
  const a = team();
  a.role("eng", a.one);
  const { revision } = a.state;
  a.end(a.one);
  assert.equal(a.shown().roleBindings, undefined);
  assert.equal(a.state.revision, revision + 1);
  assert.deepEqual(a.last(), { eng: a.one });
  assert.equal("lastHolders" in a.shown(), false);
  for (const { project } of projectsOf(a.state, {}).projects) assert.equal("lastHolders" in project, false);
});

test("a move takes all of its roles, held or last, and they do not come back with it", () => {
  const a = team();
  a.role("eng", a.one);
  a.role("ops", a.one);
  const move = projectId => a.run("projects_move", { sessions: [a.one], projectId });
  move(null);
  assert.deepEqual([a.stored().roleBindings, a.last()], [undefined, undefined]);
  move(a.projectId);
  assert.deepEqual(a.roles(a.one), []);
  a.role("eng", a.one);
  a.end(a.one);
  move(null);
  assert.equal(a.last(), undefined);
});

test("a last holder keeps no role from being deleted, and a new role of that name knows nothing of it", () => {
  const a = team();
  a.role("eng", a.one);
  a.end(a.one);
  assert.equal(a.update({ workerRoles: { eng: null } }), true);
  a.update({ workerRoles: { eng: "Other." } });
  a.restart(a.one);
  assert.deepEqual(a.roles(restored(a.state, a.one).successor), []);
});

// ─── Suspended ───────────────────────────────────────────────────────────────

test("a session that is being deleted holds nothing, and has its roles again if that fails", () => {
  const a = team();
  a.role("eng", a.one);
  a.remove(a.one);
  const command = a.opened();
  assert.deepEqual([a.shown().roleBindings, a.roles(a.one)], [undefined, []]);
  assert.equal(a.update({ workerRoles: { eng: null } }), false);
  assert.match(a.why(), /only suspended while session \S+ is being deleted/);
  assert.equal(a.role("eng", a.two, { expectedSession: a.one }), false);
  assert.match(a.why(), /bound to no session, not \S+\. It is suspended while session \S+ is being deleted/);
  failed(a, command);
  assert.deepEqual([a.shown().roleBindings, a.roles(a.one)], [{ eng: a.one }, ["eng"]]);
});

test("a role that somebody else was given meanwhile does not come back", () => {
  const a = team();
  a.role("eng", a.one);
  a.remove(a.one);
  const command = a.opened();
  a.role("eng", a.two, { expectedSession: null });
  failed(a, command);
  assert.deepEqual([a.roles(a.one), a.roles(a.two)], [[], ["eng"]]);
});

test("a role taken away while it is suspended stays away", () => {
  const a = team();
  a.role("eng", a.one);
  a.remove(a.one);
  const command = a.opened();
  a.role("eng", null, { expectedSession: null });
  failed(a, command);
  assert.deepEqual([a.stored().roleBindings, a.roles(a.one)], [undefined, []]);
});

test("one that ends while it is deleted or its project is archived is the last holder", () => {
  const a = team();
  a.role("eng", a.one);
  a.role("ops", a.two);
  a.remove(a.one);
  a.end(a.one);
  a.update({ archived: true });
  a.end(a.two);
  a.end(a.boss);
  assert.deepEqual(a.last(), { orchestrator: a.boss, eng: a.one, ops: a.two });
  assert.deepEqual([a.stored().orchestrator, a.stored().roleBindings], ["vacant", undefined]);
  // Its assignment says `worker` by then, and the restart does not go by that.
  a.update({ archived: false });
  a.restart(a.boss);
  assert.deepEqual([restored(a.state, a.boss).role, a.shown().orchestrator], ["new", { session: restored(a.state, a.boss).successor }]);
});

test("in an archived project nobody holds a role, everybody is told so, and all of it comes back", () => {
  const a = team();
  a.role("eng", a.one);
  a.update({ archived: true });
  assert.deepEqual([a.shown().orchestrator, a.shown().roleBindings], ["vacant", undefined]);
  // Neither has a text of its own that would have changed.
  assert.deepEqual([a.told(a.boss).role, a.roles(a.one)], ["worker", []]);
  assert.match(restartable(a.state, a.boss).error, /archived/);
  assert.equal(a.lead(a.one), false);
  assert.equal(a.refused, "archived");
  a.update({ archived: false });
  assert.deepEqual([a.shown().orchestrator, a.shown().roleBindings], [{ session: a.boss }, { eng: a.one }]);
  assert.deepEqual([a.told(a.boss).role, a.roles(a.one)], ["orchestrator", ["eng"]]);
});

test("the orchestrator of an archived project cannot be deleted, and the answer says why", () => {
  const a = team();
  a.update({ archived: true });
  assert.equal(a.remove(a.boss), false);
  assert.deepEqual(a.error, { code: "orchestrator_protected", session: a.boss, suspended: true });
  a.update({ archived: false });
  assert.equal(a.remove(a.boss), false);
  assert.deepEqual(a.error, { code: "orchestrator_protected", session: a.boss });
});

// ─── The mail of a suspended role ────────────────────────────────────────────

test("the role's mail waits while the project is archived, and is sent when that comes back", () => {
  const a = team();
  a.ready(a.boss);
  a.update({ archived: true });
  a.tell(a.one, { type: "blocked", on: "permission", record: null });
  assert.deepEqual([a.sent("deliver"), a.state.mailbox.length], [[], 1]);
  a.update({ archived: false });
  assert.match(a.delivery().text, /blocked/);
  assert.equal(a.delivery().key.session, a.boss);
});

test("what is about the holder itself is dropped when it has the role again", () => {
  const a = team();
  // It was a worker once, so the role supervises it.
  a.lead(a.one);
  a.lead(a.boss);
  a.ready(a.boss);
  a.update({ archived: true });
  a.tell(a.boss, { type: "blocked", on: "permission", record: null });
  a.tell(a.one, { type: "blocked", on: "permission", record: null });
  assert.equal(a.state.mailbox.length, 2);
  a.update({ archived: false });
  assert.deepEqual(a.state.mailbox.map(({ source }) => source.worker), [a.one]);
});

test("a prompt that a person has to decide about is not sent again because its project was archived", () => {
  const a = team();
  a.ready(a.boss);
  a.prompt(a.boss, "go");
  const { key } = a.delivery();
  a.must({ type: "unresolved", key });
  a.update({ archived: true });
  a.end(a.two);
  assert.deepEqual([a.state.unresolved.length, a.state.mailbox.length], [1, 0]);
  a.update({ archived: false });
  assert.deepEqual([a.state.unresolved.length, a.given], [1, ["go"]]);
  a.must({ type: "settle", settle: { ...key, action: "read" } });
  assert.deepEqual(a.state.unresolved, []);
});

test("a prompt that is on its way when the project is archived counts once it is taken, and is asked about again only after that", () => {
  const a = team();
  a.ready(a.boss);
  a.prompt(a.boss, "go");
  const { key } = a.delivery();
  a.update({ archived: true });
  a.offline();
  a.online();
  assert.deepEqual(a.sent("deliver"), []);
  a.update({ archived: false });
  assert.deepEqual(a.delivery().key, key);
  a.update({ archived: true });
  a.answer(key, { type: "delivered" });
  assert.equal([...a.state.submissions.values()][0].status, "delivered");
  a.update({ archived: false });
  assert.deepEqual([a.sent("deliver"), a.state.mailbox], [[], []]);
});

test("a prompt to the orchestrator of an archived project is for that session, and reaches it", () => {
  const a = team();
  a.ready(a.boss);
  a.update({ archived: true });
  a.prompt(a.boss, "by name");
  assert.equal(a.delivery().text, "by name");
});

// ─── Length ──────────────────────────────────────────────────────────────────

test("a role that would be too long beside the others is refused, for the orchestrator's and a custom one", () => {
  const a = team({ workerRoles: { eng: long(4_000), ops: long(4_000) } });
  a.role("eng", a.one);
  const before = a.state;
  assert.equal(a.role("ops", a.one), false);
  assert.match(a.why(), /has the role "eng"\. With "ops" as well/);
  a.update({ orchestratorInstructions: long(4_000) });
  assert.equal(a.lead(a.one), false);
  assert.match(a.why(), /has the role "eng"\. With "orchestrator" as well/);
  assert.equal(a.state.projects.get(a.projectId).roleBindings, before.projects.get(a.projectId).roleBindings);
});

test("a handover is refused if the former orchestrator could not be told what is for workers beside its custom roles", () => {
  const a = team({ workerInstructions: long(3_000), workerRoles: { eng: long(3_000), ops: long(3_000) } });
  a.role("eng", a.boss);
  a.role("ops", a.boss);
  assert.equal(a.lead(a.one), false);
  assert.match(a.why(), new RegExp(`${a.boss} would become a worker with the roles "eng", "ops"`));
  assert.deepEqual(a.shown().orchestrator, { session: a.boss });
  // In the order that the RFD gives, it works.
  a.role("eng", a.one);
  assert.equal(a.lead(a.one), true);
  assert.deepEqual([a.roles(a.boss), a.roles(a.one)], [["ops"], ["orchestrator", "eng"]]);
});

test("the end of the former orchestrator's session makes way too", () => {
  const a = team({ workerInstructions: long(3_000), workerRoles: { eng: long(3_000), ops: long(3_000) } });
  a.role("eng", a.boss);
  a.role("ops", a.boss);
  a.end(a.boss);
  assert.equal(a.lead(a.one), true);
});

for (const [how, suspend] of [
  ["held", () => {}],
  ["suspended with its session", a => a.remove(a.one)],
]) {
  test(`a text cannot grow over what one session with two roles can be told, ${how}`, () => {
    const a = team();
    a.role("eng", a.one);
    a.role("ops", a.one);
    a.update({ workerRoles: { eng: long(4_000) } });
    suspend(a);
    assert.equal(a.update({ workerRoles: { ops: long(4_000) } }), false);
    assert.match(a.why(), new RegExp(`${a.one} has the roles "eng", "ops"${how === "held" ? "," : " \\(suspended while"}`));
    assert.equal(a.update({ name: long(4_000) }), false);
    a.role("eng", null);
    assert.equal(a.update({ workerRoles: { ops: long(4_000) } }), true);
  });
}

test("a text cannot grow over what a session has in an archived project", () => {
  const a = team();
  a.role("eng", a.boss);
  a.update({ archived: true });
  a.update({ orchestratorInstructions: long(4_000) });
  assert.equal(a.update({ workerRoles: { eng: long(4_000) } }), false);
  assert.match(a.why(), /suspended while the project is archived/);
});

test("nobody is ever told more than the limit, also with what escaping adds", () => {
  const a = team({ workerRoles: { eng: '"'.repeat(1_950), ops: '"'.repeat(1_950) } });
  a.role("eng", a.one);
  a.role("ops", a.one);
  const { projectName: name, instructions } = a.told(a.one);
  assert.ok(JSON.stringify({ name, instructions }).length <= ASSIGNMENT_LIMIT);
  assert.equal(a.update({ workerRoles: { ops: '"'.repeat(2_100) } }), false);
});

// ─── Restart ─────────────────────────────────────────────────────────────────

test("a restart gives back each role that nobody has had since, and leaves the others", () => {
  const a = team();
  a.role("eng", a.boss);
  a.role("ops", a.boss);
  a.end(a.boss);
  a.role("ops", a.one);
  a.restart(a.boss);
  const { successor, role, error, roles } = restored(a.state, a.boss);
  assert.deepEqual([role, error], ["new", null]);
  assert.deepEqual(roles, [
    { role: "orchestrator", holder: "new", waits: false },
    { role: "eng", holder: "new", waits: false },
    { role: "ops", holder: "other", waits: false },
  ]);
  assert.deepEqual([a.roles(successor), a.roles(a.one)], [["orchestrator", "eng"], ["ops"]]);
  assert.equal(a.last(), undefined);
  // One assignment has all of it.
  assert.equal(a.sent("assign").filter(({ session }) => session === successor).length, 1);
});

test("a role that somebody had since and lost is not given back, and the answer says that it is vacant", () => {
  const a = team();
  a.end(a.boss);
  a.lead(a.one);
  a.end(a.one);
  a.restart(a.boss);
  const { role, error, successor } = restored(a.state, a.boss);
  assert.equal(role, "vacant");
  assert.match(error, /somebody had it since/);
  assert.equal(a.told(successor).role, "worker");
  assert.deepEqual(a.last(), { orchestrator: a.one });
});

test("a removal of a vacant role keeps a restart from giving it back", () => {
  const a = team();
  a.role("eng", a.one);
  a.end(a.one);
  const { revision } = a.state;
  a.role("eng", null);
  assert.deepEqual([a.last(), a.state.revision], [undefined, revision + 1]);
  a.restart(a.one);
  assert.deepEqual(a.roles(restored(a.state, a.one).successor), []);
});

test("in an archived project the conversation is opened without its roles, and asked again later it gets them", () => {
  const a = team();
  a.role("eng", a.boss);
  a.end(a.boss);
  a.update({ archived: true });
  assert.equal(a.restart(a.boss), true);
  const { successor, role, error } = restored(a.state, a.boss);
  assert.deepEqual([role, a.roles(successor)], ["vacant", []]);
  assert.match(error, /archived/);
  a.update({ archived: false });
  assert.match(restored(a.state, a.boss).error, /still the last holder of "orchestrator", "eng"/);
  a.restart(a.boss);
  assert.deepEqual([restored(a.state, a.boss).error, a.roles(successor)], [null, ["orchestrator", "eng"]]);
});

test("a new tab that never opens leaves every role with its last holder, and the next restart gives them back", () => {
  const a = team();
  a.role("eng", a.boss);
  a.end(a.boss);
  a.restart(a.boss);
  failed(a, a.opened());
  assert.deepEqual(a.last(), { orchestrator: a.boss, eng: a.boss });
  a.restart(a.boss);
  assert.deepEqual(a.roles(restored(a.state, a.boss).successor), ["orchestrator", "eng"]);
});

test("a new tab that ends after it was open is the last holder itself", () => {
  const a = team();
  a.end(a.boss);
  a.restart(a.boss);
  const { successor } = restored(a.state, a.boss);
  a.end(successor);
  a.restart(a.boss);
  assert.equal(restored(a.state, a.boss).role, "vacant");
  a.restart(successor);
  assert.equal(restored(a.state, successor).role, "new");
});

test("a restart gives back what fits, the orchestrator's role first, and names what does not", () => {
  const a = team({ workerRoles: { eng: long(4_000), ops: "Ops." } });
  for (const role of ["eng", "ops"]) a.role(role, a.boss);
  a.end(a.boss);
  a.update({ orchestratorInstructions: long(4_000) });
  a.restart(a.boss);
  const { successor, role, error, roles } = restored(a.state, a.boss);
  assert.equal(role, "new");
  assert.match(error, /would not fit in 8000 characters with "eng" as well/);
  assert.deepEqual(a.roles(successor), ["orchestrator", "ops"]);
  assert.deepEqual(roles.filter(({ waits }) => waits), [{ role: "eng", holder: "vacant", waits: true }]);
  a.update({ workerRoles: { eng: "Short." } });
  a.restart(a.boss);
  assert.deepEqual([restored(a.state, a.boss).error, a.roles(successor)], [null, ["orchestrator", "eng", "ops"]]);
});

// ─── Upgrade and rollback ────────────────────────────────────────────────────

/** What an older ono-worker, which does not know of last holders, has stored of this project. */
const storedAs = (a, fields) => ({ ...a.state, projects: new Map(a.state.projects).set(a.projectId, { ...a.stored(), ...fields }) });

test("a custom role stored for a session that has ended goes to its last holder", () => {
  const a = team();
  a.end(a.one);
  const old = storedAs(a, { roleBindings: { eng: a.one, ops: a.two } });
  a.state = upgrade(old);
  assert.deepEqual([a.stored().roleBindings, a.last()], [{ ops: a.two }, { eng: a.one }]);
  assert.equal(a.state.revision, old.revision + 1);
  assert.equal(upgrade(a.state), a.state);
  a.restart(a.one);
  assert.deepEqual(a.roles(restored(a.state, a.one).successor), ["eng"]);
});

test("a last holder is kept only if it is still there, has ended, and nobody has the role", () => {
  const a = team();
  const gone = a.open(a.projectId);
  const away = a.open(a.project("Other"));
  for (const id of [gone, away, a.one]) a.end(id);
  a.remove(gone, "erase");
  const last = lastHolders => {
    const b = { ...a, state: upgrade(storedAs(a, { roleBindings: { ops: a.two }, lastHolders })) };
    return b.state.projects.get(a.projectId).lastHolders;
  };
  assert.deepEqual(last({ eng: a.one }), { eng: a.one });
  for (const stale of [{ eng: gone }, { eng: away }, { eng: a.two }, { ops: a.one }, { gone: a.one }, { orchestrator: a.one }]) {
    assert.equal(last(stale), undefined, JSON.stringify(stale));
  }
});

test("a custom role left with a session of another project, or none, is dropped", () => {
  const a = team();
  const away = a.open(a.project("Other"));
  const next = upgrade(storedAs(a, { roleBindings: { eng: away, ops: "nobody" } }));
  const { roleBindings, lastHolders } = next.projects.get(a.projectId);
  assert.deepEqual([roleBindings, lastHolders], [undefined, undefined]);
});

test("what an orchestrator has beside its role, and an older one did not tell, is told after the upgrade", () => {
  const a = team();
  const { revision } = a.told(a.boss);
  a.state = upgrade(storedAs(a, { roleBindings: { eng: a.boss } }));
  assert.deepEqual([a.roles(a.boss), a.told(a.boss).revision], [["orchestrator", "eng"], revision + 1]);
  // onod is told all assignments when it connects again, which every deploy makes it do.
  a.offline();
  a.online();
  assert.deepEqual(a.sent("assign").find(({ session }) => session === a.boss).assignment, a.told(a.boss));
});

test("more than fits is dropped, the orchestrator's role last, and nobody is its last holder", () => {
  const a = team({ orchestratorInstructions: long(3_000), workerRoles: { eng: long(5_000), ops: long(2_000) } });
  a.state = upgrade(storedAs(a, { roleBindings: { eng: a.boss, ops: a.boss } }));
  assert.deepEqual([a.stored().orchestrator, a.stored().roleBindings, a.last()], [{ session: a.boss }, { ops: a.boss }, undefined]);
  assert.deepEqual(a.roles(a.boss), ["orchestrator", "ops"]);
});

test("whoever was told of a role in an archived project is told by the upgrade that it is suspended", () => {
  const a = team();
  a.role("eng", a.one);
  a.state = upgrade(storedAs(a, { archived: true }));
  assert.deepEqual([a.told(a.boss).role, a.roles(a.one), a.stored().roleBindings], ["worker", [], { eng: a.one }]);
});

test("an orchestrator that ended before the upgrade is not given its role back, and the answer says why", () => {
  const a = team();
  a.end(a.boss);
  const { lastHolders: _none, ...old } = a.stored();
  a.state = upgrade({ ...a.state, projects: new Map([[a.projectId, old]]) });
  a.restart(a.boss);
  const { role, error } = restored(a.state, a.boss);
  assert.equal(role, "vacant");
  assert.match(error, /ono was updated in between/);
});

test("a plain completion that waits for a role is told to whoever is given it", () => {
  const a = team();
  a.end(a.boss);
  a.tell(a.one, completed("t"));
  a.restart(a.boss);
  const { successor } = restored(a.state, a.boss);
  a.gather();
  a.ready(successor);
  assert.equal(a.delivery().key.session, successor);
});
