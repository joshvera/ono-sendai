// Replay the three disk formats through workerd. The public API cannot create shared roles yet.
import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { isDeepStrictEqual as same } from "node:util";
import { holderOf } from "ono-otp/holders";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { decode, encode } from "../src/store.ts";
import { breaking } from "../test/support/breaking.mjs";
import { bundled, Worker } from "../test/support/worker.mjs";

const faults = {
  lost_task_name: ["ono-otp/src/upgrade.ts", "new Set([task.offering, task.home])",
    "new Set(state.roles ? [task.offering] : [task.offering, task.home])"],
  lost_work_name: ["ono-worker/src/store.ts", "...session, requested:",
    "...session, worksAs: undefined, requested:"],
  merged_text: ["ono-otp/src/holders.ts", "return workerRoles[role];",
    'return workerRoles[role] + (roles?.get(role)?.text ?? "");'],
  lost_empty_map: ["ono-worker/src/store.ts", "return new Map([[EMPTY_ROLES, true]])", "return new Map()"],
};
const fault = process.argv[2];
if (fault && !Object.hasOwn(faults, fault)) throw new Error("unknown fault " + fault);
const script = await bundled("../../drive/shared-role-storage-entry.mjs", fault ? [breaking(fault, faults[fault])] : []);

// Build real inbox histories, including an outstanding challenge and a closed task.
// Only a later release can leave the account definitions and worksAs in these snapshots.
function fixtures() {
  const a = Account.team();
  const { projectId: atlas, orchestrator, worker } = a;
  const past = a.open(atlas);
  const deleting = a.open(atlas);
  const harbor = a.project("Harbor");
  const dormant = a.open(harbor);
  const local = "Local only.";
  const shared = "Account only.";
  const definitions = { eng: "Build.", review: "Review.", ops: "Operate.", research: shared,
    inbox: "Investigate.", audit: "Audit.", finished: "Done." };
  const roles = new Map(Object.entries(definitions).map(([name, text]) => [name, { text }]));
  const update = (projectId, fields) => a.command({ name: "projects_update", args: { projectId, ...fields } });
  const bind = (projectId, role, session) => a.command({ name: "projects_role", args: { projectId, role, session } });
  update(atlas, { workerRoles: { ...definitions, research: local } });
  bind(atlas, "eng", worker);
  bind(atlas, "review", past);
  bind(atlas, "ops", deleting);
  bind(atlas, "inbox", worker);
  bind(atlas, "audit", worker);
  const write = (tab, task, letter, entry) => a.must({ type: "inbox", call: {
    project: atlas, task, operation: entry.kind, digest: letter.repeat(64), host: "h",
    tab, first: tab, conversation: tab, write: entry,
  } });
  write(orchestrator, "open", "a", { kind: "offer", as: "orchestrator", home: "inbox" });
  write(worker, "open", "b", { kind: "challenge", as: "audit", target: "a".repeat(64) });
  write(orchestrator, "closed", "c", { kind: "offer", as: "orchestrator", home: "finished" });
  write(orchestrator, "closed", "d", { kind: "close", head: "c".repeat(64), challenges: [], deliveries: [] });
  bind(atlas, "inbox", null);
  bind(atlas, "audit", null);
  update(harbor, { workerRoles: { eng: definitions.eng } });
  bind(harbor, "eng", dormant);
  update(harbor, { archived: true });
  a.end(past);
  a.command({ name: "agents_delete", args: { agentId: deleting, mode: "archive" } });
  a.offline();
  const legacy = a.state;
  const projects = new Map(legacy.projects);
  projects.set(atlas, { ...projects.get(atlas), workerRoles: { research: local } });
  const { workerRoles: _local, ...archived } = projects.get(harbor);
  projects.set(harbor, { ...archived, team: {
    orchestrator: "finished", leads: { finished: { vacantSince: 1, toldVacant: false } },
  } });
  const sessions = new Map(legacy.sessions);
  for (const id of [worker, dormant, past]) sessions.set(id, { ...sessions.get(id), worksAs: "research" });
  const { assignment } = sessions.get(worker);
  sessions.set(worker, { ...sessions.get(worker), assignment: { ...assignment, revision: assignment.revision + 1,
    instructions: assignment.instructions + "\n\nFor the research role only:\n" + local } });
  const active = { ...legacy, roles, projects, sessions };
  // After the last removal an archived local bundle must not go through legacy length repair.
  const restored = new Map(legacy.projects);
  restored.set(harbor, { ...archived, instructions: "x".repeat(5500), workerRoles: { eng: "y".repeat(2600) } });
  const empty = { ...legacy, roles: new Map(), projects: restored };

  function observe({ state, inventory, texts }, expected) {
    const here = inventory.get(atlas);
    const there = inventory.get(harbor);
    const vacant = name => here.get(name)?.holder === null && here.get(name)?.last === null;
    return {
      begun: Object.hasOwn(state, "roles"),
      definitions: state.roles?.size ?? 0,
      intact: same(state, decode(encode(expected))),
      held: here.get("eng")?.holder === worker && holderOf(state, atlas, "eng") === worker,
      suspended: here.get("ops")?.holder === deleting && here.get("ops")?.suspended && holderOf(state, atlas, "ops") === null,
      archived: there.get("eng")?.holder === dormant && there.get("eng")?.suspended && holderOf(state, harbor, "eng") === null,
      vacant_lead: there.get("finished")?.lead === true && there.get("finished").holder === null,
      last: here.get("review")?.last === past && here.get("review")?.holder === null,
      task_only: ["inbox", "audit"].every(name => vacant(name) && same(here.get(name).tasks, ["open"]))
        && same(here.get("orchestrator")?.tasks, ["open"]) && !here.has("finished"),
      workers: same(here.get("research")?.workers, [worker]) && same(there.get("research")?.workers, [dormant])
        && vacant("research") && !Object.hasOwn(state.sessions.get(orchestrator), "worksAs"),
      local: texts.get(atlas) === local,
      fallback: texts.get(harbor) === shared,
    };
  }
  return { legacy, active, empty, observe };
}

const initial = { phase: 0, begun: false, definitions: 0, intact: false, held: false, suspended: false, vacant_lead: false,
  archived: false, last: false, task_only: false, workers: false, local: false, fallback: false };
const snapshots = fixtures();
const cleanup = [];
let phase, cloud;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      for (const close of cleanup.splice(0)) await close();
      cloud = await Worker.start({ after: fn => cleanup.push(fn) }, { script });
      phase = 0;
      console.log(JSON.stringify({ state: initial }));
      continue;
    }
    const expected = snapshots[action.split("::").pop()];
    const written = await cloud.fetch("/", { method: "POST", body: encode(expected) });
    assert.equal(written.status, 200, await written.text());
    await cloud.restart();
    const reply = await cloud.fetch("/");
    const body = await reply.text();
    assert.equal(reply.status, 200, body);
    const state = { phase: ++phase, ...snapshots.observe(decode(body), expected) };
    console.log(JSON.stringify({ outcome: "took", state }));
  }
} finally {
  for (const close of cleanup.reverse()) await close();
}
