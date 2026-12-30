// RFD 0004, "Plain completions gather". What specs/wake-batching.spock cannot state is here: the exact time, prompts and timers, kinds of
// signals that it does not have, and one alarm for all that ono-otp waits for.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Account, completed } from "./helpers.mjs";

const SECOND = 1_000;
const WINDOW = 60 * SECOND;
const failed = turn => ({ ...completed(turn), outcome: "errored" });
const blocked = { type: "blocked", on: "permission", record: null };

/** Time stands still unless a test moves it. The orchestrator is busy until it says that it is ready. */
function team({ workers = 1, idle = false } = {}) {
  const a = Account.team();
  a.workers = [a.worker, ...Array.from({ length: workers - 1 }, () => a.open(a.projectId))];
  a.tick = 0;
  a.start = a.clock;
  a.given.length = 0;
  if (idle) a.ready(a.orchestrator);
  return a;
}
/** To this many milliseconds after the start, with every alarm on the way. */
const until = (a, at) => a.pass((a.start + at - a.clock) / 60_000);
const alarmIn = a => a.alarmAt - a.start;
const wakeOf = (a, session = a.orchestrator) =>
  a.state.inFlight.find(({ key, mail }) => key.session === session && mail.source.type === "wake");
const answer = (a, session) => a.answer(wakeOf(a, session).key, { type: "delivered" });
const giveUp = (a, session) => a.must({ type: "unresolved", key: wakeOf(a, session).key });

// ─── When ────────────────────────────────────────────────────────────────────

test("a plain completion wakes an idle orchestrator after exactly 60 seconds", () => {
  const a = team({ idle: true });
  a.tell(a.worker, completed("one"));
  assert.deepEqual(a.sent("deliver"), []);
  assert.equal(alarmIn(a), WINDOW);
  a.clock = a.start + WINDOW - 1;
  a.must({ type: "alarm" });
  assert.deepEqual(a.given, [], "a millisecond before");
  assert.equal(alarmIn(a), WINDOW);
  a.clock = a.start + WINDOW;
  a.must({ type: "alarm" });
  assert.match(a.delivery().text, /\nturn one completed$/);
});

test("completions of a worker that goes on are told with the first, and one of another worker comes along", () => {
  const a = team({ workers: 2, idle: true });
  for (const at of [0, 20, 40]) {
    until(a, at * SECOND);
    a.tell(a.worker, completed(`t${at}`));
  }
  until(a, 50 * SECOND);
  a.tell(a.workers[1], completed("other"));
  until(a, WINDOW - 1);
  assert.deepEqual(a.given, []);
  until(a, WINDOW);
  assert.equal(a.given.length, 1);
  assert.match(a.given[0], /2 agents\n.*turns t0, t20, t40 completed\n.*turn other completed$/);
  answer(a);
  a.ready(a.orchestrator);
  a.pass(10);
  assert.equal(a.given.length, 1);
});

test("a busy orchestrator causes no alarm, and is told as soon as it is ready", () => {
  const a = team();
  const { alarmAt } = a;
  a.tell(a.worker, completed("one"));
  assert.equal(a.alarmAt, alarmAt);
  a.pass(10);
  assert.deepEqual(a.given, []);
  a.ready(a.orchestrator);
  assert.match(a.delivery().text, /\nturn one completed$/);
});

test("a completion that has been read wakes nobody, and one that joined it is told when it would have been", () => {
  const a = team({ idle: true });
  a.tell(a.worker, completed("one"));
  until(a, 30 * SECOND);
  a.tell(a.worker, completed("two"));
  a.state = { ...a.state, records: new Map([["r", { worker: a.worker, turn: "one", expiresAt: a.clock + 10 * WINDOW }]]) };
  a.must({ type: "received", session: a.orchestrator, record: "r" });
  until(a, WINDOW);
  assert.equal(a.given.length, 1);
  assert.match(a.given[0], /\nturn two completed$/);
});

// ─── What else waits ─────────────────────────────────────────────────────────

