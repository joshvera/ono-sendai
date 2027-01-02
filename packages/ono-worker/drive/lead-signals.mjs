import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { restored } from "ono-otp/restart";
import { empty } from "ono-otp/transition";
import { Account, completed } from "../../ono-otp/test/helpers.mjs";
import { Machine } from "../src/machine.ts";
import { Store } from "../src/store.ts";

// Only the Durable Object storage API is adapted. A reload discards both Machine and Store.
function fixture(run, { stale = false, legacy = false, foreign = false, ...options } = {}) {
  const db = new DatabaseSync(":memory:");
  const storage = {
    sql: { exec(query, ...args) {
      if (/^\s*CREATE/.test(query)) return db.exec(query);
      const rows = db.prepare(query).all(...args);
      return Object.assign(rows, { toArray: () => rows });
    } },
    transactionSync(work) {
      db.exec("BEGIN");
      try {
        work();
        db.exec("COMMIT");
      } catch (error) {
        db.exec("ROLLBACK");
        throw error;
      }
    },
    setAlarm() {}, // The fixture advances time and fires alarms itself.
  };
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const replacement = a.open(projectId);
  const other = a.open(projectId);
  const elsewhere = a.project("Elsewhere");
  const target = { leadOf: projectId, lead: "research" };
  const project = {
    ...a.state.projects.get(projectId),
    workerRoles: { eng: "Engineering", research: "Research" },
    roleBindings: { eng: orchestrator },
    team: { orchestrator: "eng", leads: {
      eng: { vacantSince: null, toldVacant: false }, research: { vacantSince: 1, toldVacant: false },
    } },
  };
  // Simulate an old writer moving the worker and leaving its subscription behind.
  if (stale) a.command({ name: "projects_move", args: { sessions: [worker], projectId: elsewhere } });
  const links = new Map([["link", { id: "link", worker, target, ...options, createdAt: 0, updatedAt: 0 }]]);
  if (legacy) links.set("default", {
    id: "default", worker, target: { orchestratorOf: projectId }, createdAt: 0, updatedAt: 0,
  });
  const observer = foreign && { orchestratorOf: a.project("Observer") };
  if (observer) links.set("foreign", { id: "foreign", worker, target: observer, createdAt: 0, updatedAt: 0 });
  const seed = {
    ...a.state,
    projects: new Map(a.state.projects).set(projectId, project),
    sessions: new Map(a.state.sessions).set(worker, {
      ...a.state.sessions.get(worker), belongs: { project: projectId, lead: target.lead },
    }),
    supervisions: links,
  };
  mock.timers.enable({ apis: ["Date"], now: a.clock });
  try {
    new Store(storage).commit(empty, seed, { fired: false, asked: [] });
    let machine;
    const reload = () => { machine = new Machine(new Store(storage)); };
    reload();
    const state = () => machine.state;
    const deliveries = [];
    const inputs = new Map();
    function apply(input) {
      const result = machine.apply(input, ({ effects }) => {
        if (input.type === "event") {
          const { session, id } = input.event;
          assert.deepEqual(effects.filter(e => e.type === "ack_event"), [{ type: "ack_event", session, id }]);
        }
        for (const effect of effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      if (!result.ok) throw new Error(JSON.stringify({ input, error: result.error }));
    }
    const command = (name, args) => apply({ type: "command", caller: "viewer", command: { name, args } });
    const bind = session => command("projects_role", { projectId, role: "research", session });
    const event = (session, event) => {
      const sequence = state().sessions.get(session).sequence + 1;
      const id = session + "." + sequence;
      inputs.set(id, { type: "event", event: { id, session, sequence, event } });
      apply(inputs.get(id));
      return id;
    };
    const ready = session => event(session, { type: "ready" });
    function giveUp(session, events) {
      for (let attempt = 0; attempt < 2; attempt++) {
        ready(session);
        const [{ key, mail }] = state().inFlight;
        assert.deepEqual(mail.source.events, events);
        apply({ type: "unresolved", key });
      }
      assert.equal(state().unresolved.length, 1);
    }
    const ack = key => apply({ type: "reply", key, result: { type: "delivered" } });
    const targets = () => state().mailbox.filter(m => m.source.type === "signal").map(m => m.target);
    run({ elsewhere, projectId, orchestrator, worker, replacement, other, target, state, reload, deliveries, apply, command,
      bind, event, ready, ack, targets, observer, giveUp, replay: id => apply(inputs.get(id)) });
    const waiting = targets();
    return {
      lead: waiting.filter(t => "leadOf" in t).length,
      project: waiting.filter(t => "orchestratorOf" in t).length,
      named: waiting.filter(t => "session" in t).length,
      delivered: deliveries.length,
    };
  } finally {
    mock.timers.reset();
    db.close();
  }
}

const ended = { type: "ended", reason: "normal", stranded: false, evidence: null };
const blocked = { type: "blocked", record: null, on: "permission" };

function restoredLead(awake) {
  return fixture(({ worker, projectId, target, other, replacement, state, command, apply, reload, event, targets }) => {
    const open = result => {
      const [{ request, session }] = state().pendingHostCommands.values();
      apply({ type: "host_result", request, session, result });
      reload();
      return session;
    };
    event(worker, ended);
    command("agents_wake", { agentId: worker });
    const [first] = state().pendingHostCommands.values();
    command("projects_role", { projectId, role: "eng", session: first.session });
    open({ type: "failed", reason: "no" });
    const project = () => state().projects.get(projectId);
    assert.equal(project().lastHolders.eng, worker);
    let successor;
    if (awake) {
      command("agents_wake", { agentId: worker });
      successor = open({ type: "ok" });
      command("agents_supervise", { worker: successor, supervisor: other });
    }
    apply({ type: "restart", session: worker });
    if (!awake) successor = open({ type: "ok" });
    reload();
    const session = state().sessions.get(successor);
    assert.equal(project().roleBindings?.eng, awake ? undefined : successor);
    assert.deepEqual(project().orchestrator, awake ? "vacant" : { session: successor });
    assert.equal(project().lastHolders?.eng, awake ? worker : undefined);
    assert.deepEqual(session.belongs, awake ? { project: projectId, lead: "research" } : undefined);
    const answer = restored(state(), worker);
    if (awake) {
      assert.match(answer.error, /belongs to "research"/);
      assert.match(answer.error, /projects_role.*"eng"/);
    } else assert.equal(answer.error, null);
    const listeners = [...state().supervisions.values()].filter(link => link.worker === successor);
    const expected = awake ? [target, { session: other }] : [];
    assert.deepEqual(listeners.map(link => link.target), expected);
    event(successor, completed("restored"));
    assert.deepEqual(targets(), expected);
    event(successor, blocked);
    assert.deepEqual(targets(), [...expected, ...expected]);
    if (awake) {
      command("projects_role", { projectId, role: "eng", session: replacement, expectedSession: null });
      reload();
      assert.equal(project().roleBindings.eng, replacement);
      assert.deepEqual(state().sessions.get(successor).belongs, session.belongs);
    }
  });
}

function manualRead(same) {
  return fixture(({ worker, other, replacement, target, state, apply, command, event, bind, ready, ack, reload, deliveries, targets, giveUp }) => {
    command("agents_supervise", { worker, supervisor: other });
    const id = event(worker, blocked);
    giveUp(other, [id]);
    apply({ type: "settle", settle: { ...state().unresolved[0].key, action: "read" } });
    reload();
    assert.deepEqual(targets(), [target]);
    const reader = same ? other : replacement;
    bind(reader);
    ready(reader);
    assert.deepEqual(deliveries.map(d => d.session), same ? [other, other] : [other, other, replacement]);
    if (!same) {
      const [{ key, mail }] = state().inFlight;
      assert.deepEqual(mail.source.events, [id]);
      ack(key);
    }
    reload();
    assert.deepEqual(targets(), []);
  });
}

// Only the named signal is still in the decision after the role moves. A late host
// answer, unlike the manual read, confirms both signals from the original wake.
function partialRead(late) {
  return fixture(({ worker, other, replacement, target, state, apply, command, event, bind, ready, ack, reload, deliveries, targets, giveUp }) => {
    bind(other);
    command("agents_supervise", { worker: replacement, supervisor: other });
    const role = event(worker, blocked);
    const named = event(replacement, blocked);
    giveUp(other, [role, named]);
    bind(replacement);
    const [{ key, mail }] = state().unresolved;
    assert.deepEqual(mail.source.events, [named]);
    apply({ type: "settle", settle: { ...key, action: "read" } });
    reload();
    if (late) ack(key);
    assert.deepEqual(targets(), [target]);
    bind(other);
    ready(other);
    assert.equal(deliveries.length, late ? 2 : 3);
    if (!late) {
      assert.deepEqual(state().inFlight[0].mail.source.events, [role]);
      ack(state().inFlight[0].key);
    }
    assert.deepEqual(targets(), []);
  });
}

function explanation(late, named) {
  return fixture(({ orchestrator, projectId, replacement, bind, command, state, event, ready, ack, reload, deliveries, targets }) => {
    bind(replacement);
    if (named) command("agents_supervise", { worker: replacement, supervisor: orchestrator });
    if (late) ready(orchestrator);
    const failure = event(replacement, { ...completed("error"), outcome: "errored" });
    assert.deepEqual(targets(), [{ orchestratorOf: projectId }]);
    if (late) {
      assert.deepEqual(state().inFlight[0].mail.source.events, [failure]);
      ack(state().inFlight[0].key);
    }
    reload();
    const cause = event(replacement, { type: "failure_explained", turn: "error",
      cause: { type: "usage_limit", resets_at: 1_798_138_528 } });
    reload();
    assert.deepEqual(targets(), [{ orchestratorOf: projectId }]);
    ready(orchestrator);
    assert.deepEqual(deliveries.map(d => d.session), late ? [orchestrator, orchestrator] : [orchestrator]);
    assert.match(deliveries.at(-1).text, /usage limit/);
    const [{ key, mail }] = state().inFlight;
    assert.deepEqual(mail.source.events, [late ? cause : failure]);
    ack(key);
    reload();
    assert.deepEqual(targets(), []);
  });
}

export const cases = {
  fresh_lead: () => restoredLead(false),
  awake_member: () => restoredLead(true),
  partial_read: () => partialRead(false),
  late_receipt: () => partialRead(true),
  manual_read: () => manualRead(true),
  different_reader: () => manualRead(false),
  late_cause: () => explanation(true, false),
  named_cause: () => explanation(true, true),
  early_cause: () => explanation(false, false),
  awake_unaffiliated() {
    return fixture(({ orchestrator, other, projectId, command, state, event, apply, reload, targets }) => {
      event(orchestrator, ended);
      command("agents_wake", { agentId: orchestrator });
      const [{ request, session }] = state().pendingHostCommands.values();
      apply({ type: "host_result", request, session, result: { type: "ok" } });
      command("agents_supervise", { worker: session, supervisor: other });
      reload();
      apply({ type: "restart", session: orchestrator });
      reload();
      assert.equal(state().projects.get(projectId).roleBindings.eng, session);
      const watchers = [...state().supervisions.values()].filter(link => link.worker === session);
      assert.deepEqual(watchers.map(link => link.target), [{ session: other }]);
      event(session, completed("back"));
      assert.deepEqual(targets(), [{ session: other }]);
    });
  },
  return_move() {
    return fixture(({ worker, projectId, observer, other, command, state, event, reload, targets }) => {
      command("agents_supervise", { worker, supervisor: other });
      command("projects_move", { sessions: [worker], projectId });
      reload();
      event(worker, blocked);
      assert.deepEqual(targets(), [observer, { orchestratorOf: projectId }, { session: other }]);
      assert.equal(state().sessions.get(worker).belongs, undefined);
      assert.equal(state().supervisions.has("link"), false);
    }, { stale: true, foreign: true });
  },
  vacancy() {
    return fixture(({ worker, orchestrator, replacement, other, target, state, reload, deliveries, apply, bind, event, ready, ack, targets, replay }) => {
      ready(orchestrator);
      const id = event(worker, completed("finished"));
      mock.timers.tick(60_000);
      reload();
      replay(id);
      apply({ type: "alarm" });
      ready(replacement);
      assert.deepEqual(targets(), [target]);
      assert.deepEqual(deliveries, []);
      bind(replacement);
      assert.deepEqual(deliveries.map(d => d.session), [replacement]);
      const [{ key, mail }] = state().inFlight;
      assert.deepEqual(mail.source.events, [id]);
      ack(key);
      reload();
      assert.deepEqual(targets(), []);
      assert.equal(state().sessions.get(worker).done.read, true);
      replay(id);
      assert.deepEqual(targets(), []);
      assert.equal(state().sessions.get(worker).done.read, true);
      ack(key); // Replay of a host reply after a lost confirmation.
      ready(replacement);
      bind(other);
      ready(other);
      assert.equal(deliveries.length, 1);
    });
  },
  old_default() {
    return fixture(({ worker, orchestrator, target, event, ready, command, targets, deliveries, reload }) => {
      ready(orchestrator);
      event(worker, blocked);
      assert.deepEqual(targets(), [target]);
      command("agents_unsupervise", { supervisionId: "link" });
      reload();
      event(worker, completed("now muted"));
      event(worker, { ...completed("late"), outcome: "errored" });
      event(worker, { type: "failure_explained", turn: "late", cause: { type: "usage_limit", resets_at: 1_798_138_528 } });
      assert.deepEqual(deliveries, []);
      assert.deepEqual(targets(), []);
    }, { legacy: true });
  },
  trouble() {
    return fixture(({ projectId, replacement, state, bind, event, targets }) => {
      bind(replacement);
      event(replacement, completed("normal"));
      assert.deepEqual(targets(), []);
      event(replacement, blocked);
      assert.deepEqual(targets(), [{ orchestratorOf: projectId }]);
      assert.equal([...state().supervisions.values()].some(s => s.worker === replacement), false);
    });
  },
  own_report() {
    return fixture(({ worker, bind, event, targets }) => {
      event(worker, completed("mine"));
      bind(worker);
      assert.deepEqual(targets(), []);
    });
  },
  named() {
    return fixture(({ worker, replacement, other, target, bind, event, command, targets, ready, deliveries, ack, state, reload }) => {
      command("agents_supervise", { worker, supervisor: other });
      event(worker, completed("both"));
      assert.deepEqual(targets(), [target, { session: other }]);
      mock.timers.tick(60_000);
      ready(other);
      assert.deepEqual(deliveries.map(d => d.session), [other]);
      ack(state().inFlight[0].key);
      reload();
      assert.deepEqual(targets(), [target]);
      bind(replacement);
      ready(replacement);
      assert.deepEqual(deliveries.map(d => d.session), [other, replacement]);
      ack(state().inFlight[0].key);
      assert.deepEqual(targets(), []);
      bind(other);
      event(worker, completed("both again"));
      assert.deepEqual(targets(), [target]);
    });
  },
  known_reader() {
    return fixture(({ worker, other, bind, event, command, targets, ready, deliveries, ack, state, reload }) => {
      command("agents_supervise", { worker, supervisor: other });
      event(worker, blocked);
      ready(other);
      ack(state().inFlight[0].key);
      reload();
      bind(other);
      ready(other);
      assert.deepEqual(targets(), []);
      assert.equal(deliveries.length, 1);
    });
  },
  muted() {
    return fixture(({ worker, other, event, command, reload, targets }) => {
      command("agents_unsupervise", { worker });
      reload();
      event(worker, completed("muted"));
      event(worker, blocked);
      assert.deepEqual(targets(), []);
      command("agents_supervise", { worker, supervisor: other });
      event(worker, completed("named only"));
      assert.deepEqual(targets(), [{ session: other }]);
    });
  },
  archived_failure() {
    return fixture(({ projectId, orchestrator, replacement, other, bind, event, targets, command, ready, reload, deliveries }) => {
      bind(replacement);
      command("agents_unsupervise", { worker: replacement });
      command("projects_update", { projectId, archived: true });
      event(replacement, { ...completed("error"), outcome: "errored" });
      reload();
      ready(orchestrator);
      assert.deepEqual(deliveries, []);
      assert.deepEqual(targets(), [{ orchestratorOf: projectId }]);
      command("projects_update", { projectId, archived: false });
      assert.deepEqual(deliveries.map(d => d.session), [orchestrator]);
      bind(other);
      event(replacement, completed("now a worker"));
      assert.equal(targets().length, 2);
    });
  },
  moved() {
    return fixture(({ worker, elsewhere, target, command, event, reload, targets, state }) => {
      event(worker, completed("before move"));
      command("projects_move", { sessions: [worker], projectId: elsewhere });
      reload();
      event(worker, blocked);
      assert.deepEqual(targets(), [target, { orchestratorOf: elsewhere }]);
      assert.equal(state().sessions.get(worker).belongs, undefined);
      assert.equal(state().supervisions.has("link"), false);
    });
  },
  stale_link() {
    return fixture(({ worker, replacement, bind, event, reload, targets }) => {
      bind(replacement);
      event(worker, blocked);
      reload();
      assert.deepEqual(targets(), []);
    }, { stale: true });
  },
  handover() {
    return fixture(({ worker, other, replacement, target, bind, event, ready, giveUp, state, targets, reload, ack, deliveries }) => {
      bind(other);
      const id = event(worker, blocked);
      giveUp(other, [id]);
      bind(replacement);
      reload();
      assert.equal(state().unresolved.length, 0);
      assert.deepEqual(targets(), [target]);
      ready(replacement);
      assert.deepEqual(deliveries.map(d => d.session), [other, other, replacement]);
      const [{ key, mail }] = state().inFlight;
      assert.deepEqual(mail.source.events, [id]);
      ack(key);
      reload();
      assert.deepEqual(targets(), []);
    });
  },
  inherited() {
    return fixture(({ worker, other, target, command, event, reload, targets, state }) => {
      command("agents_supervise", { worker, supervisor: other, on: ["completed"], once: true });
      event(worker, completed("one"));
      event(other, ended);
      reload();
      assert.deepEqual(targets(), [target]); // Even a consumed subscription can have waiting mail.
      assert.equal(state().supervisions.size, 1);
    }, { on: ["blocked"] });
  },
  union() {
    return fixture(({ worker, other, target, command, event, reload, targets, state }) => {
      command("agents_supervise", { worker, supervisor: other, on: ["completed"], once: true });
      event(other, ended);
      reload();
      assert.equal(state().supervisions.size, 1);
      event(worker, completed("first"));
      event(worker, blocked);
      assert.deepEqual(targets(), [target, target]);
    }, { on: ["blocked"], once: true });
  },
  ended_observer() {
    return fixture(({ replacement, other, bind, command, event, targets, state }) => {
      bind(replacement);
      command("agents_supervise", { worker: replacement, supervisor: other });
      event(other, ended);
      assert.equal([...state().supervisions.values()].some(s => s.worker === replacement), false);
      event(replacement, completed("lead"));
      assert.deepEqual(targets(), []);
    });
  },
  failed_wake() {
    return fixture(({ worker, target, command, apply, event, reload, targets, state }) => {
      event(worker, ended);
      command("agents_wake", { agentId: worker });
      const [first] = state().pendingHostCommands.values();
      apply({ type: "host_result", request: first.request, session: first.session, result: { type: "failed", reason: "no" } });
      reload();
      assert.equal(state().sessions.has(first.session), false);
      command("agents_wake", { agentId: worker });
      const [retry] = state().pendingHostCommands.values();
      apply({ type: "host_result", request: retry.request, session: retry.session, result: { type: "ok" } });
      reload();
      event(retry.session, completed("awake"));
      assert.deepEqual(targets(), [target]);
    });
  },
};
