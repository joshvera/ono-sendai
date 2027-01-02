import { createInterface } from "node:readline";
import { patch } from "./mutations.mjs";

const rules = {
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

const broken = process.argv[2];
if (broken) {
  if (!Object.hasOwn(rules, broken)) throw new Error("unknown team-plan mutation: " + broken);
  patch(broken, rules[broken]);
}
const { cases } = await import("./team-plans.mjs");

const state = { phase: 0, sound: true };
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    state.phase = 0;
    state.sound = true;
    console.log(JSON.stringify({ state }));
    continue;
  }
  const name = action.split("::").pop();
  const actual = cases[name]();
  state.phase++;
  state.sound = Object.values(actual).every(value => value === true);
  if (!state.sound) console.error(JSON.stringify({ name, actual }));
  console.log(JSON.stringify({ outcome: "took", state }));
}

