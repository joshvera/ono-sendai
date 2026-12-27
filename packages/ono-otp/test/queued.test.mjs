// What a queued submission says that it waits for. A resubmission answers with what holds at that time.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Account, completed, DAY } from "./helpers.mjs";

/** An orchestrator and a worker on one host, each between two turns: it has reported, and its tab is not ready. */
function team() {
  const account = Account.team();
  for (const session of [account.orchestrator, account.worker]) {
    account.tell(session, { type: "working" });
    account.tell(session, completed(`ev${account.events}`));
  }
  // Takes what the worker's turn told the role.
  account.ready(account.orchestrator);
  for (const { key } of account.state.inFlight) account.answer(key, { type: "delivered" });
  account.tell(account.orchestrator, { type: "working" });
  account.tell(account.orchestrator, completed(`ev${account.events}`));
  return account;
}

/** Sends the prompt, or sends it again, which changes nothing, and says what the answer gives. */
function ask(account, agentId, requestId, delivery) {
  account.prompt(agentId, requestId, delivery);
  return account.response.waitsOn;
}

/** Makes the tab ready, and gives the key of what is typed into it. */
function typedInto(account, session) {
  account.ready(session);
  return account.delivery().key;
}

const disconnect = account => account.offline();
const reconnect = account => account.online();

test("a prompt that is on its way says so, and one that is delivered says nothing", () => {
  const account = team();
  account.ready(account.worker);
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "sending" });
  const { key } = account.state.inFlight[0];
  account.answer(key, { type: "delivered" });
  assert.equal(ask(account, account.worker, "one"), null);
});

test("an offline host outranks what was last heard of its tabs", () => {
  const account = team();
  account.tell(account.worker, { type: "working" });
  account.prompt(account.worker, "one");
  disconnect(account);
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "host_offline" });
});

test("a turn is named with how many go in first", () => {
  const account = team();
  const turn = account.tell(account.worker, { type: "working" });
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "turn", turn, ahead: 0 });
  assert.deepEqual(ask(account, account.worker, "two"), { reason: "turn", turn, ahead: 1 });
});

test("a prompt to the orchestrator behind an unconfirmed one in its idle tab says so", () => {
  const account = team();
  account.prompt(account.orchestrator, "first");
  const key = typedInto(account, account.orchestrator);
  account.must({ type: "unresolved", key });
  assert.equal(account.status("first"), "unconfirmed");
  assert.deepEqual(ask(account, account.orchestrator, "second"), { reason: "unconfirmed" });
  assert.equal(account.status("second"), "queued");
  assert.equal(account.response.waitsBehind, null);
});

test("an unconfirmed delivery is still named until onod has answered what was decided", () => {
  const account = team();
  account.prompt(account.orchestrator, "first");
  const key = typedInto(account, account.orchestrator);
  account.must({ type: "unresolved", key });
  account.prompt(account.orchestrator, "second");
  account.must({ type: "settle", settle: { ...key, action: "read" } });
  assert.deepEqual(ask(account, account.orchestrator, "second"), { reason: "unconfirmed" });
  account.must({ type: "settled", key, gateOpen: false });
  assert.deepEqual(ask(account, account.orchestrator, "second"), { reason: "tab_held", hold: "dirty" });
});

test("behind a wake that was given up on, a prompt to the role names the tab", () => {
  const account = team();
  account.tell(account.worker, { type: "working" });
  account.tell(account.worker, completed(`ev${account.events}`));
  const key = typedInto(account, account.orchestrator);
  account.must({ type: "unresolved", key });
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "unconfirmed" });
  account.must({ type: "tab_hold", state: "dirty", key: { session: key.session, attempt: key.attempt } });
  account.must({ type: "settled", key, gateOpen: false });
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "tab_held", hold: "dirty" });
});

test("each hold that onod reports is named, until it is lifted", () => {
  for (const state of ["dirty", "submitted", "held"]) {
    const account = team();
    const session = account.orchestrator;
    const key = state === "held" ? { session, hold: "h1" } : { session, attempt: "a1" };
    account.must({ type: "tab_hold", state, key });
    assert.deepEqual(ask(account, session, "one"), { reason: "tab_held", hold: state }, state);
    account.must({ type: "tab_hold", state: "freed", key });
    assert.deepEqual(ask(account, session, "one"), { reason: "nothing_known" }, state);
    assert.equal(typedInto(account, session).message, account.state.mailbox[0].message);
  }
});

