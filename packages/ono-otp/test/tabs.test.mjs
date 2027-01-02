// One worker with several tabs, one after the other (RFD 0014, section 1). Nothing opens a second tab yet, so these do it here.
import assert from "node:assert/strict";
import { test } from "node:test";
import { command } from "../src/agents.ts";
import { Draft } from "../src/draft.ts";
import { addTab, ownerOf, tabOf, tabsOf, workerOf } from "../src/tabs.ts";
import { transition } from "../src/transition.ts";
import { Account, completed } from "./helpers.mjs";

const RECENT = ["effort", "names", "recovery", "adopt"];
const session = (a, id) => a.state.sessions.get(id);
const key = (tab, n = 1) => ({ message: `m${n}`, session: tab, attempt: `a${n}` });

/** The step that gives a worker its next tab, with the open that goes with it unless it has been answered. */
function next(a, worker, tab, { isOpening = false } = {}) {
  const draft = new Draft(a.state, { now: a.clock, inputId: `next-${tab}`, mailboxLimit: 50 });
  const old = session(a, worker);
  const before = tabOf(old);
  addTab(draft, worker, tab);
  if (isOpening) {
    command(draft, worker, {
      type: "host_command", request: `open-${tab}`, host: old.host, session: tab, harness: old.harness, workspace: old.workspace,
      command: { name: "agents_wake", args: { agentId: worker, ...old.requested } }, placement: old.placement, resumedFrom: before,
    });
  }
  a.state = draft.next;
  return tab;
}
function resumed({ isOpening = false } = {}) {
  const a = Account.team();
  a.online("h", RECENT);
  const tab = next(a, a.worker, "second", { isOpening });
  return Object.assign(a, { tab });
}
/** An event as onod numbers it for this tab. */
const says = (a, tab, sequence, event, id = `${tab}:${sequence}`) => a.send({ type: "event", event: { id, session: tab, sequence, event } });
/** Without what it was asked for, since these see only what one input did. */
const effects = a => a.effects.filter(({ type }) => type !== "alarm");

// ─── Names ───────────────────────────────────────────────────────────────────

test("a worker with one tab is stored as before, and is its own tab", () => {
  const a = Account.team();
  const worker = session(a, a.worker);
  assert.equal("tabs" in worker, false);
  assert.deepEqual([tabsOf(worker), tabOf(worker), workerOf(a.state, a.worker)], [[a.worker], a.worker, worker]);
  a.run("agents_delete", { agentId: a.worker, mode: "archive" });
  const [pending] = a.state.pendingHostCommands.values();
  assert.equal("worker" in pending, false);
});

test("a tab leads to its worker as long as it is the current one, also once the worker has ended", () => {
  const a = resumed();
  assert.equal(workerOf(a.state, "second").id, a.worker);
  assert.equal(workerOf(a.state, a.worker), undefined, "the worker's ID is the name of its first tab");
  assert.equal(ownerOf(a.state, a.worker).id, a.worker);
  next(a, a.worker, "third");
  assert.deepEqual([workerOf(a.state, "second"), ownerOf(a.state, "second").id], [undefined, a.worker]);
  assert.equal(says(a, "third", 1, { type: "ended", reason: "normal", stranded: false, evidence: null }), true);
  assert.notEqual(session(a, a.worker).ended, null);
  assert.equal(workerOf(a.state, "third").id, a.worker);
  assert.deepEqual([workerOf(a.state, "nobody"), ownerOf(a.state, "nobody")], [undefined, undefined]);
});

// ─── What a host says ────────────────────────────────────────────────────────

test("an event that comes too early is refused by the name of its tab", () => {
  const a = resumed();
  for (const [id, tab, expected] of [[a.worker, "second", 1], [a.orchestrator, a.orchestrator, session(a, a.orchestrator).sequence + 1]]) {
    const event = { id: `early-${id}`, session: tab, sequence: 99, event: { type: "ready" } };
    const { ok, error } = transition(a.state, { type: "event", event }, { now: a.clock, inputId: "early", mailboxLimit: 50 });
    assert.deepEqual([ok, error], [false, { code: "sequence_gap", session: tab, expected }]);
  }
});

