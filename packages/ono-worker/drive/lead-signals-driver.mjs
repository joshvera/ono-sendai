import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  replay_unacked: ["events", "if (draft.next.seenEvents.has(event.id)) {\n    ack();", "if (draft.next.seenEvents.has(event.id)) {"],
  stale_member: ["draft", "delete updated.belongs;", "if (updated.belongs?.project === old.assignment.projectId) delete updated.belongs;"],
  stale_subscription: ["draft", '!("leadOf" in link.target)', '!("leadOf" in link.target) || link.target.leadOf !== old.assignment.projectId'],
  second_lead: ["restart", "if (held.some(role => isLead(project, role))) return whatFits(project, held, plain);", ""],
  lose_plain: ["restart", "if (held.some(role => isLead(project, role))) return whatFits(project, held, plain);",
    "if (held.some(role => isLead(project, role))) return [];"],
  false_success: ["restart", "waiting.includes(project?.team?.orchestrator ?? ORCHESTRATOR)", "waiting.includes(ORCHESTRATOR)"],
  silent_refusal: ["restart", "if (held) return", "if (false) return"],
  hide_plain_error: ["restart", '${plain.length ? " " + fitError(plain) : ""}', ""],
  hide_member_error: ["restart", 'belongs to "${member.lead}". ${advice}', 'belongs to "${member.lead}". ${fill}'],
  count_refused_lead: ["restart", "member && vacantLeads.length > 0", "false"],
  omit_recovery: ["restart", "waiting), recovery, ...(project", "waiting), ...(project"],
  always_guided: ["restart", '? "orchestrator" : "worker_guided"', '? "worker_guided" : "worker_guided"'],
  wrong_priority: ["restart", "waiting.includes(orchestrator) ? orchestrator : ", ""],
  last_by_name: ["restart", "waiting.find(role => isLead(project, role))", "waiting.findLast(role => isLead(project, role))"],
  substitute: ["restart", "if (!fitsFor(project, withLead)) return whatFits(project, held, plain);",
    "if (!fitsFor(project, withLead)) return whatFits(project, held, waiting.filter(role => role !== lead));"],
  ignore_instructions: ["restart", "lead === orchestrator ? [...held, ORCHESTRATOR, lead] : [...held, lead]", "[...held, lead]"],
  plain_first: ["restart", "if (!lead) return whatFits(project, held, plain);",
    "if (!lead) return whatFits(project, held, plain); if (plain.length) return whatFits(project, held, [...plain, lead]);"],
  fresh_member: ["restart", "takesLead(draft, project.id, successor.id);", "void 0;"],
  take_affiliated: ["restart", "member && back.some", "false && back.some"],
  no_recovery: ["restart", "Use projects_role to fill ${named(vacantLeads)}.", "Restart it once more."],
  lose_named: ["restart", "takesLead(draft, project.id, successor.id);",
    "{ takesLead(draft, project.id, successor.id); unsupervise(draft, link => link.worker === successor.id); }"],
  forget_manual: ["wakes", "message: key.attempt, session: key.session, events: mail.source.events, again: [], taken: true",
    "message: key.attempt, session: key.session, events: mail.source.events, again: [], taken: false"],
  overwrite_wake: ["wakes", "message: key.attempt, session: key.session", "message: key.message, session: key.session"],
  read_whole_wake: ["wakes", "message: key.attempt, session: key.session, events: mail.source.events",
    "message: key.attempt, session: key.session, events: eventsOf(draft.next, key) ?? mail.source.events"],
  miss_cause: ["causes", "listeners(draft, worker, late)", "listeners(draft, worker, late).filter(link => !link.derived)"],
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
  old_link: ["draft", 'link.worker !== id || !("leadOf" in link.target)', "true"],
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
