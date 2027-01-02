import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const view = "ono-worker/src/view";
const faults = {
  no_wait: ["waiting", "promptWorker(state, mail.target)", '"session" in mail.target ? state.sessions.get(mail.target.session) : undefined'],
  no_stuck: ["stuck", "promptWorker(state, target)", '"session" in target ? state.sessions.get(target.session) : undefined'],
  self_report: ["waiting", " || state.projects.get(target.leadOf)?.team?.orchestrator === target.lead", ""],
  old_tab: ["stuck", "previous?.worker === worker.id ? previous : undefined", "previous"],
  reused_event: ["stuck", 'forLead ? draft.id("stuck") : ', ""],
  old_alert: ["stuck", "entry.worker !== source.worker || ", ""],
  alias_only: [view, '"leadOf" in target && target.leadOf === project.id && target.lead === team?.orchestrator', "false"],
  all_leads: [view, " && target.lead === team?.orchestrator", ""],
  foreign: [view, "target.leadOf === project.id && ", ""],
};
const fault = process.argv[2];
if (fault !== undefined) {
  if (!Object.hasOwn(faults, fault)) throw new Error("unknown prompt notice fault " + fault);
  patch(fault, faults[fault]);
}
const cases = await import("./lead-prompt-notices.mjs");
let phase = 0;
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    phase = 0;
    console.log(JSON.stringify({ state: { phase, deliveries: 0, sound: true } }));
    continue;
  }
  const name = action.split("::").pop();
  phase++;
  try {
    const deliveries = cases[name]();
    console.log(JSON.stringify({ outcome: "took", state: { phase, deliveries, sound: true } }));
  } catch (error) {
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    console.log(JSON.stringify({ outcome: "took", state: { phase, deliveries: 0, sound: false } }));
  }
}