test("what the current tab does, the worker does, and it is answered under the tab's name", () => {
  const a = resumed();
  assert.equal(says(a, "second", 1, { type: "ready" }), true);
  assert.deepEqual([session(a, a.worker).ready, session(a, a.worker).sequence], [true, 1]);
  assert.deepEqual(effects(a), [{ type: "ack_event", session: "second", id: "second:1" }]);
  a.prompt(a.worker, "go");
  const { key: sent } = a.delivery();
  assert.equal(sent.session, "second");
  a.answer(sent, { type: "busy", state: "typing" });
  says(a, "second", 2, { type: "working" });
  a.must({ type: "turn_linked", key: sent, turn: "second:2" });
  assert.deepEqual(a.sent("confirm"), [{ type: "confirm", key: sent }]);
  a.must({ type: "confirmed", key: sent, gateOpen: false });
  assert.deepEqual(a.state.pendingConfirmations, []);
  says(a, "second", 3, completed("second:2"));
  const { status, outcome, turn } = a.state.submissions.values().next().value;
  assert.deepEqual([status, outcome, turn], ["delivered", "completed", "second:2"]);
  a.gather();
  a.ready(a.orchestrator);
  assert.match(a.delivery().text, /turn second:2 completed for go/, "the number alone would be a turn of the first tab");
});

test("each report about the current tab is one about its worker", () => {
  const a = resumed();
  const about = (input, look) => {
    a.must(input);
    return look(a.state);
  };
  const { worker } = a;
  says(a, "second", 1, { type: "working" });
  a.clock += 60_000;
  assert.ok(about({ type: "activity", host: "h", sessions: [{ session: "second", quietSeconds: 1 }] }, s => s.sessions.get(worker).silence?.written));
  a.run("agents_cancel", { agentId: worker });
  assert.deepEqual(a.sent("stop"), [{ type: "stop", stop: { session: "second", turn: "second:1" } }]);
  assert.equal(about({ type: "stop_result", stop: { session: "second", turn: "second:1" }, result: "sent" }, s => s.stops[0].result), "sent");
  assert.equal(about({ type: "composer_refusal", session: "second", refused: true }, s => s.refusals.has(worker)), true);
  assert.equal(about({ type: "composer_refusals", host: "h", sessions: [] }, s => s.refusals.size), 0);
  assert.equal(about({ type: "composer_refusals", host: "h", sessions: ["second"] }, s => s.refusals.has(worker)), true);
  assert.deepEqual(about({ type: "tab_hold", state: "held", key: { session: "second", hold: "x" } }, s => s.uncleared),
    [{ state: "held", key: { session: worker, hold: "x" } }]);
  assert.deepEqual(about({ type: "tab_holds", host: "h", holds: [{ state: "dirty", key: { session: "second", attempt: "a" } }] }, s => s.uncleared),
    [{ state: "dirty", key: { session: worker, attempt: "a" } }]);
  a.must({ type: "clear", clear: { session: worker, attempt: "a" } });
  const { clear } = a.sent("clear")[0];
  assert.deepEqual(clear, { session: "second", attempt: "a", state: "dirty" });
  assert.equal(about({ type: "clear_failed", key: clear }, s => s.failedClears.get(worker)), "a");
  a.must({ type: "clear", clear: { session: worker, attempt: "a" } });
  assert.deepEqual(about({ type: "cleared", key: clear, gateOpen: true }, s => [s.uncleared, s.pendingClears, s.sessions.get(worker).ready]), [[], [], true]);
  assert.equal(about({ type: "renamed", session: "second", count: 1, label: "Bob" }, s => s.sessions.get(worker).name), "Bob");
  assert.deepEqual(a.sent("name"), [{ type: "name", session: "second", label: "Bob", taken: 1 }]);
  const agent = { harness: "claude", workspace: null, label: null };
  assert.deepEqual(about({ type: "found", host: "h", agents: [{ session: "second", ...agent }, { session: "new", ...agent }] },
    s => s.found.get("h").map(({ session }) => session)), ["new"]);
});

