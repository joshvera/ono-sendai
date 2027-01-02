import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const projection = {
  ignore_attempted_name: ["    collectMail(mail);", '    if ("leadOf" in mail.target) collectMail(mail);'],
  retry_clock: ["attempt.attemptOrder ?? attempt.startedAt", "attempt.startedAt"],
  implicit_running: ["collect(timer.id, timer, timer.lead ?? null)", "collect(timer.id, timer, timer.lead === orchestrator ? null : timer.lead ?? null)"],
  implicit_mail: ["? target.lead : null", "? (target.lead === orchestrator ? null : target.lead) : null"],
  own_to_session: ["attempt && timer.lead !== orchestrator", "attempt"],
  lose_session: ["attempt && timer.lead !== orchestrator", "false"],
  keep_duplicate: ["if (taken.has(key))", "if (false)"],
};
const faults = {
  ...Object.fromEntries(Object.entries(projection).map(([name, change]) => [name, ["lead-timer-removal", ...change]])),
  pooled_order: ["lead-timer-removal", "consider(pending, true)", "consider(pending, false)"],
  stale_origin: ["lead-timer-removal", "{ ...implicit, ...fields }", "{ ...timer, ...fields }"],
  drop_origin: ["timers", "{ ...timer, id, projectId, setAt:", "{ name, note, dueAt: timer.dueAt, id, projectId, setAt:"],
  alias_own: ["timers", '(lead ?? "") + ":"', '(lead === "eng" ? "" : lead ?? "") + ":"'],
  ignore_lead: ["timers", "target: timer.lead === undefined ?", "target: true ?"],
  per_lead_cap: ["timers", 'filter(({ state }) => state !== "unconfirmed")',
    'filter(timer => timer.lead === lead && timer.state !== "unconfirmed")'],
  count_displayed: ["timers", "if (known(draft.next, projectId).filter", "if (timersOf(draft.next, projectId).filter"],
  count_twin: ["timers", 'include(mail, "unconfirmed")', 'if (!messages.has(mail.message)) include(mail, "unconfirmed")'],
  strip_lead: ["ono-mcp/src/timers", 'account.command("projects_timer_cancel", args)',
    'account.command("projects_timer_cancel", { projectId: args.projectId, name: args.name })'],
  skip_projection: ["teams", "Object.assign(next, projectTimerRemoval(next, id, team.orchestrator));", ""],
  keep_archived: ["timers", "...draft.next.inFlight.map(({ mail }) => mail)", ""],
  restore_silence: ["teams", "removeLeadSilences(draft, id, team.orchestrator, held.get(ORCHESTRATOR));",
    "const stale = next.mailbox; removeLeadSilences(draft, id, team.orchestrator, held.get(ORCHESTRATOR)); next.mailbox = stale;"],
  ignore_retained: ["teams", "...next.retained.map(({ mail }) => mail)", ""],
  refusal_changes_state: ["teams", "if (denied) return denied;",
    "if (denied) { draft.next.timers.values().next().value.note = 'changed'; return denied; }"],
  partial_commit: ["ono-worker/src/store", "this.#storage.transactionSync(() => {\n      this.#write(before, next);",
    "this.#write(before, next);\n    this.#storage.transactionSync(() => {"],
  ignore_attempt: ["host", "find(other => sameKey(other.key, key));\n  if (!pending) return { code: \"stale_attempt\"",
    "find(other => other.key.message === key.message);\n  if (!pending) return { code: \"stale_attempt\""],
};
const fault = process.argv[2];
if (fault !== undefined) {
  if (!Object.hasOwn(faults, fault)) throw new Error("unknown timer fault " + fault);
  patch(fault, faults[fault]);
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
    const observed = await cases[name]();
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: true, ...observed } }));
  } catch (error) {
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: false, ...empty } }));
  }
}