for (const [what, event] of [
  ["a question", { ...completed("urgent"), asked: true }],
  ["subagents that still run", { ...completed("urgent"), subagents: 2 }],
  ["subagents that are unknown", { ...completed("urgent"), subagents: "unknown" }],
  ["background jobs", { type: "resting", turn: "urgent" }],
  ["a failure", failed("urgent")],
  ["a block", blocked],
  ["a crash", { type: "ended", reason: "crashed", stranded: false, evidence: null }],
]) {
  test(`${what} is told at once, with a completion of the same worker that is young`, () => {
    for (const isFirst of [true, false]) {
      const a = team({ idle: true });
      if (!isFirst) a.tell(a.worker, completed("plain"));
      assert.deepEqual(a.given, []);
      a.tell(a.worker, event);
      assert.equal(a.given.length, 1, `first: ${isFirst}`);
      assert.equal(/turn plain completed/.test(a.given[0]), !isFirst);
    }
  });
}

test("a plain completion after a question that waits is part of its message and goes with it", () => {
  const a = team();
  a.tell(a.worker, { ...completed("asks"), asked: true });
  a.tell(a.worker, completed("plain"));
  assert.equal(a.state.mailbox.length, 1);
  a.ready(a.orchestrator);
  assert.match(a.delivery().text, /\nturn asks completed \(asked a question\)\nturn plain completed$/);
});

test("a plain completion that is left of such a message still waits", () => {
  const a = team({ idle: true });
  a.tell(a.worker, { ...completed("asks"), asked: true });
  a.tell(a.worker, completed("plain"));
  answer(a);
  a.ready(a.orchestrator);
  assert.equal(a.given.length, 1);
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW);
  assert.match(a.given[1], /\nturn plain completed$/);
});

test("a worker that is silent, a prompt that is stuck and one that waits are told at once, with a young completion", () => {
  const cases = {
    silent: { minutes: 30, begin: a => a.tell(a.worker, { type: "working" }) },
    stuck: {
      minutes: 5,
      begin: a => {
        a.must({ type: "composer_refusal", session: a.worker, refused: true });
        a.prompt(a.worker, "stuck");
      },
    },
    waiting: {
      minutes: 20,
      begin: a => {
        a.tell(a.worker, { type: "working" });
        a.prompt(a.worker, "waits");
      },
    },
  };
  for (const [kind, { minutes, begin }] of Object.entries(cases)) {
    const a = team({ workers: 2, idle: true });
    begin(a);
    until(a, minutes * 60 * SECOND - 10 * SECOND);
    assert.deepEqual(a.given, [], kind);
    a.tell(a.workers[1], completed("young"));
    until(a, minutes * 60 * SECOND);
    assert.equal(a.given.length, 1, kind);
    assert.match(a.given[0], new RegExp(`^\\[Supervision: ${kind}, completed\\] 2 agents\n- ${kind} `));
    assert.match(a.given[0], /turn young completed/);
  }
});

test("a young completion does not wait for the window of a held failure next to it", () => {
  const a = team({ workers: 2, idle: true });
  a.tell(a.worker, failed("1"));
  answer(a);
  a.ready(a.orchestrator);
  a.tell(a.worker, failed("2"));
  const [{ until: end }] = a.state.windows.values();
  a.tell(a.workers[1], completed("plain"));
  assert.equal(a.given.length, 1);
  assert.equal(alarmIn(a), WINDOW);
  assert.ok(end > a.alarmAt);
  until(a, WINDOW);
  assert.equal(a.given.length, 2);
  assert.match(a.given[1], /^\[Supervision: failed, completed\] 2 agents\n- completed .*\n- failed .*turn 2 failed/);
});

test("in a full wake a completion that is due and a question go before older ones that are young", () => {
  const a = team({ workers: 10 });
  const [first, asks, ...rest] = a.workers;
  a.tell(first, completed("due"));
  until(a, 30 * SECOND);
  for (const worker of rest) a.tell(worker, completed("young"));
  a.tell(asks, { ...completed("asks"), asked: true });
  until(a, WINDOW);
  a.ready(a.orchestrator);
  const lines = a.delivery().text.split("\n").filter(line => line.startsWith("- "));
  assert.equal(lines.length, 8);
  assert.match(lines[0], /turn due completed$/);
  assert.match(lines[1], /turn asks completed/);
});

// ─── Prompts and timers ──────────────────────────────────────────────────────

const setTimer = (a, minutes) => a.command({
  name: "projects_timer_set", args: { projectId: a.projectId, name: "look", minutes, note: "look" },
});