test("a receipt from the current tab counts for the worker that reads there", () => {
  const a = Account.team();
  says(a, a.worker, 1, { type: "working" }, "w1");
  says(a, a.worker, 2, completed("w1"), "w2");
  const record = "[ono record]";
  a.state = { ...a.state, records: new Map([[record, { worker: a.worker, turn: "w1", expiresAt: 1e12 }]]) };
  assert.equal(a.state.mailbox.length, 1);
  next(a, a.orchestrator, "second");
  a.must({ type: "received", session: a.orchestrator, record });
  assert.equal(a.state.mailbox.length, 1, "its older tab has read nothing");
  a.must({ type: "received", session: "second", record });
  assert.equal(a.state.mailbox.length, 0);
});

test("what an older tab says changes nothing, and gets the answer that ends its repeats", () => {
  const a = resumed();
  next(a, a.worker, "third");
  says(a, "third", 1, { type: "working" });
  a.must({ type: "tab_hold", state: "dirty", key: { session: "third", attempt: "a1" } });
  for (const tab of [a.worker, "second"]) {
    const k = key(tab);
    const event = { id: `${tab}:9`, session: tab, sequence: 9, event: { type: "ended", reason: "crashed", stranded: true, evidence: null } };
    const confirm = [{ type: "confirm", key: k }];
    for (const [input, answer] of [
      [{ type: "event", event }, [{ type: "ack_event", session: tab, id: `${tab}:9` }]],
      [{ type: "unresolved", key: k }, [{ type: "ack_unresolved", key: k }]],
      [{ type: "taken", key: k }, confirm],
      [{ type: "reply", key: k, result: { type: "delivered" } }, confirm],
      [{ type: "reply", key: k, result: { type: "session_ended" } }, []],
      [{ type: "reply", key: k, result: { type: "busy", state: "unconfirmed" } }, []],
      [{ type: "settled", key: k, gateOpen: true }, []],
      [{ type: "confirmed", key: k, gateOpen: true }, []],
      [{ type: "cleared", key: { session: tab, attempt: "a1" }, gateOpen: true }, []],
      [{ type: "clear_failed", key: { session: tab, attempt: "a1" } }, []],
      [{ type: "turn_linked", key: k, turn: `${tab}:2` }, []],
      [{ type: "tab_hold", state: "freed", key: { session: tab, attempt: "a1" } }, []],
      [{ type: "tab_hold", state: "held", key: { session: tab, hold: "x" } }, []],
      [{ type: "composer_refusal", session: tab, refused: true }, []],
      [{ type: "composer_refusals", host: "h", sessions: [tab] }, []],
      [{ type: "stop_result", stop: { session: tab, turn: "third:1" }, result: "already_over" }, []],
      [{ type: "renamed", session: tab, count: 7, label: "Eve" }, [{ type: "name", session: tab, label: "Eve", taken: 7 }]],
      [{ type: "received", session: tab, record: "r" }, []],
      [{ type: "activity", host: "h", sessions: [{ session: tab, quietSeconds: 0 }] }, []],
    ]) {
      const { state } = a;
      a.must(input);
      assert.deepEqual(effects(a), answer, `${input.type} of ${tab}`);
      assert.deepEqual(a.state, state, `${input.type} of ${tab}`);
    }
  }
});

test("a host's list of holds replaces those of the current tab, and an older tab's are not among them", () => {
  const a = resumed();
  a.must({ type: "tab_hold", state: "held", key: { session: "second", hold: "old" } });
  a.must({ type: "tab_holds", host: "h", holds: [
    { state: "held", key: { session: a.worker, hold: "first" } }, { state: "held", key: { session: "second", hold: "new" } },
  ] });
  assert.deepEqual(a.state.uncleared, [{ state: "held", key: { session: a.worker, hold: "new" } }]);
  a.must({ type: "tab_holds", host: "h", holds: [] });
  assert.deepEqual(a.state.uncleared, []);
});

// ─── What names the worker ───────────────────────────────────────────────────

