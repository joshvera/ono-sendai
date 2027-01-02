import { createInterface } from "node:readline";
import { patch } from "./mutations.mjs";

const rules = {
  rollback_skips_authority: ["teams", "const denied = checkTeamRemoval(draft, projectId);", "const denied = undefined;"],
  rollback_orders_by_busy: ["teams", "(a.attemptOrder ?? a.startedAt) - (b.attemptOrder ?? b.startedAt)", "a.startedAt - b.startedAt"],
  rollback_keeps_self_signal: ["teams", "next.mailbox.filter(mail => !isRetargetedSelfSignal(mail)).map(retargetMail)", "next.mailbox.map(retargetMail)"],
  rollback_keeps_split_supervisions: ["teams", "next.supervisions = retargetSupervisions(next.supervisions, id);",
    'next.supervisions = new Map([...next.supervisions].map(([key, link]) => [key, "leadOf" in link.target && link.target.leadOf === id ? { ...link, target: { orchestratorOf: id } } : link]));'],
  rollback_expires_either_once: ["teams", "link.once && hearsCompletion(link) === hearsCompletion(first)", "link.once"],
  stale_removal_accepted: ["teams", "if (teamDigest(project.team) !== digest)",
    "if (team !== null && teamDigest(project.team) !== digest)"],
  refusal_writes_last_holders: ["teams", "  if (vacant.size > 0) return invalid",
    '  if (vacant.size > 0) Reflect.deleteProperty(project, "lastHolders");\n  if (vacant.size > 0) return invalid'],
  removal_loses_suspended_orchestrator: ["teams", "setProject(draft, withRoles(legacy, { held, last: restored }));",
    'setProject(draft, withRoles(legacy, { held: new Map([...held].filter(([role]) => role !== ORCHESTRATOR)), last: restored }));'],
  removal_ignores_pending_prompt: ["teams", "if (vacant.size > 0) return invalid",
    "if (false) return invalid"],
  removal_changes_attempt_tab: ["teams", "? attempted ?? held.get(mail.target.lead)", "? held.get(mail.target.lead)"],
};

const arg = process.argv[2];
const rollback = arg === "rollback" || arg?.startsWith("rollback_");
const broken = arg === "rollback" ? undefined : arg;
if (broken) {
  if (!Object.hasOwn(rules, broken)) throw new Error("unknown team-plan mutation: " + broken);
  patch(broken, rules[broken]);
}
const { cases } = await import("./team-plans.mjs");

const initial = rollback ? {
  phase: 0, authority: false, newest_attempt: false, no_self_signal: false, event_union: false, compatible_expiry: false,
} : { phase: 0, sound: true };
const rollbackFields = {
  rollback_checks_current_authority: "authority",
  rollback_keeps_newest_attempt: "newest_attempt",
  rollback_drops_self_signal: "no_self_signal",
  rollback_coalesces_supervisions: "event_union",
  rollback_preserves_compatible_expiry: "compatible_expiry",
};
let state = { ...initial };
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    state = { ...initial };
    console.log(JSON.stringify({ state }));
    continue;
  }
  const name = action.split("::").pop();
  const actual = cases[name]();
  const sound = Object.values(actual).every(value => value === true);
  state.phase++;
  state[rollback ? rollbackFields[name] : "sound"] = sound;
  if (!sound) console.error(JSON.stringify({ name, actual }));
  console.log(JSON.stringify({ outcome: "took", state }));
}