test("a composer with text in it is named", () => {
  const account = team();
  account.must({ type: "composer_refusal", session: account.worker, refused: true });
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "composer" });
  account.must({ type: "composer_refusal", session: account.worker, refused: false });
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "nothing_known" });
});

test("a session that has not reported yet is starting", () => {
  const account = Account.team();
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "starting" });
});

test("a prompt behind another, or behind a wake, says that mail goes first", () => {
  const account = team();
  account.prompt(account.orchestrator, "first");
  assert.deepEqual(ask(account, account.orchestrator, "second"), { reason: "mail" });
  assert.equal(typedInto(account, account.orchestrator).message, account.state.mailbox[0].message);

  const woken = team();
  woken.tell(woken.worker, { type: "working" });
  woken.tell(woken.worker, completed(`ev${woken.events}`));
  assert.deepEqual(ask(woken, woken.orchestrator, "one"), { reason: "mail" });
  woken.ready(woken.orchestrator);
  assert.match(woken.delivery().text, /^\[Supervision: completed\]/);
  assert.deepEqual(ask(woken, woken.orchestrator, "one"), { reason: "mail" });
});

test("a signal that came after the prompt does not go before it", () => {
  const account = team();
  account.prompt(account.orchestrator, "one");
  account.tell(account.worker, { type: "working" });
  account.tell(account.worker, completed(`ev${account.events}`));
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "nothing_known" });
});

test("a tab that took nothing is named as refused, and takes it when it is ready", () => {
  const account = team();
  account.prompt(account.worker, "one");
  const key = typedInto(account, account.worker);
  account.busy(key, "rex_unavailable");
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "refused" });
  assert.equal(typedInto(account, account.worker).message, key.message);
});

test("a prompt to a vacant role waits for somebody to hold it", () => {
  const account = team();
  account.prompt(account.orchestrator, "one");
  account.run("projects_move", { sessions: [account.orchestrator], projectId: null });
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "vacant" });
});

test("a prompt to be delivered at once is on its way until it is answered", () => {
  const account = team();
  account.ready(account.worker);
  assert.deepEqual(ask(account, account.worker, "now", "turn"), { reason: "sending" });
  account.pass(DAY / 60_000);
  assert.equal(ask(account, account.worker, "now", "turn"), null);
});

test("a prompt behind one that is being typed says mail, also while an earlier one is unconfirmed or the tab is held", () => {
  const account = team();
  account.prompt(account.orchestrator, "first");
  const key = typedInto(account, account.orchestrator);
  account.must({ type: "unresolved", key });
  account.prompt(account.orchestrator, "second");
  account.prompt(account.orchestrator, "third");
  // The tab has freed itself, and takes mail again.
  assert.equal(account.status("first"), "unconfirmed");
  typedInto(account, account.orchestrator);
  assert.deepEqual(ask(account, account.orchestrator, "third"), { reason: "mail" });
  account.must({ type: "tab_hold", state: "dirty", key: { session: key.session, attempt: key.attempt } });
  assert.deepEqual(ask(account, account.orchestrator, "third"), { reason: "mail" });
  account.must({ type: "composer_refusal", session: account.orchestrator, refused: true });
  assert.deepEqual(ask(account, account.orchestrator, "third"), { reason: "mail" });
});

test("a prompt that is on its way says so after the role is vacated, until onod says that it typed nothing", () => {
  const account = team();
  account.prompt(account.orchestrator, "one");
  const key = typedInto(account, account.orchestrator);
  account.run("projects_move", { sessions: [account.orchestrator], projectId: null });
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "sending" });
  disconnect(account);
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "host_offline" });
  reconnect(account);
  account.busy(key, "rex_unavailable");
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "vacant" });
});

test("a prompt that the agent has taken in the tab that left the role waits for a holder", () => {
  const account = team();
  account.prompt(account.orchestrator, "one");
  const key = typedInto(account, account.orchestrator);
  account.run("projects_move", { sessions: [account.orchestrator], projectId: null });
  account.must({ type: "turn_linked", key, turn: "t1" });
  assert.equal(account.status("one"), "queued");
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "vacant" });
});
