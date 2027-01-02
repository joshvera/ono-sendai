import assert from "node:assert/strict";
import { test } from "node:test";
import { rolePreflight } from "#otp/role-preflight";
import { Account } from "./helpers.mjs";

const definition = { role: "review", text: "Review the patch." };
const sized = (role, size) => {
  const room = size - (JSON.stringify("\n\nFor the " + role + " role only:\n").length - 2);
  return '"'.repeat(Math.floor(room / 2)) + "x".repeat(room % 2);
};

test("candidate sizing includes escaped quotes, separators and the heading even with a local definition", () => {
  const a = Account.team();
  a.command({ name: "projects_update", args: { projectId: a.projectId, workerRoles: { review: "Local" } } });
  for (const size of [2999, 3000, 3001]) {
    const result = rolePreflight(a.state, { role: "review", text: sized("review", size) });
    assert.deepEqual(result.candidate, { role: "review", size, excess: size === 3001 ? 1 : 0 });
    assert.deepEqual(result.activation, []);
  }
});

test("count the project name, shared text and each reader's own instructions independently", () => {
  const a = Account.team();
  const projectId = a.projectId;
  const shared = 'A "quote"';
  const own = (reader, target) => {
    const instructions = shared + "\n\nFor this project's " + reader + " only:\n";
    return "x".repeat(target - JSON.stringify({ name: "Ono", instructions }).length);
  };
  const measure = (workers, boss) => {
    a.command({ name: "projects_update", args: { projectId, instructions: shared,
      workerInstructions: own("workers", workers), orchestratorInstructions: own("orchestrator", boss) } });
    return rolePreflight(a.state, definition).activation;
  };
  assert.deepEqual(measure(6000, 6000), []);
  assert.deepEqual(measure(6001, 6002), [
    "Ono (" + projectId + "), worker exceeds 6000 by 1",
    "Ono (" + projectId + "), orchestrator exceeds 6000 by 2",
  ]);
});

test("prospective work joins the holder bundle once, with local precedence on activation and return", () => {
  const a = Account.team();
  const { projectId, worker } = a;
  const candidate = { role: "review", text: sized("review", 1600) };
  const sessions = new Map(a.state.sessions).set(worker, { ...a.state.sessions.get(worker), worksAs: "review" });
  const inspect = (archived, local, bindings) => {
    const project = { ...a.state.projects.get(projectId), archived, roleBindings: bindings,
      workerRoles: { write: sized("write", 1401), ...local } };
    const state = { ...a.state, sessions, projects: new Map([[projectId, project]]) };
    const before = structuredClone(state);
    const report = rolePreflight(state, candidate);
    assert.deepEqual(state, before);
    return archived ? report.returns[0].problems : report.activation;
  };
  for (const archived of [false, true]) {
    assert.deepEqual(inspect(archived, {}, { write: worker }),
      ["Ono (" + projectId + "), session " + worker + " exceeds 3000 by 1"]);
    assert.deepEqual(inspect(archived, { review: "Short local" }, { write: worker }), []);
    assert.deepEqual(inspect(archived, {}, { review: worker }), []);
  }
});

test("an empty map is active and a populated map keeps its actual definition for return", () => {
  const a = Account.team();
  const { projectId, orchestrator } = a;
  const active = a.project("Active");
  const projects = new Map(a.state.projects);
  projects.set(active, { ...projects.get(active), instructions: "x".repeat(6100) });
  projects.set(projectId, { ...projects.get(projectId), archived: true, roleBindings: { review: orchestrator } });
  const check = roles => rolePreflight({ ...a.state, projects, roles }, definition);
  assert.equal(check(new Map()).activation, null);
  const result = check(new Map([["review", { text: sized("review", 1601) }]]));
  assert.equal(result.activation, null);
  assert.deepEqual(result.returns, [{ projectId, name: "Ono", problems: [
    "Ono (" + projectId + "), session " + orchestrator + " exceeds 3000 by 1",
  ] }]);
});

test("a vacant lead still needs an account definition and room for its list and contract", () => {
  const a = Account.team();
  const team = { orchestrator: "review", leads: { review: { vacantSince: 1, toldVacant: false } } };
  const project = { ...a.state.projects.get(a.projectId), orchestrator: "vacant", team };
  const state = { ...a.state, projects: new Map([[project.id, project]]) };
  assert.deepEqual(rolePreflight(state, definition).activation, []);
  assert.deepEqual(rolePreflight(state, { role: "other", text: "Other" }).activation, ["Ono needs account role review"]);
  const tooLong = { role: "review", text: sized("review", 1600) };
  assert.match(rolePreflight(state, tooLong).activation[0], /lead review exceeds 3000 by [1-9]/);
});
