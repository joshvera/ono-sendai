// RFD 0013, lane 4: a report is kept and does nothing else. What drive/reports.spock leaves out is here: time, a turn that failed, and
// questions that are open.
import assert from "node:assert/strict";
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
