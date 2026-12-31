import assert from "node:assert/strict";
import { test } from "node:test";
import { Account } from "./helpers.mjs";

for (const field of ["parkWhenDone", "parkAfterMinutes"]) {
  test(`${field} cannot be set before rollout, even by a raw command`, () => {
    const a = Account.team();
    const setting = { [field]: field === "parkWhenDone" ? true : 5 };
    const before = a.state;
    assert.equal(a.run("projects_create", { name: "team", ...setting }), false);
    assert.equal(a.run("projects_update", { projectId: a.projectId, ...setting }), false);
    assert.equal(a.state, before);
  });
}

test("a stored setting alone cannot enable parking", () => {
  const a = Account.team();
  a.online("h", ["park"]);
  const project = { ...a.state.projects.get(a.projectId), parkWhenDone: true };
  const done = { turn: "t", prompted: true, read: true, sequence: 0, through: 0 };
  const worker = { ...a.state.sessions.get(a.worker), ready: true, lastTurn: 0, done, report: { turn: "t", state: "done", summary: "done", at: 1 } };
  a.state = { ...a.state, projects: new Map([[project.id, project]]), sessions: new Map(a.state.sessions).set(a.worker, worker) };
  a.must({ type: "alarm" });
  assert.equal(a.state.sessions.get(a.worker).parkAt, undefined);
});