test("settle and clear name the worker, although that is the name of its first tab as well", () => {
  const a = resumed();
  says(a, "second", 1, { type: "ready" });
  a.prompt(a.worker, "go");
  const { key: sent } = a.delivery();
  a.must({ type: "unresolved", key: sent });
  assert.deepEqual(a.sent("ack_unresolved"), [{ type: "ack_unresolved", key: sent }]);
  const [{ key: asked }] = a.state.unresolved;
  assert.equal(asked.session, a.worker);
  // A tab's name is for ono-worker to translate.
  assert.equal(a.send({ type: "settle", settle: { ...sent, action: "read" } }), false);
  assert.equal(a.send({ type: "settle", settle: { ...asked, action: "read" } }), true);
  assert.deepEqual(a.sent("settle"), [{ type: "settle", settle: { ...sent, action: "read" } }]);
  a.must({ type: "settled", key: sent, gateOpen: false });
  assert.deepEqual(a.state.pendingSettles, []);
  a.must({ type: "tab_hold", state: "dirty", key: { session: "second", attempt: sent.attempt } });
  assert.equal(a.send({ type: "clear", clear: { session: "second", attempt: sent.attempt } }), false);
  assert.equal(a.send({ type: "clear", clear: { session: a.worker, attempt: sent.attempt } }), true);
  assert.equal(a.sent("clear")[0].clear.session, "second");
});

test("restart names the worker, and its conversation goes on from its last tab", () => {
  const a = Account.team();
  next(a, a.orchestrator, "second");
  says(a, "second", 1, { type: "ended", reason: "normal", stranded: false, evidence: null });
  assert.equal(a.send({ type: "restart", session: "second" }), false);
  assert.equal(a.send({ type: "restart", session: a.orchestrator }), true);
  const [open] = a.sent("host_command");
  assert.equal(open.resumedFrom, "second");
  assert.equal(session(a, open.session).resumedFrom, a.orchestrator);
  assert.equal(a.state.projects.get(a.projectId).orchestrator.session, open.session);
});

test("every connection tells the current tab what has no answer, and never an older one", () => {
  const a = resumed();
  says(a, "second", 1, { type: "ready" });
  a.prompt(a.worker, "go");
  const { key: sent } = a.delivery();
  a.must({ type: "taken", key: sent });
  says(a, "second", 2, { type: "working" });
  a.run("agents_cancel", { agentId: a.worker });
  a.must({ type: "tab_hold", state: "held", key: { session: "second", hold: "x" } });
  a.must({ type: "clear", clear: { session: a.worker, hold: "x" } });
  a.must({ type: "unresolved", key: { ...key("second"), attempt: "unknown" } });
  a.offline();
  a.online("h", RECENT);
  const mine = effects(a).filter(effect => !JSON.stringify(effect).includes(a.orchestrator) && effect.type !== "hello");
  const names = mine.map(({ type, ...effect }) => [type, (effect.key ?? effect.stop ?? effect.settle ?? effect.clear ?? effect).session]);
  assert.deepEqual(names, ["assign", "name", "settle", "clear", "confirm", "stop"].map(type => [type, "second"]));
});

// ─── Host commands ───────────────────────────────────────────────────────────

test("a command is stored under its worker, and says the same on each connection, whatever has become of the tabs", () => {
  const a = resumed({ isOpening: true });
  assert.equal(a.state.pendingHostCommands.get("open-second").worker, a.worker);
  assert.equal(a.run("agents_delete", { agentId: a.worker, mode: "archive" }), true);
  const [remove] = a.sent("host_command");
  assert.equal(remove.session, "second");
  const sent = () => {
    a.offline();
    a.online("h", RECENT);
    return a.sent("host_command");
  };
  const first = sent();
  assert.deepEqual(first.map(({ command: { name }, session: tab, resumedFrom }) => [name, tab, resumedFrom]),
    [["agents_wake", "second", a.worker], ["agents_delete", "second", undefined]]);
  assert.ok(first.every(effect => !("worker" in effect) && !("confirmed" in effect)));
  next(a, a.worker, "third");
  assert.deepEqual(sent(), first);
});

test("an answer counts by its request, if it names the tab that the command was sent with", () => {
  const a = resumed({ isOpening: true });
  const answer = (request, tab, result) => a.must({ type: "host_result", request, session: tab, result });
  a.run("agents_delete", { agentId: a.worker, mode: "erase" });
  const [{ request }] = a.sent("host_command");
  answer("open-second", a.worker, { type: "ok" });
  answer(request, a.worker, { type: "ok" });
  assert.equal(a.state.pendingHostCommands.size, 2, "neither names the tab of its command");
  answer("open-second", "second", { type: "ok" });
  answer(request, "second", { type: "ok" });
  assert.equal(a.state.pendingHostCommands.get(request).confirmed, true);
  assert.ok(session(a, a.worker), "it is erased once its tab has ended");
  says(a, "second", 1, { type: "ended", reason: "normal", stranded: false, evidence: null });
  assert.equal(session(a, a.worker), undefined);
  assert.equal(a.state.pendingHostCommands.size, 0);
  assert.deepEqual(a.sent("ack_event"), [{ type: "ack_event", session: "second", id: "second:1" }]);
});

