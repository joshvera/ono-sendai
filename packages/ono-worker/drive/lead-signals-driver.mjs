import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  fallback: ["draft", "? holderOf(state, target.leadOf, target.lead) : null",
    "? holderOf(state, target.leadOf, target.lead) ?? holderOf(state, target.leadOf, ORCHESTRATOR) : null"],
  stale_default: ["roles", "leadTarget(draft.next, worker) || projectLedBy", "projectLedBy"],
  no_trouble: ["roles", 'kind === "blocked" || kind === "failed"', 'kind === "failed"'],
  archived: ["roles", "rolesStoredFor(project, session.id).some", "rolesOf(draft.next, session).some"],
  own_mail: ["roles", "recipient(draft.next, target) === source.worker", "false"],
  named_lost: ["roles", 'if ("session" in target && target.session === worker.id) continue;', 'if ("session" in target) continue;'],
  forget_read: ["wakes", "next.past.filter(({ taken }) => taken)", "[]"],
  unmute: ["roles", "  store(draft, worker, heard, interested);",
    '  const role = leadTarget(draft.next, worker); if (role && !interested.length) interested.push({id:"extra",target:role});\n  store(draft, worker, heard, interested);'],
  old_link: ["roles", "if (project.team) unsupervise(draft, link", "if (false) unsupervise(draft, link"],
  cross_project: ["roles", "worker.assignment.projectId !== project.id || ", ""],
  unresolved: ["roles", "  releaseMisdirected(draft);\n  for (const { target, source, message }", "  for (const { target, source, message }"],
  lost_mail: ["roles", "place(draft, target ? { ...mail, target } : mail);", "place(draft, mail);"],
  once: ["roles", '&& (current.on?.includes("completed") ?? true) === (options.on?.includes("completed") ?? true)', ""],
  stored_trouble: ["roles", "if (role && !held) inherit", "if (role) inherit"],
  lost_wake: ["roles", "const lead = leadTarget(draft.next, previous);", "const lead = null;"],
};
const fault = process.argv[2];
if (fault !== undefined) {
  if (!Object.hasOwn(faults, fault)) throw new Error("unknown routing fault " + fault);
  patch(fault, faults[fault]);
}
const { cases } = await import("./lead-signals.mjs");

let phase = 0;
const empty = { lead: 0, project: 0, named: 0, delivered: 0 };
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    phase = 0;
    console.log(JSON.stringify({ state: { phase, sound: true, ...empty } }));
    continue;
  }
  const name = action.split("::").pop();
  phase++;
  try {
    const observed = cases[name]();
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: true, ...observed } }));
  } catch (error) {
    // Only an observable contract mismatch is a divergence. Setup and runtime errors must fail the drive.
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: false, ...empty } }));
  }
}
