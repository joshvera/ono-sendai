// Real account transitions shared by the recovery walks and their regression tests.
import { decode, encode } from "../../ono-worker/src/store.ts";
import { upgrade } from "#otp/upgrade";
import { tabOf } from "#otp/tabs";
import { answer, change, end, features, finish, parked, pending, read, ready, say, team, worker } from "./parking-world.mjs";

export const reload = a => { a.state = upgrade(decode(encode(a.state))); };
export function reconnect(a, knows = features) {
  a.offline();
  reload(a);
  a.online("h", knows);
}

export const wake = (a, agentId = a.worker) => a.run("agents_wake", { agentId });
export const opening = a => pending(a, "agents_wake");
export const erase = (a, agentId) => a.command({ name: "agents_delete", args: { agentId, mode: "erase" } });

/** An ended worker with two tabs, its ended successor, and the worker now on the conversation. */
export function chain() {
  const a = parked();
  const first = a.worker;
  wake(a);
  answer(a, opening(a));
  ready(a);
  const alias = tabOf(worker(a));
  end(a);
  wake(a);
  const middle = a.sent("host_command")[0];
  answer(a, middle);
  end(a, "normal", middle.session);
  const create = { projectId: a.projectId, idempotencyKey: "successor", sessionId: middle.session };
  a.command({ name: "agents_create", args: create });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  finish(a);
  read(a);
  a.pass(5);
  return { a, first, alias, middle: middle.session, create };
}

/** The subscription survives under the role of the supervisor's project. */
export function transfer(a, on = ["failed"]) {
  const other = a.project("Forest");
  const reader = a.open(other);
  const lead = a.open(other);
  a.command({ name: "agents_supervise", args: { supervisor: lead, worker: a.worker, on, delivery: "steer" } });
  end(a, "normal", lead);
  return { other, reader };
}

export const group = (a, name) =>
  a.command({ name: "projects_update", args: { projectId: a.projectId, placement: { group: name } } });

export function split() {
  const a = team();
  const neighbor = a.worker;
  a.command({ name: "agents_create", args: {
    idempotencyKey: "split", projectId: a.projectId, harness: "claude", workspace: "file://h/w",
    placement: { splitWith: neighbor },
  } });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  a.command({ name: "projects_update", args: { projectId: a.projectId, workerRoles: { checks: "verify" } } });
  a.command({ name: "projects_role", args: { projectId: a.projectId, role: "checks", session: a.worker } });
  end(a, "normal", neighbor);
  finish(a);
  read(a);
  a.pass(5);
  end(a);
  group(a, "Updated");
  return a;
}

// Before parking, ono-worker processed these events normally but left the new fields in the stored row untouched.
// Preserve those fields across the intervening inputs and use the actual upgrade path on the way back.
export function older(a, events) {
  const { done, opening, parkAt } = worker(a);
  for (const event of events) say(a, event);
  change(a, { done, opening, parkAt });
  reload(a);
}

export const block = [
  { type: "blocked", on: "permission", record: null }, { type: "unblocked", record: null }, { type: "ready" },
];
export const late = (a, session) => a.must({ type: "clear_failed", key: { session, attempt: "typed" } });