test("a worker that is erased with a prompt in doubt has it settled in its last tab", () => {
  const a = resumed();
  says(a, "second", 1, { type: "ready" });
  a.prompt(a.worker, "go");
  const { key: sent } = a.delivery();
  a.must({ type: "unresolved", key: sent });
  a.run("agents_delete", { agentId: a.worker, mode: "erase" });
  a.must({ type: "host_result", request: a.sent("host_command")[0].request, session: "second", result: { type: "ok" } });
  says(a, "second", 2, { type: "ended", reason: "normal", stranded: false, evidence: null });
  assert.equal(session(a, a.worker), undefined);
  assert.deepEqual(a.sent("settle"), [{ type: "settle", settle: { ...sent, action: "release" } }]);
});

test("agents_configure names the tab that the worker has now", () => {
  const a = resumed();
  a.run("agents_configure", { agentId: a.worker, model: "opus" });
  assert.deepEqual(a.sent("host_command").map(({ session: tab, command: { args } }) => [tab, args.agentId]), [["second", a.worker]]);
});

test("a hello names the current tab of an agent that was adopted", () => {
  const a = Account.team();
  a.state = { ...a.state, sessions: new Map(a.state.sessions).set(a.worker, { ...session(a, a.worker), adoption: "done" }) };
  next(a, a.worker, "second");
  a.online("h", RECENT);
  assert.deepEqual(a.sent("hello").map(({ adopted }) => adopted), [[{ session: "second", pending: false }]]);
});

test("a delete that fails is about the worker, whatever its tab is called", () => {
  const a = resumed();
  a.run("agents_delete", { agentId: a.worker, mode: "archive" });
  assert.equal(session(a, a.worker).archived, true);
  a.must({ type: "host_result", request: a.sent("host_command")[0].request, session: "second", result: { type: "failed", reason: "no" } });
  assert.equal(session(a, a.worker).archived, false);
});

test("a tab whose open fails is taken off the list, and a delete that waited behind it still counts", () => {
  const a = resumed({ isOpening: true });
  a.run("agents_delete", { agentId: a.worker, mode: "erase" });
  const [{ request }] = a.sent("host_command");
  a.must({ type: "host_result", request: "open-second", session: "second", result: { type: "failed", reason: "/work/x is not a directory" } });
  assert.deepEqual(tabsOf(session(a, a.worker)), [a.worker], "the worker stays");
  assert.equal(ownerOf(a.state, "second"), undefined);
  // As lane 2 leaves an archived worker without a tab.
  a.state = { ...a.state, sessions: new Map(a.state.sessions).set(a.worker, {
    ...session(a, a.worker), ended: { type: "ended", reason: "normal", stranded: false, evidence: null },
  }) };
  a.must({ type: "host_result", request, session: "second", result: { type: "ok" } });
  assert.equal(session(a, a.worker), undefined);
  assert.equal(a.state.pendingHostCommands.size, 0);
});

test("a command that was stored without its worker is that of its session", () => {
  const a = Account.team();
  a.online("h", RECENT);
  // Stored before there were tabs, so with these fields and no others.
  const request = "stored";
  const old = { type: "host_command", request, host: "h", session: a.worker, confirmed: false,
    command: { name: "agents_delete", args: { agentId: a.worker, mode: "erase" } } };
  a.state = { ...a.state, pendingHostCommands: new Map([[request, old]]) };
  a.offline();
  a.online("h", RECENT);
  const { confirmed: _confirmed, ...effect } = old;
  assert.deepEqual(a.sent("host_command"), [effect]);
  a.must({ type: "host_result", request, session: a.worker, result: { type: "ok" } });
  a.end(a.worker);
  assert.equal(session(a, a.worker), undefined);
});

