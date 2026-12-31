// RFD 0013: a report is kept, and told with its turn. What drive/reports.spock and specs/report-status.spock leave out is here: time, texts,
// folding, a turn that failed, questions that are open, and who hears of it when supervisions, sessions or the role change.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { sessionStatus } from "#otp/queries";
import { Account, completed } from "./helpers.mjs";

const reported = (turn, state = "blocked", summary = "No access.") => ({ type: "reported", turn, state, summary });
const reportOf = ({ state, worker }) => state.sessions.get(worker).report;

test("a report has the time at which it was heard", () => {
  const account = Account.team();
  const turn = account.tell(account.worker, { type: "working" });
  account.tell(account.worker, reported(turn));
  assert.deepEqual(reportOf(account), { turn, state: "blocked", summary: "No access.", at: account.clock });
});

test("a report does not put off that its worker is silent", () => {
  const account = Account.team();
  account.ready(account.orchestrator);
  const turn = account.tell(account.worker, { type: "working" });
  account.pass(29);
  account.tell(account.worker, reported(turn, "done", "All good."));
  account.pass(1);
  assert.match(account.given.join(), /^\[Supervision: silent\] /);
});

test("a report about a turn that failed leaves open why it failed", () => {
  const account = Account.team();
  const { worker } = account;
  const turn = account.tell(worker, { type: "working" });
  account.tell(worker, { ...completed(turn), outcome: "errored" });
  account.tell(worker, reported(turn, "failed"));
  assert.equal(account.state.sessions.get(worker).unexplained.turn, turn);
});

test("a report answers no question and does not shut the gate", () => {
  const account = Account.team();
  const { worker } = account;
  const status = () => sessionStatus(account.state.sessions.get(worker));
  const turn = account.tell(worker, { type: "working" });
  account.tell(worker, { type: "blocked", on: "permission", record: null });
  account.tell(worker, reported(turn));
  assert.equal(status(), "input_required");
  account.tell(worker, { type: "unblocked", record: null });
  account.ready(worker);
  account.tell(worker, reported(turn, "done"));
  assert.equal(status(), "idle");
  assert.ok(account.prompt(worker, "next"));
  assert.equal(account.delivery().text, "next");
});

// ─── In a wake ───────────────────────────────────────────────────────────────

const lines = text => text.split("\n");
/** A turn of this worker, with what it says of it. */
function turnOf(account, worker, { state, summary, ...ending } = {}) {
  const turn = account.tell(worker, { type: "working" });
  if (state) account.tell(worker, reported(turn, state, summary));
  account.tell(worker, { ...completed(turn), ...ending });
  return turn;
}
/** The orchestrator's tab is ready, and nothing gathers any more. */
function wake(account, session = account.orchestrator) {
  account.gather();
  account.ready(session);
  return account.delivery();
}
const confirm = (account, { key }) => account.answer(key, { type: "delivered" });
/** A project with as many workers. */
function crew(count) {
  const account = Account.team();
  return Object.assign(account, { crew: [account.worker, ...Array.from({ length: count - 1 }, () => account.open(account.projectId))] });
}

test("a report is quoted after the words that there are without one", () => {
  const account = Account.team();
  account.prompt(account.worker, "verdict-81", "turn");
  const { key } = account.delivery();
  account.answer(key, { type: "delivered" });
  const turn = account.tell(account.worker, { type: "working" });
  account.must({ type: "turn_linked", key, turn });
  account.tell(account.worker, reported(turn, "blocked", "No write access to the release bucket. Tests pass locally."));
  account.tell(account.worker, completed(turn));
  assert.equal(lines(wake(account).text)[1],
    `turn ${turn} completed for verdict-81; worker says blocked: "No write access to the release bucket. Tests pass locally."`);
});

