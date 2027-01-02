import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { breaking } from "../test/support/breaking.mjs";
import { bundled } from "../test/support/worker.mjs";
import * as cases from "./lead-prompt-removal.mjs";

const selection = "[...sends, ...next.unresolved.filter(forProject)]";
const faults = {
  pooled_latest: [selection, selection + ".sort(bySend)"],
  split_copy: ["next.inFlight.map(pending => ({ ...pending, mail: retargetMail(pending.mail) }))", "next.inFlight"],
  busy_clock: ["(a.attemptOrder ?? a.startedAt) - (b.attemptOrder ?? b.startedAt)", "a.startedAt - b.startedAt"],
  wrong_reader: ["attempted ?? held.get(mail.target.lead)", "held.get(mail.target.lead) ?? attempted"],
  row_order: [".filter(forProject).sort(bySend)", ".filter(forProject)"],
};
const fault = process.argv[2];
if (fault !== undefined && !Object.hasOwn(faults, fault)) throw new Error("unknown removal fault " + fault);
const options = fault === undefined ? {} : {
  script: await bundled("../../src/index.ts", [breaking(fault, ["ono-otp/src/teams.ts", ...faults[fault]])]),
};

let phase = 0;
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    phase = 0;
    console.log(JSON.stringify({ state: { phase, sound: true, pastes: 0 } }));
    continue;
  }
  const name = action.split("::").pop();
  const cleanup = [];
  let state;
  phase++;
  try {
    const observed = await cases[name]({ after: fn => cleanup.push(fn) }, options);
    state = { phase, sound: true, ...observed };
  } catch (error) {
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    state = { phase, sound: false, pastes: 0 };
  } finally {
    for (const close of cleanup.reverse()) await close();
  }
  console.log(JSON.stringify({ outcome: "took", state }));
}