test("an open beside a worker names the tab that the worker has now", () => {
  const a = resumed();
  const create = placement => {
    a.command({ name: "agents_create", args: { idempotencyKey: JSON.stringify(placement), harness: "claude", workspace: "file://h/w", placement } });
    return a.sent("host_command")[0];
  };
  const open = create({ splitWith: a.worker });
  assert.deepEqual(open.placement, { splitWith: "second" });
  assert.deepEqual(session(a, open.session).placement, { splitWith: a.worker });
  assert.deepEqual(create({ splitWith: "a tab of onod's own" }).placement, { splitWith: "a tab of onod's own" });
  assert.deepEqual(create({ group: "g" }).placement, { group: "g" });
});

test("an onod is sent agents_park only if it has said that it knows it", () => {
  const a = Account.team();
  const park = { type: "host_command", request: "p", host: "h", session: a.worker, command: { name: "agents_park", args: { after: 7 } } };
  a.state = { ...a.state, pendingHostCommands: new Map([["p", { ...park, confirmed: false }]]) };
  a.online("h", [...RECENT, "park"]);
  assert.deepEqual(a.sent("host_command"), [park]);
  a.online("h", RECENT);
  assert.deepEqual(a.sent("host_command"), []);
  a.online("h", [...RECENT, "park"]);
  assert.deepEqual(a.sent("host_command"), [], "a downgrade retired the command");
});

// ─── A conversation goes on ──────────────────────────────────────────────────

test("agents_create with any name of an ended worker goes on from its last tab, and a wake then opens no second one", () => {
  for (const named of ["worker", "second", "third"]) {
    const a = resumed();
    next(a, a.worker, "third");
    says(a, "third", 1, { type: "ended", reason: "normal", stranded: false, evidence: null });
    a.command({ name: "agents_create", args: { idempotencyKey: "again", sessionId: named === "worker" ? a.worker : named } });
    const [open] = a.sent("host_command");
    assert.deepEqual([open.resumedFrom, open.harness, open.workspace], ["third", "claude", "file://h/w"], named);
    assert.equal(session(a, open.session).resumedFrom, a.worker, named);
    assert.equal(a.run("agents_wake", { agentId: a.worker }), true);
    assert.deepEqual(a.sent("host_command"), [], named);
  }
});

test("agents_create with a name that no worker has leaves it to onod", () => {
  const a = Account.team();
  a.command({ name: "agents_create", args: { idempotencyKey: "k", sessionId: "elsewhere", harness: "claude", workspace: "file://h/w" } });
  const [open] = a.sent("host_command");
  assert.deepEqual([open.resumedFrom, session(a, open.session).resumedFrom], ["elsewhere", "elsewhere"]);
});

test("a wake of an ended worker goes on from its last tab", () => {
  const a = resumed();
  says(a, "second", 1, { type: "ended", reason: "normal", stranded: false, evidence: null });
  a.run("agents_wake", { agentId: a.worker });
  const [open] = a.sent("host_command");
  assert.deepEqual([open.resumedFrom, session(a, open.session).resumedFrom], ["second", a.worker]);
});

// ─── The next tab ────────────────────────────────────────────────────────────

