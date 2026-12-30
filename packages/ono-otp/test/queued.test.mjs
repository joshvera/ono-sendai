// What a queued submission says that it waits for. A resubmission answers with what holds at that time.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Account, completed, DAY } from "./helpers.mjs";

/**
 * An orchestrator on host h and a worker on host h2, each between two turns: it has reported, and its tab is not ready.
 */
function team() {
  const account = new Account();
  account.online();
  account.online("h2");
  const projectId = account.project("Ono");
  const orchestrator = account.open(projectId);
  const worker = account.open(projectId, "h2");
  account.promote(projectId, orchestrator);
  for (const session of [orchestrator, worker]) {
    account.tell(session, { type: "working" });
    account.tell(session, completed(`ev${account.events}`));
  }
  // Takes what the worker's turn told the role.
  account.gather();
  account.ready(orchestrator);
  for (const { key } of account.state.inFlight) account.answer(key, { type: "delivered" });
  account.tell(orchestrator, { type: "working" });
  account.tell(orchestrator, completed(`ev${account.events}`));
  return Object.assign(account, { projectId, orchestrator, worker });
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

const disconnect = (account, id) => account.must({ type: "connection", host: { id, online: false } });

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
  disconnect(account, "h2");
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

test("an unconfirmed delivery is named for as long as a person has to decide, also once the tab takes mail again", () => {
  const account = team();
  account.prompt(account.orchestrator, "first");
  const key = typedInto(account, account.orchestrator);
  account.must({ type: "unresolved", key });
  account.prompt(account.orchestrator, "second");
  account.prompt(account.orchestrator, "third");
  // The tab has freed itself, of which ono-worker hears only that it is ready.
  assert.equal(typedInto(account, account.orchestrator).message, account.state.mailbox[0].message);
  assert.equal(account.status("first"), "unconfirmed");
  assert.deepEqual(ask(account, account.orchestrator, "second"), { reason: "sending" });
  assert.deepEqual(ask(account, account.orchestrator, "third"), { reason: "unconfirmed" });
});

test("behind a wake that was given up on, a prompt to the role names the tab", () => {
  const account = team();
  account.tell(account.worker, { type: "working" });
  account.tell(account.worker, completed(`ev${account.events}`));
  account.gather();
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

test("a prompt behind other mail names nothing, until the turn of that mail begins", () => {
  const account = team();
  const { orchestrator } = account;
  account.prompt(orchestrator, "first");
  assert.deepEqual(ask(account, orchestrator, "second"), { reason: "nothing_known" });
  const key = typedInto(account, orchestrator);
  assert.deepEqual(ask(account, orchestrator, "first"), { reason: "sending" });
  assert.deepEqual(ask(account, orchestrator, "second"), { reason: "nothing_known" });
  const turn = account.tell(orchestrator, { type: "working" });
  account.must({ type: "turn_linked", key, turn });
  assert.equal(ask(account, orchestrator, "first"), null);
  assert.deepEqual(ask(account, orchestrator, "second"), { reason: "turn", turn, ahead: 0 });
});

test("a prompt behind a wake names nothing either", () => {
  const account = team();
  account.tell(account.worker, { type: "working" });
  account.tell(account.worker, completed(`ev${account.events}`));
  account.gather();
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "nothing_known" });
  account.ready(account.orchestrator);
  assert.match(account.delivery().text, /^\[Supervision: completed\]/);
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "nothing_known" });
});

test("a prompt that onod refused is not on its way, and goes in when the tab is ready", () => {
  const account = team();
  account.prompt(account.worker, "one");
  const key = typedInto(account, account.worker);
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "sending" });
  account.busy(key, "rex_unavailable");
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "nothing_known" });
  assert.equal(typedInto(account, account.worker).message, key.message);
  assert.deepEqual(ask(account, account.worker, "one"), { reason: "sending" });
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

test("a prompt to a role whose holder has ended waits for a holder, and one to a session that has ended waits for nothing", () => {
  const account = team();
  account.prompt(account.orchestrator, "to the role");
  account.prompt(account.worker, "to the worker");
  assert.deepEqual(ask(account, account.worker, "at once", "turn"), { reason: "sending" });
  account.end(account.orchestrator);
  assert.deepEqual(ask(account, account.orchestrator, "to the role"), { reason: "vacant" });
  // Nothing that is for one session alone stays queued when it ends, so only the role's mail is ever without a tab.
  account.end(account.worker);
  assert.equal(account.status("to the worker"), "cancelled");
  assert.equal(account.status("at once"), "unconfirmed");
  assert.equal(ask(account, account.worker, "to the worker"), null);
  assert.equal(ask(account, account.worker, "at once", "turn"), null);
});

// ─── After the role has moved ────────────────────────────────────────────────

