import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { project } from "ono-otp/queries";
import { empty } from "ono-otp/transition";
import { projectTimerRemoval } from "../../ono-otp/src/lead-timer-removal.ts";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { Machine } from "../src/machine.ts";
import { Store } from "../src/store.ts";

// Use real timer commands, alarms and role changes. Only the prospective
// timer address and per-lead namespace need seeding before projection.
function seed() {
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const second = a.open(projectId);
  const third = a.open(projectId);
  const other = a.project("Other");
  const p = {
    ...a.state.projects.get(projectId),
    workerRoles: { eng: "Engineering", research: "Research" },
    roleBindings: { eng: orchestrator, research: worker },
    team: { orchestrator: "eng", leads: {
      eng: { vacantSince: null, toldVacant: false }, research: { vacantSince: null, toldVacant: false },
    } },
  };
  a.state = { ...a.state, projects: new Map(a.state.projects).set(projectId, p) };
  const origins = new Map();
  function run(name, lead, minutes = 10, id = projectId) {
    const note = "Check " + name;
    a.command({ name: "projects_timer_set", args: { projectId: id, name: "seed-" + origins.size, minutes, note } });
    const timer = [...a.state.timers.values()].at(-1);
    origins.set(timer.id, { name, lead });
    return timer.id;
  }
  function fire(name, lead) {
    a.command({ name: "projects_timer_set", args: { projectId, name, minutes: 1, note: "Check " + name } });
    const id = [...a.state.timers.values()].at(-1).id;
    a.pass(1);
    if (lead !== null) {
      const target = { leadOf: projectId, lead };
      a.state = { ...a.state, mailbox: a.state.mailbox.map(m => m.message === id ? { ...m, target } : m) };
    }
    return id;
  }
  function attempt(session) {
    a.ready(session);
    return a.delivery().key;
  }
  const bind = session => a.command({ name: "projects_role", args: { projectId, role: "research", session } });
  return { a, projectId, orchestrator, worker, second, third, other, origins, run, fire, attempt, bind };
}

