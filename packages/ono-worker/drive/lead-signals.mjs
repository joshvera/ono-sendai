import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { empty } from "ono-otp/transition";
import { Account, completed } from "../../ono-otp/test/helpers.mjs";
import { Machine } from "../src/machine.ts";
import { Store } from "../src/store.ts";

// Only the Durable Object storage API is adapted. A reload discards both Machine and Store.
function fixture(run, { stale = false, legacy = false, ...options } = {}) {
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
    function apply(input) {
      const result = machine.apply(input, ({ effects }) => {
        for (const effect of effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      if (!result.ok) throw new Error(JSON.stringify({ input, error: result.error }));
    }
    const command = (name, args) => apply({ type: "command", caller: "viewer", command: { name, args } });
    const bind = session => command("projects_role", { projectId, role: "research", session });
    const event = (session, event) => {
      const sequence = state().sessions.get(session).sequence + 1;
      const id = session + "." + sequence;
      apply({ type: "event", event: { id, session, sequence, event } });
      return id;
    };
    const ready = session => event(session, { type: "ready" });
    const ack = key => apply({ type: "reply", key, result: { type: "delivered" } });
    const targets = () => state().mailbox.filter(m => m.source.type === "signal").map(m => m.target);
    run({ elsewhere, projectId, orchestrator, worker, replacement, other, target, state, reload, deliveries, apply, command,
      bind, event, ready, ack, targets });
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

export const cases = {
  vacancy() {
    return fixture(({ worker, orchestrator, replacement, other, target, state, reload, deliveries, apply, bind, event, ready, ack, targets }) => {
      ready(orchestrator);
      const id = event(worker, completed("finished"));
      mock.timers.tick(60_000);
      reload();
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
    return fixture(({ worker, other, replacement, target, bind, event, ready, apply, state, targets, reload, ack, deliveries }) => {
      bind(other);
      const id = event(worker, blocked);
      for (let attempt = 0; attempt < 2; attempt++) {
        ready(other);
        apply({ type: "unresolved", key: state().inFlight[0].key });
      }
      assert.equal(state().unresolved.length, 1);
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
