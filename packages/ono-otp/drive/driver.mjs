// spock test starts this with a model name and, for a control, the rule to break.
import { createInterface } from "node:readline";
import { breakRule, limitWorkers, quietStuck } from "./mutations.mjs";
import { alarms, failures, prompts, reasons, sizes, waits } from "./sizes.mjs";

const [model, broken] = process.argv.slice(2);
if (broken) breakRule(broken);
const size = sizes[model];
if (size) limitWorkers(size.room);
if (waits[model]) quietStuck();
// Loaded after the hook, so that the broken rule is in every module.
const { fixtures } = await import("./fixtures.ts");
const make = model === "supervision" || model === "once" ? (await import("./supervision.mjs"))[model]
  : size ? await import("./wakes.mjs").then(({ wakes }) => () => wakes(size))
  : model === "reports" ? (await import("./reports.mjs")).reports
  : model.startsWith("inbox_") ? await import("./inbox.mjs").then(({ inbox }) => () => inbox(model))
  : model === "telling" || model === "room" ? await import(`./${model}.mjs`).then(found => found[model])
  : model === "one_copy" ? (await import("./copies.mjs")).oneCopy
  : model === "role_deletes" ? (await import("./role-deletes.mjs")).roleDeletes
  : model === "role_account" ? (await import("./role-account.mjs")).roleAccount
  : model === "role_instructions" ? await import("./role-instructions.mjs").then(({ roleInstructions }) => () => roleInstructions({ texts: 2 }))
  : model === "custom_worker_roles" ? await import("./custom-worker-roles.mjs").then(({ customWorkerRoles }) => customWorkerRoles)
  : model.startsWith("from_above") ? await import("./from-above.mjs").then(({ fromAbove }) => () => fromAbove(model === "from_above_repeat"))
  : model.startsWith("role_holder") ? await import("./role-holder.mjs").then(({ roleHolder }) => seed => roleHolder({ model, seed }))
  : model.startsWith("role_texts") ? await import("./role-texts.mjs").then(({ roleTexts }) => seed => roleTexts({ model, seed }))
  : alarms[model] ? await import("./role-timer.mjs").then(({ roleTimer }) => () => roleTimer(alarms[model]))
  : prompts[model] ? await import("./stuck.mjs").then(({ stuckPrompt }) => () => stuckPrompt(prompts[model]))
  : waits[model] ? await import("./waiting.mjs").then(({ waitingPrompts }) => () => waitingPrompts(waits[model]))
  : reasons[model] ? await import("./queued.mjs").then(({ queuedReason }) => () => queuedReason(reasons[model]))
  : failures[model] ? await import("./causes.mjs").then(({ failureCauses }) => () => failureCauses(failures[model])) : fixtures[model];
if (!make) throw new Error(`unknown model ${model}`);

// These can begin in several states, and the seed chooses one.
const begin = model === "telling" || model.startsWith("role_holder") || model.startsWith("role_texts") ? make : () => make();
let fixture = begin(0);
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  let outcome;
  if (request.op === "reset") fixture = begin(request.seed);
  else outcome = fixture.step(request.action.split("::").pop(), request.args) ? "took" : "refused";
  console.log(JSON.stringify({ outcome, state: await fixture.snapshot() }));
}
