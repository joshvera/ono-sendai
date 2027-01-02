import { createInterface } from "node:readline";
import { patch } from "./mutations.mjs";
import { parkingRules, upkeepRules } from "./parking-mutations.mjs";

const [model, broken] = process.argv.slice(2);
patch("before rollout", ["parking", "const AVAILABLE = false;", "const AVAILABLE = true;"]);
// The bounded clock counts one tick for the delay and three for the retry. Plain tests exercise the real 5 and 60 minutes.
if (model === "clock") patch("three ticks", ["parking", "const RETRY = 60 * 60_000;", "const RETRY = 3 * DELAY;"]);
if (broken === "a_worker_in_trouble_is_closed") patch("plain completion", ["events", "&& !isTrouble(report);", ";"]);
// A turn prompt has two guards. While it is unanswered even a new ready cannot open the gate.
if (broken === "a_prompt_in_flight_is_forgotten") patch("unanswered turn", ["mailbox",
  "for (const session of held) draft.session(session, { ready: false });", ""]);
const rules = model === "upkeep" ? upkeepRules[broken] : [parkingRules[broken]];
if (broken) for (const rule of rules) patch(broken, rule);
const recovery = "./parking-recovery.mjs";
const module = {
  clock: "./parking-clock.mjs", upkeep: "./parking-upkeep.mjs",
  family: recovery, return: recovery, result: recovery,
};
const { make } = await import(module[model] ?? "./parking.mjs");
let fixture;
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  let outcome;
  if (request.op === "reset") fixture = make(request.seed, model);
  else outcome = fixture.step(request.action.split("::").pop(), request.args) ? "took" : "refused";
  console.log(JSON.stringify({ outcome, state: fixture.snapshot() }));
}
