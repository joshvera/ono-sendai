import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { breaking } from "../test/support/breaking.mjs";
import * as cases from "../test/support/lead-prompts.mjs";
import { bundled } from "../test/support/worker.mjs";

const agents = "ono-otp/src/agents.ts";
const faults = {
  session_only: [agents, "target = { leadOf: project, lead };", "target = { session: agentId };"],
  alias: [agents, "target = { leadOf: project, lead };",
    "target = lead === owner.team.orchestrator ? { orchestratorOf: project } : { leadOf: project, lead };"],
  name_only: ["ono-otp/src/draft.ts", "holderOf(state, target.leadOf, target.lead)",
    "[...state.projects.keys()].map(id => holderOf(state, id, target.lead)).find(Boolean) ?? null"],
  turn_follows: [agents, 'if (project && delivery !== "turn")', "if (project)"],
  former_takes: ["ono-otp/src/mailbox.ts", "if (!isCurrent(draft.next, pending)) {", "if (false) {"],
  stale_clear: ["ono-otp/src/host.ts", "filter(hold => !names(key, hold))", "filter(hold => hold.key.session !== key.session)"],
  late_stop: ["ono-otp/src/host.ts", '? pending.atRestIn : undefined', '? draft.next.sessions.get(key.session)?.activeTurn : undefined'],
};
const fault = process.argv[2];
if (fault !== undefined && !Object.hasOwn(faults, fault)) throw new Error("unknown prompt fault " + fault);
const options = fault === undefined ? {} : { script: await bundled("../../src/index.ts", [breaking(fault, faults[fault])]) };
const empty = { queued: 0, pasted: 0 };
let phase = 0;
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    phase = 0;
    console.log(JSON.stringify({ state: { phase, sound: true, ...empty } }));
    continue;
  }
  const name = action.split("::").pop();
  const cleanup = [];
  let state;
  phase++;
  try {
    const observed = await cases[name]({ after: fn => cleanup.push(fn) }, options);
    state = { phase, sound: true, ...empty, ...observed };
  } catch (error) {
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    state = { phase, sound: false, ...empty };
  } finally {
    for (const close of cleanup.reverse()) await close();
  }
  console.log(JSON.stringify({ outcome: "took", state }));
}
