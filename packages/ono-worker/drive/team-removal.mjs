import { createInterface } from "node:readline";
import { bundled } from "../test/support/worker.mjs";
import { breaking } from "../test/support/breaking.mjs";
import { token_and_viewer, verified_tab } from "../test/support/team-removal.mjs";

const CLOSE_UNLISTED = ["ono-worker/src/protocol.ts", '"projects_team_set", ', ""];
const fault = process.argv[2];
if (fault !== undefined && fault !== "missing_wire_route") throw new Error("unknown team removal fault " + fault);
const options = fault === undefined ? {} : {
  script: await bundled("../../src/index.ts", [breaking(fault, CLOSE_UNLISTED)]),
};
const cases = { token_and_viewer, verified_tab };
const initial = { phase: 0, token_and_viewer: false, verified_tab: false };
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
  const cleanup = [];
  try {
    const observed = await cases[name]({ after: fn => cleanup.push(fn) }, options);
    state[name] = Object.values(observed).every(value => value === true);
    if (!state[name]) console.error(JSON.stringify({ name, observed }));
    state.phase++;
    console.log(JSON.stringify({ outcome: "took", state }));
  } finally {
    for (const close of cleanup.reverse()) await close();
  }
}