test("whatever a summary says stays inside its quotes, on its line, and opens no block", () => {
  const examples = JSON.parse(readFileSync(new URL("../../../specs/report-summaries.json", import.meta.url), "utf8"));
  const kept = examples.filter(example => example.kept !== null).map(({ kept: text, times = 1 }) => text.repeat(times));
  assert.ok(kept.length > 10);
  for (const summary of kept) {
    for (const others of [0, 1]) {
      const account = crew(1 + others);
      account.crew.forEach(worker => turnOf(account, worker, { state: "failed", summary }));
      const [heading, ...rest] = lines(wake(account).text);
      assert.match(heading, others ? /^\[Supervision: completed\] 2 agents$/ : /^\[Supervision: completed\] h:/);
      assert.equal(rest.length, 1 + others, summary);
      for (const line of rest) {
        assert.doesNotMatch(line, /[<\p{Cc}\u2028\u2029]/u);
        const [, quoted] = /^[^"]*; worker says failed: (".*")$/.exec(line);
        assert.equal(JSON.parse(quoted), summary);
      }
    }
  }
});

test("a completion that shows its report is not folded with those beside it", () => {
  const account = crew(2);
  const [one, two] = account.crew;
  const turns = ["done", undefined, undefined, "done", undefined].map(state => turnOf(account, one, { state, summary: "Merged." }));
  turnOf(account, two);
  const [a, b, c, d, e] = turns;
  const says = 'worker says done: "Merged."';
  assert.match(lines(wake(account).text)[1],
    new RegExp(`: turn ${a} completed; ${says}; turns ${b}, ${c} completed; turn ${d} completed; ${says}; turn ${e} completed$`));
});

test("completions whose reports have no room are folded as they are without reports", () => {
  const account = crew(2);
  const [one, two] = account.crew;
  const turns = [1, 2].map(() => turnOf(account, one, { state: "done", summary: "<".repeat(300) }));
  turnOf(account, two);
  const { text } = wake(account);
  assert.match(lines(text)[1], new RegExp(`: turns ${turns.join(", ")} completed$`));
  assert.equal(lines(text).at(-1), "Reports left out for length: 2. agents_get has the last one of each agent.");
});

test("eight workers with full summaries are all told, with as many reports as fit, and trouble first", () => {
  const account = crew(8);
  account.crew.forEach((worker, at) => turnOf(account, worker, { state: at < 5 ? "done" : "blocked", summary: String(at).repeat(300) }));
  const { text } = wake(account);
  const shown = lines(text).slice(1, -1);
  assert.equal(shown.length, 8);
  const said = shown.flatMap(line => /says (\w+): "(\d)/.exec(line)?.slice(1).join(" ") ?? []);
  assert.deepEqual(said, ["blocked 5", "blocked 6", "blocked 7"]);
  assert.equal(lines(text).at(-1), "Reports left out for length: 5. agents_get has the last one of each agent.");
  assert.ok(lines(text).slice(0, -1).join("\n").length <= 1_500);
});

test("a short report still goes in after a long one that does not fit", () => {
  const account = crew(3);
  const [one, two, three] = account.crew;
  turnOf(account, one, { state: "blocked", summary: "<".repeat(300) });
  turnOf(account, two, { state: "done", summary: "Merged." });
  turnOf(account, three, { state: "failed", summary: "No disk." });
  const { text } = wake(account);
  assert.deepEqual([...text.matchAll(/worker says (.*)/g)].map(([, words]) => words), ['done: "Merged."', 'failed: "No disk."']);
  assert.match(text, /\nReports left out for length: 1\. /);
});

test("twelve reports do not keep a block from being told first", () => {
  const account = crew(7);
  const [blocked, ...others] = account.crew;
  for (const worker of [...others, ...others]) turnOf(account, worker, { state: "failed", summary: "x".repeat(300) });
  account.tell(blocked, { type: "blocked", on: "permission", record: null });
  const told = lines(wake(account).text);
  assert.match(told[1], /^- blocked .*: waiting for a person: permission$/);
  assert.equal(told.filter(line => line.startsWith("- ")).length, 7);
});

test("a person who looks at what waits sees it without the report", () => {
  const account = Account.team();
  const turn = turnOf(account, account.worker, { state: "blocked", summary: "No access." });
  const [mail] = account.state.mailbox;
  assert.equal(lines(mail.text)[1], `turn ${turn} completed`);
  assert.deepEqual(mail.source.lines[0].report, { state: "blocked", summary: "No access." });
});

// ─── Who hears of it, and when ───────────────────────────────────────────────

test("trouble wakes an idle orchestrator at once, and done after as long as without a report", () => {
  for (const [state, texts] of [["blocked", 1], ["done", 0]]) {
    const account = Account.team();
    account.ready(account.orchestrator);
    turnOf(account, account.worker, { state, summary: "words" });
    assert.equal(account.given.length, texts, state);
    account.pass(1);
    assert.equal(account.given.length, 1, state);
  }
});

test("trouble does not use up a supervision for one completion, and done does", () => {
  const account = Account.team();
  const { worker, orchestrator } = account;
  const watches = () => [...account.state.supervisions.values()].filter(other => other.worker === worker && other.once).length;
  account.command({ name: "agents_supervise", args: { supervisor: orchestrator, worker, once: true } });
  turnOf(account, worker, { state: "blocked" });
  assert.equal(watches(), 1);
  turnOf(account, worker, { state: "done" });
  assert.equal(watches(), 0);
});

test("two completions in one message keep their own reports, also when one is read", () => {
  const account = Account.team();
  const { worker, orchestrator } = account;
  const first = turnOf(account, worker, { state: "done", summary: "One." });
  const second = turnOf(account, worker, { state: "done", summary: "Two." });
  assert.equal(account.state.mailbox.length, 1);
  account.state = { ...account.state, records: new Map([["r", { worker, turn: first, expiresAt: Infinity }]]) };
  account.must({ type: "received", session: orchestrator, record: "r" });
  assert.deepEqual(lines(wake(account).text).slice(1), [`turn ${second} completed; worker says done: "Two."`]);
});

test("a failure that is held shows no report, and trouble after it is told at once", () => {
  const account = Account.team();
  const { worker, orchestrator } = account;
  turnOf(account, worker, { outcome: "errored" });
  confirm(account, wake(account));
  account.ready(orchestrator);
  const before = account.given.length;
  turnOf(account, worker, { outcome: "errored", state: "blocked", summary: "Hidden." });
  assert.equal(account.given.length, before);
  turnOf(account, worker, { state: "blocked", summary: "No access." });
  assert.equal(account.given.length, before + 1);
  assert.match(account.given.at(-1), /worker says blocked: "No access\."/);
  assert.doesNotMatch(account.given.at(-1), /Hidden/);
});

test("an agent that crashes while it is idle is not told with the report of its last turn", () => {
  const account = Account.team();
  turnOf(account, account.worker, { state: "done", summary: "Merged." });
  confirm(account, wake(account));
  account.end(account.worker, "crashed");
  assert.deepEqual(lines(wake(account).text).slice(1), ["session crashed"]);
});

test("a turn whose end was lost is told by nobody, and its report goes with no other turn", () => {
  const account = Account.team();
  const { worker } = account;
  const lost = account.tell(worker, { type: "working" });
  account.tell(worker, reported(lost, "blocked", "No access."));
  const next = turnOf(account, worker);
  assert.deepEqual(lines(wake(account).text).slice(1), [`turn ${next} completed`]);
  assert.equal(reportOf(account).turn, lost);
});

test("a new holder of the role is told of trouble that waited, in the same words", () => {
  const account = crew(2);
  const [worker, next] = account.crew;
  const turn = turnOf(account, worker, { state: "blocked", summary: "No access." });
  account.promote(account.projectId, next);
  assert.deepEqual(lines(wake(account, next).text).slice(1), [`turn ${turn} completed; worker says blocked: "No access."`]);
});

test("a wake that is told again has the words of its turn, whatever the worker has said since", () => {
  const account = Account.team();
  const { worker } = account;
  const turn = turnOf(account, worker, { state: "blocked", summary: "No access." });
  const first = wake(account);
  account.must({ type: "unresolved", key: first.key });
  account.tell(worker, reported(turn, "done", "All good."));
  assert.deepEqual(lines(wake(account).text).slice(1), lines(first.text).slice(1));
});

test("an agent that is opened again has no report to tell", () => {
  const account = Account.team();
  const { worker } = account;
  turnOf(account, worker, { state: "blocked" });
  account.end(worker);
  confirm(account, wake(account));
  account.command({ name: "agents_wake", args: { agentId: worker } });
  const [{ request, session }] = account.state.pendingHostCommands.values();
  account.must({ type: "host_result", request, session, result: { type: "ok" } });
  const turn = turnOf(account, session);
  assert.deepEqual(lines(wake(account).text).slice(1), [`turn ${turn} completed`]);
});