test("a prompt whose attempt is out in the tab that left the role waits for a holder", () => {
  const account = team();
  account.prompt(account.orchestrator, "one");
  const key = typedInto(account, account.orchestrator);
  account.run("projects_move", { sessions: [account.orchestrator], projectId: null });
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "vacant" });
  // The agent in that tab has taken it. The link waits on its attempt.
  account.must({ type: "turn_linked", key, turn: "t1" });
  assert.equal(account.status("one"), "queued");
  assert.deepEqual(ask(account, account.orchestrator, "one"), { reason: "vacant" });
});

test("after a handover a prompt to the role waits for the turn of the new holder, whatever is out in the old tab", () => {
  const account = team();
  const { orchestrator: old, worker: next, projectId } = account;
  account.prompt(old, "one");
  const key = typedInto(account, old);
  const turn = account.tell(next, { type: "working" });
  account.promote(projectId, next);
  assert.deepEqual(ask(account, old, "one"), { reason: "turn", turn, ahead: 0 });
  assert.deepEqual(account.response.waitsBehind, { turn, ahead: 0 });
  // The agent in the old tab has taken it. The new holder has not seen it, so it still waits.
  account.must({ type: "turn_linked", key, turn: "t1" });
  assert.equal(account.status("one"), "queued");
  assert.deepEqual(ask(account, old, "one"), { reason: "turn", turn, ahead: 0 });
});

test("after a handover a prompt to the role is not on its way while only the old tab has an attempt at it", () => {
  const account = team();
  const { orchestrator: old, worker: next, projectId } = account;
  account.prompt(old, "one");
  typedInto(account, old);
  account.promote(projectId, next);
  assert.deepEqual(ask(account, old, "one"), { reason: "nothing_known" });
  const key = typedInto(account, next);
  assert.equal(key.session, next);
  assert.deepEqual(ask(account, old, "one"), { reason: "sending" });
  account.busy(key, "rex_unavailable");
  assert.deepEqual(ask(account, old, "one"), { reason: "nothing_known" });
});

test("after a handover, what holds the old tab is not named for a prompt to the role", () => {
  const account = team();
  const { orchestrator: old, worker: next, projectId } = account;
  account.prompt(old, "first");
  const key = typedInto(account, old);
  account.must({ type: "unresolved", key });
  assert.deepEqual(ask(account, old, "second"), { reason: "unconfirmed" });
  account.must({ type: "tab_hold", state: "held", key: { session: old, hold: "h1" } });
  account.must({ type: "composer_refusal", session: old, refused: true });
  account.promote(projectId, next);
  // The handover gives the first prompt to the new holder, and onod has not answered that for the old tab.
  assert.equal(account.status("first"), "queued");
  assert.deepEqual(account.state.pendingSettles.map(({ session }) => session), [old]);
  assert.deepEqual(ask(account, old, "second"), { reason: "nothing_known" });
  disconnect(account, "h");
  assert.deepEqual(ask(account, old, "second"), { reason: "nothing_known" });
  // What holds the tab of the new holder is.
  account.must({ type: "tab_hold", state: "held", key: { session: next, hold: "h2" } });
  assert.deepEqual(ask(account, old, "second"), { reason: "tab_held", hold: "held" });
  disconnect(account, "h2");
  assert.deepEqual(ask(account, old, "second"), { reason: "host_offline" });
});

test("a prompt for a tab that has left the role names what holds that tab, not the role's mail that is still out in it", () => {
  const account = team();
  const { orchestrator: old, worker: next, projectId } = account;
  account.prompt(old, "to the role");
  const key = typedInto(account, old);
  account.promote(projectId, next);
  const hold = { session: old, attempt: key.attempt };
  account.must({ type: "tab_hold", state: "dirty", key: hold });
  assert.deepEqual(ask(account, old, "to the tab"), { reason: "tab_held", hold: "dirty" });
  account.must({ type: "tab_hold", state: "freed", key: hold });
  assert.deepEqual(ask(account, old, "to the tab"), { reason: "nothing_known" });
  // The role's prompt is still out in that tab, and is not what this one waits for.
  assert.deepEqual(account.state.inFlight.map(({ key: { session } }) => session), [old]);
  const [, own] = account.state.mailbox;
  assert.equal(typedInto(account, old).message, own.message);
});

test("a prompt that was typed into a tab is on its way again once the role is back there", () => {
  const account = team();
  const { orchestrator: old, worker: next, projectId } = account;
  account.prompt(old, "one");
  const key = typedInto(account, old);
  account.promote(projectId, next);
  assert.deepEqual(ask(account, old, "one"), { reason: "nothing_known" });
  account.promote(projectId, old);
  assert.deepEqual(ask(account, old, "one"), { reason: "sending" });
  account.answer(key, { type: "delivered" });
  assert.equal(ask(account, old, "one"), null);
  assert.equal(account.status("one"), "delivered");
});