// Only the Durable Object storage API is adapted. Each reload discards Machine and Store.
function fixture(setup, check) {
  const world = seed();
  const value = setup(world);
  const { a, projectId, origins, other } = world;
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
    setAlarm() {}, // The drive advances the clock explicitly.
  };
  mock.timers.enable({ apis: ["Date"], now: a.clock });
  try {
    const timers = new Map([...a.state.timers].map(([id, timer]) => [id, { ...timer, name: origins.get(id).name }]));
    new Store(storage).commit(empty, { ...a.state, timers }, { fired: false, asked: [] });
    const store = new Store(storage);
    const before = store.load();
    const foreign = project(before, { projectId: other }).value;
    const { team, ...legacy } = before.projects.get(projectId);
    const running = [...before.timers.values()].map(timer => ({ timer, lead: origins.get(timer.id).lead }));
    const rows = projectTimerRemoval({ ...before, running, projectId, orchestrator: team.orchestrator });
    // This is the disabled boundary. Supply a post-removal project in the
    // fixture, without calling a production team migration or rewriting mail twice.
    const projects = new Map(before.projects).set(projectId, legacy);
    store.commit(before, { ...before, projects, ...rows }, { fired: false, asked: [] });
    let machine;
    function reload() { machine = new Machine(new Store(storage)); }
    reload();
    const state = () => machine.state;
    const list = () => project(state(), { projectId }).value.timers;
    const deliveries = [];
    function apply(input) {
      const result = machine.apply(input, ({ effects }) => {
        for (const effect of effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      if (!result.ok) throw new Error(JSON.stringify({ input, error: result.error }));
      return result.value.response;
    }
    const command = (name, args) => apply({ type: "command", caller: "viewer", command: { name, args: { projectId, ...args } } });
    const cancel = name => command("projects_timer_cancel", { name }).status;
    const set = name => command("projects_timer_set", { name, minutes: 30, note: "replacement" }).replaced;
    const release = key => apply({ type: "settle", settle: { ...key, action: "release" } });
    const refuse = key => apply({ type: "reply", key, result: { type: "session_ended" } });
    function ready(session) {
      const sequence = state().sessions.get(session).sequence + 1;
      apply({ type: "event", event: { session, sequence, id: session + "." + sequence, event: { type: "ready" } } });
    }
    const alarm = () => { mock.timers.tick(600_000); apply({ type: "alarm" }); };
    check({ value, state, reload, list, deliveries, cancel, set, release, refuse, ready, alarm, apply, projectId });
    reload();
    assert.deepEqual(project(state(), { projectId: other }).value.timers, foreign.timers);
    const count = status => list().filter(t => t.state === status).length;
    return { running: count("running"), waiting: count("waiting"), unconfirmed: count("unconfirmed") };
  } finally {
    mock.timers.reset();
    db.close();
  }
}

export const cases = {
  collision() {
    return fixture(({ fire, run, other }) => {
      const id = fire("CI", "research");
      run("ci", null);
      run("CI (research)", null, 10, other);
      return id;
    }, ({ value, state, reload, list, set, cancel, projectId }) => {
      assert.deepEqual(list().map(t => t.name), ["CI (research)", "ci"]);
      const [mail] = state().mailbox;
      assert.equal(mail.message, value);
      assert.deepEqual(mail.target, { orchestratorOf: projectId });
      assert.equal(mail.source.note, "[Lead: research] Check CI");
      assert.match(mail.text, /^\[Timer: CI \(research\)\] Due .*\n\[Lead: research\] Check CI$/);
      assert.equal(set("CI"), true);
      reload();
      assert.equal(state().mailbox[0].message, value);
      assert.equal(cancel("CI (RESEARCH)"), "cancelled");
      assert.equal(list()[0].note, "replacement");
    });
  },

  attempted_name() {
    return fixture(({ a, fire, attempt, orchestrator, run }) => {
      fire("CAFÉ", null);
      const key = attempt(orchestrator);
      a.must({ type: "unresolved", key });
      assert.equal(a.state.mailbox.length, 0);
      run("Cafe\u0301", "research");
      run("CAFÉ (RESEARCH)", null);
      return key;
    }, ({ value, state, list, cancel, release, reload }) => {
      assert.deepEqual(state().unresolved[0].key, value);
      assert.deepEqual(list().map(t => t.name), ["CAFÉ", "Cafe\u0301 (research 2)", "CAFÉ (RESEARCH)"]);
      assert.equal(cancel("café"), "unconfirmed");
      release(value);
      reload();
      assert.equal(cancel("café (research 2)"), "cancelled");
      assert.equal(state().mailbox[0].message, value.message);
      assert.equal(state().mailbox[0].source.name, "CAFÉ");
    });
  },

  latest_attempt() {
    return fixture(({ a, fire, attempt, worker, second, third, bind, run }) => {
      const message = fire("nightly", "research");
      const first = attempt(worker);
      bind(second);
      const last = attempt(second);
      bind(third);
      a.busy(first, "working");
      assert.equal(first.message, message);
      assert.equal(last.message, message);
      const old = a.state.inFlight.find(p => p.key.session === worker);
      const recent = a.state.inFlight.find(p => p.key.session === second);
      assert.ok(old.startedAt > recent.startedAt && old.attemptOrder < recent.attemptOrder);
      run("Nightly", null);
      return { first, last };
    }, ({ value: { first, last }, state, list, reload, refuse, cancel, deliveries, apply, ready }) => {
      const target = { session: last.session };
      const name = "nightly (research)";
      assert.deepEqual(state().inFlight.map(p => p.key), [first, last]);
      const [queued] = state().mailbox;
      assert.equal(queued.message, last.message);
      for (const mail of [queued, ...state().inFlight.map(p => p.mail)]) {
        assert.deepEqual(mail.target, target);
        assert.equal(mail.source.name, name);
        assert.equal(mail.source.note, "[Lead: research] Check nightly");
        assert.equal(mail.text, queued.text);
      }
      assert.equal(cancel(name), "unconfirmed");
      apply({ type: "reply", key: first, result: { type: "busy", state: "working" } });
      reload();
      assert.deepEqual(state().mailbox[0].target, target);
      refuse(first);
      reload();
      assert.deepEqual(state().inFlight.map(p => p.key), [last]);
      apply({ type: "taken", key: first });
      assert.equal(list().find(t => t.name === name).state, "unconfirmed");
      refuse(last);
      reload();
      assert.deepEqual(state().mailbox[0].target, target);
      assert.equal(cancel("Nightly"), "cancelled");
      assert.equal(list()[0].name, name);
      assert.equal(deliveries.length, 0);
      ready(first.session);
      assert.equal(deliveries.length, 0);
      ready(last.session);
      assert.equal(deliveries.length, 1);
      const [retry] = deliveries;
      assert.equal(retry.session, last.session);
      assert.equal(retry.message, last.message);
      assert.equal(retry.text, queued.text);
      const [pending] = state().inFlight;
      apply({ type: "reply", key: pending.key, result: { type: "delivered" } });
      reload();
      assert.deepEqual(list(), []);
    });
  },

  explicit_own_lead() {
    return fixture(({ a, fire, attempt, orchestrator, run }) => {
      fire("sync", "eng");
      const key = attempt(orchestrator);
      a.must({ type: "unresolved", key });
      run("Sync", null);
      return key;
    }, ({ value, state, projectId, list, set, reload }) => {
      const [attempt] = state().unresolved;
      assert.deepEqual(attempt.key, value);
      assert.deepEqual(attempt.mail.target, { orchestratorOf: projectId });
      assert.equal(attempt.mail.source.name, "sync (eng)");
      assert.equal(attempt.mail.source.note, "[Lead: eng] Check sync");
      assert.equal(set("SYNC"), true);
      reload();
      assert.equal(list().length, 2);
    });
  },

  running_origin() {
    return fixture(({ run }) => {
      run("release", null);
      return run("Release", "eng");
    }, ({ state, value, alarm, reload, list, projectId }) => {
      const timer = state().timers.get(value);
      assert.equal(timer.name, "Release (eng)");
      assert.equal(timer.note, "[Lead: eng] Check Release");
      alarm();
      reload();
      const mail = state().mailbox.find(m => m.message === value);
      assert.deepEqual(mail.target, { orchestratorOf: projectId });
      assert.equal(mail.source.note, timer.note);
      assert.ok(mail.text.endsWith("\n" + timer.note));
      assert.deepEqual(list().map(t => t.name), ["release", "Release (eng)"]);
    });
  },

  released_attempt() {
    return fixture(({ a, fire, attempt, worker, run }) => {
      fire("ping", "research");
      const key = attempt(worker);
      a.must({ type: "unresolved", key });
      run("ping", null);
      return key;
    }, ({ value, state, release, reload, cancel, set }) => {
      assert.deepEqual(state().unresolved[0].mail.target, { session: value.session });
      assert.equal(set("ping"), true);
      release(value);
      reload();
      assert.equal(cancel("ping"), "cancelled");
      assert.deepEqual(state().mailbox[0].target, { session: value.session });
      assert.equal(state().mailbox[0].source.name, "ping (research)");
    });
  },
};