for (const [what, send] of [
  ["a prompt", a => a.prompt(a.orchestrator, "look")],
  ["a timer", a => until(a, WINDOW)],
]) {
  test(`${what} for the orchestrator passes a young completion`, () => {
    const a = team({ idle: true });
    if (what === "a timer") {
      setTimer(a, 1);
      until(a, 50 * SECOND);
    }
    a.tell(a.worker, completed("one"));
    send(a);
    assert.equal(a.given.length, 1);
    assert.match(a.given[0], /look/);
    assert.doesNotMatch(a.given[0], /turn one/);
    assert.equal(a.state.mailbox.filter(({ source }) => source.type === "signal").length, 1);
  });
}

test("a completion that is due when its reader is ready goes before a prompt that came in its window", () => {
  const a = team();
  a.tell(a.worker, completed("one"));
  until(a, 30 * SECOND);
  a.prompt(a.orchestrator, "work");
  until(a, 70 * SECOND);
  a.ready(a.orchestrator);
  assert.match(a.delivery().text, /\nturn one completed$/);
  answer(a);
  a.ready(a.orchestrator);
  assert.equal(a.delivery().text, "work");
});

test("the same prompt goes first if the completion is still young", () => {
  const a = team();
  a.tell(a.worker, completed("one"));
  until(a, 30 * SECOND);
  a.prompt(a.orchestrator, "work");
  until(a, 50 * SECOND);
  a.ready(a.orchestrator);
  assert.equal(a.delivery().text, "work");
});

// ─── One alarm for everything ────────────────────────────────────────────────

test("an alarm for a prompt that is being typed comes first, and asks for the end of the window again", () => {
  const a = team({ workers: 2, idle: true });
  a.tell(a.worker, completed("one"));
  until(a, 10 * SECOND);
  a.ready(a.workers[1]);
  a.prompt(a.workers[1], "typed");
  const { key } = a.delivery();
  a.busy(key, "typing");
  assert.equal(alarmIn(a), 21 * SECOND);
  a.clock = a.alarmAt;
  a.must({ type: "alarm" });
  assert.equal(alarmIn(a), WINDOW);
  // The alarm has asked about the prompt again. It is still being typed, and the window ends sooner than the next question.
  a.clock = a.start + 55 * SECOND;
  a.busy(key, "typing");
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW);
  assert.ok(a.given.some(text => /\nturn one completed$/.test(text)));
});

for (const isRoleFirst of [true, false]) {
  test(`of two idle readers each is told when its own window ends, the ${isRoleFirst ? "role" : "named one"} first`, () => {
    const a = team();
    const named = a.open(null);
    const loner = a.open(null);
    a.command({ name: "agents_supervise", args: { worker: loner, supervisor: named } });
    a.given.length = 0;
    const [early, late] = isRoleFirst ? [a.worker, loner] : [loner, a.worker];
    const [first, second] = isRoleFirst ? [a.orchestrator, named] : [named, a.orchestrator];
    a.tell(early, completed("early"));
    until(a, 20 * SECOND);
    a.tell(late, completed("late"));
    // No alarm was asked for yet, so the last to get ready must not hide what the other needs.
    a.ready(second);
    a.ready(first);
    assert.equal(alarmIn(a), WINDOW);
    until(a, WINDOW);
    assert.deepEqual([a.given.length, wakeOf(a, first)?.key.session, wakeOf(a, second)], [1, first, undefined]);
    assert.equal(alarmIn(a), 80 * SECOND);
    answer(a, first);
    until(a, 80 * SECOND);
    assert.equal(a.given.length, 2);
    assert.equal(wakeOf(a, second).key.session, second);
  });
}

// ─── Faults ──────────────────────────────────────────────────────────────────

test("a wake that is given up on in the window does not begin it anew, and its completion is told again when it ends", () => {
  const a = team({ workers: 2, idle: true });
  a.tell(a.worker, completed("one"));
  until(a, 10 * SECOND);
  a.tell(a.workers[1], blocked);
  assert.match(a.given[0], /turn one completed/);
  until(a, 15 * SECOND);
  giveUp(a);
  a.tell(a.workers[1], { type: "unblocked", record: null });
  until(a, 20 * SECOND);
  a.ready(a.orchestrator);
  assert.equal(a.given.length, 1);
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW - 1);
  assert.equal(a.given.length, 1);
  until(a, WINDOW);
  assert.match(a.given[1], /\(again\)\nturn one completed$/);
});