test("what belonged to a tab is gone with it, and what belongs to the worker stays", () => {
  const a = Account.team();
  a.online("h", RECENT);
  const { worker, orchestrator } = a;
  /** Every field that is about a tab, for both sessions, so that those of the other one have to stay. */
  const fill = id => {
    a.ready(id);
    a.prompt(id, `first of ${id}`);
    a.must({ type: "unresolved", key: a.delivery().key });
    a.must({ type: "settle", settle: { ...a.state.unresolved.at(-1).key, action: "read" } });
    a.must({ type: "taken", key: key(id, id) });
    a.must({ type: "composer_refusal", session: id, refused: true });
    a.must({ type: "tab_hold", state: "held", key: { session: id, hold: "x" } });
    a.must({ type: "clear", clear: { session: id, hold: "x" } });
    a.must({ type: "tab_hold", state: "dirty", key: { session: id, attempt: "x" } });
    a.must({ type: "clear_failed", key: { session: id, attempt: "x" } });
    a.must({ type: "renamed", session: id, count: 3, label: "Bob" });
    const turn = a.tell(id, { type: "working" });
    a.run("agents_cancel", { agentId: id });
    a.tell(id, { type: "blocked", on: "permission", record: "sub" });
    a.tell(id, { type: "reported", turn, state: "done", summary: "s" });
  };
  // The other way round, the orchestrator would first be told of the worker.
  fill(orchestrator);
  fill(worker);
  const at = [worker, orchestrator];
  const patch = { lastTurn: 1, activeSince: 1, unexplained: { turn: "t", eventId: "e", run: "r" }, awaitingSubagents: new Map([["t", 1]]) };
  a.state = { ...a.state,
    sessions: new Map([...a.state.sessions].map(([id, value]) => [id, { ...value, ...patch }])),
    origins: new Map(at.map(id => [id, { key: key(id), quiet: false, requestId: "r", turn: "t" }])),
    endedTurns: new Map(at.map(id => [id, new Map([["t", "completed"]])])),
  };
  a.prompt(worker, "later");
  a.prompt(orchestrator, "later");
  a.state = { ...a.state,
    sessions: new Map([...a.state.sessions].map(([id, value]) => [id, { ...value, ready: true }])), mailbox: a.state.mailbox.map(mail => ({ ...mail, seen: { session: mail.target.session ?? orchestrator, sequence: 9 } })) };
  const sessionsIn = state => ({
    doubts: [...state.doubts.values()], uncleared: state.uncleared.map(({ key }) => key), stops: state.stops.map(({ stop }) => stop),
    pendingSettles: state.pendingSettles, pendingClears: state.pendingClears, pendingConfirmations: state.pendingConfirmations,
    unplaced: [...state.unplaced.values()].map(({ key }) => key), origins: [...state.origins.values()].map(({ key }) => key),
    seen: state.mailbox.flatMap(({ seen }) => seen ?? []),
    refusals: [...state.refusals.keys()].map(session => ({ session })), failedClears: [...state.failedClears.keys()].map(session => ({ session })),
    clearSeqs: [...state.clearSeqs.keys()].map(session => ({ session })),
    endedTurns: [...state.endedTurns.keys()].map(session => ({ session })),
  });
  const holders = () => Object.fromEntries(Object.entries(sessionsIn(a.state)).map(([field, of]) => [field, [...new Set(of.map(({ session }) => session))].sort()]));
  for (const [field, of] of Object.entries(holders())) assert.deepEqual(of, [...at].sort(), `${field} is filled for both`);

  const { opening: _opening, done: _done, parkAt: _parkAt, lastTurn: _lastTurn, activeSince: _activeSince, silence: _silence, unexplained: _unexplained, ...old } = session(a, worker);
  next(a, worker, "second");
  for (const [field, of] of Object.entries(holders())) assert.deepEqual(of, [orchestrator], field);
  const now = session(a, worker);
  assert.equal(a.state.mailbox.filter(({ text }) => text === "later").length, 2, "the prompts wait for the next tab");
  assert.deepEqual(now, {
    ...old, tabs: [worker, "second"], sequence: 0, ready: false, activeTurn: null, awaitingSubagents: new Map(), blocks: new Map(), renamesTaken: 0,
  });
  assert.deepEqual(Object.keys(now).filter(name => now[name] === undefined), []);
  assert.deepEqual([now.name, now.report.summary, now.assignment.projectId], ["Bob", "s", a.projectId]);
  assert.equal(says(a, "second", 1, { type: "ready" }), true, "its numbers begin at 1 again");
});

test("a handover needs the current tab of the orchestrator, even when the first tab names the worker", () => {
  const a = Account.team();
  const args = { projectId: a.projectId, session: a.worker };
  const tab = next(a, a.orchestrator, "second");
  for (const caller of [{ host: "h", tab: a.orchestrator }, { host: "elsewhere", tab }]) {
    a.caller = caller;
    assert.equal(a.run("projects_orchestrate", args), false);
    assert.equal(a.refused, "forbidden");
  }
  a.caller = { host: "h", tab };
  assert.equal(a.run("projects_orchestrate", args), true);
  assert.equal(a.state.projects.get(a.projectId).orchestrator.session, a.worker);
});
