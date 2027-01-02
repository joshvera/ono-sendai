import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  ignore_attempted_name: ["    collectMail(mail);", '    if ("leadOf" in mail.target) collectMail(mail);'],
  retry_clock: ["attempt.attemptOrder ?? attempt.startedAt", "attempt.startedAt"],
  implicit_running: ["collect(timer.id, timer, lead)", "collect(timer.id, timer, lead === orchestrator ? null : lead)"],
  implicit_mail: ["? target.lead : null", "? (target.lead === orchestrator ? null : target.lead) : null"],
  own_to_session: ["attempt && timer.lead !== orchestrator", "attempt"],
  lose_session: ["attempt && timer.lead !== orchestrator", "false"],
  keep_duplicate: ["if (taken.has(key))", "if (false)"],
};
const fault = process.argv[2];
if (fault !== undefined) {
  if (!Object.hasOwn(faults, fault)) throw new Error("unknown timer fault " + fault);
  patch(fault, ["lead-timer-removal", ...faults[fault]]);
}
const { cases } = await import("./lead-timer-removal.mjs");

let phase = 0;
const empty = { running: 0, waiting: 0, unconfirmed: 0 };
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
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: false, ...empty } }));
  }
}