test("what a person decides about causes no alarm, however long that takes, and is told at once after a release", () => {
  const a = team({ idle: true });
  a.tell(a.worker, completed("one"));
  for (let n = 0; n < 2; n++) {
    until(a, WINDOW + n);
    giveUp(a);
    a.ready(a.orchestrator);
  }
  assert.equal(a.state.unresolved.length, 1);
  assert.equal(a.given.length, 2);
  // pass() fails if an alarm comes again at once.
  a.pass(30);
  assert.equal(a.given.length, 2);
  a.must({ type: "settle", settle: { ...a.state.unresolved[0].key, action: "release" } });
  assert.match(a.delivery().text, /\nturn one completed$/);
  assert.doesNotMatch(a.delivery().text, /again/);
});

test("a release in the window leaves a completion as young as it was", () => {
  const a = team({ workers: 2 });
  a.tell(a.worker, completed("one"));
  // A block of another worker takes the completion along, twice.
  a.tell(a.workers[1], blocked);
  a.ready(a.orchestrator);
  giveUp(a);
  a.ready(a.orchestrator);
  assert.match(a.delivery().text, /\(again\)/);
  giveUp(a);
  a.tell(a.workers[1], { type: "unblocked", record: null });
  a.ready(a.orchestrator);
  const [{ key }] = a.state.unresolved;
  assert.ok(alarmIn(a) > 10 * WINDOW, "a person has to decide first");
  until(a, 30 * SECOND);
  a.must({ type: "settle", settle: { ...key, action: "release" } });
  assert.equal(a.given.length, 2);
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW);
  assert.equal(a.given.length, 3);
  assert.match(a.given[2], /\nturn one completed$/);
});

for (const [when, at] of [["in the window", 30], ["after it", 90]]) {
  test(`a completion of a worker that is being deleted causes no alarm, and is told in time if that fails ${when}`, () => {
    const a = team({ idle: true });
    a.command({ name: "agents_delete", args: { agentId: a.worker, mode: "archive" } });
    const [{ request }] = a.sent("host_command");
    a.tell(a.worker, completed("one"));
    assert.ok(alarmIn(a) > 10 * WINDOW, "no wake may tell it");
    until(a, at * SECOND);
    assert.deepEqual(a.given, []);
    a.must({ type: "host_result", request, session: a.worker, result: { type: "failed", code: "busy", message: "busy" } });
    until(a, Math.max(WINDOW, at * SECOND));
    assert.equal(a.given.length, 1);
    assert.match(a.given[0], /\nturn one completed$/);
  });
}

test("a handover in the window does not begin it anew", () => {
  const a = team({ idle: true });
  const next = a.open(a.projectId);
  a.ready(next);
  a.given.length = 0;
  a.tell(a.worker, completed("one"));
  until(a, 40 * SECOND);
  a.promote(a.projectId, next);
  assert.deepEqual(a.given, []);
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW);
  assert.equal(a.given.length, 1);
  assert.equal(wakeOf(a, next).key.session, next);
});

test("a host that was offline when the window ended has it told as soon as the tab is ready again", () => {
  const a = team({ idle: true });
  a.tell(a.worker, completed("one"));
  a.offline();
  a.pass(5);
  assert.deepEqual(a.given, []);
  a.online();
  if (!a.given.length) a.ready(a.orchestrator);
  assert.match(a.given[0], /\nturn one completed$/);
});

test("a completion that was stored before there were windows gets an alarm, though no time in the state has changed", () => {
  const a = team();
  a.tell(a.worker, completed("one"));
  // As the code before left it: the tab is ready, the state has the completion, and nobody has asked for anything.
  a.state = { ...a.state, sessions: new Map(a.state.sessions).set(a.orchestrator, { ...a.state.sessions.get(a.orchestrator), ready: true }) };
  a.alarmAt = Infinity;
  a.tell(a.open(null), { type: "working" });
  assert.equal(alarmIn(a), WINDOW);
  until(a, WINDOW);
  assert.match(a.given.at(-1), /\nturn one completed$/);
});
