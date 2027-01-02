import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { teamDigest } from "ono-otp/queries";
import { empty } from "ono-otp/transition";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { Machine } from "../src/machine.ts";
import { Store } from "../src/store.ts";

// Only the Durable Object storage API is adapted. A reload discards both Machine and Store.
function fixture(run, seed = state => state) {
  const alarms = [];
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
    setAlarm(at) { alarms.push(at); },
  };
  const a = Account.team();
  const { projectId, orchestrator, worker } = a;
  const other = a.open(projectId);
  const backup = a.open(projectId);
  const foreign = a.project("Other");
  const away = a.open(foreign);
  a.promote(foreign, away);
  const project = {
    ...a.state.projects.get(projectId),
    silentAfterMinutes: 1,
    workerRoles: { eng: "Engineering", research: "Research" },
    roleBindings: { eng: orchestrator, research: worker },
    team: { orchestrator: "eng", leads: {
      eng: { vacantSince: null, toldVacant: false }, research: { vacantSince: null, toldVacant: false },
    } },
  };
  const initial = seed({
    ...a.state, projects: new Map(a.state.projects).set(projectId, project), supervisions: new Map(),
  }, { projectId, orchestrator, worker, other, backup, foreign });
  mock.timers.enable({ apis: ["Date"], now: a.clock });
  try {
    new Store(storage).commit(empty, initial, { fired: false, asked: [] });
    let machine;
    function reload() { machine = new Machine(new Store(storage)); }
    reload();
    const state = () => machine.state;
    const deliveries = [];
    function apply(input) {
      const result = machine.apply(input, ({ effects }) => {
        for (const effect of effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      if (!result.ok) throw new Error(JSON.stringify({ input, error: result.error }));
      return result.value;
    }
    function event(session, event) {
      const sequence = state().sessions.get(session).sequence + 1;
      const id = session + "." + sequence;
      const { effects } = apply({ type: "event", event: { session, sequence, id, event } });
      assert.deepEqual(effects.filter(e => e.type === "ack_event"), [{ type: "ack_event", session, id }]);
    }
    const command = (name, args) => apply({ type: "command", caller: "viewer", command: { name, args } });
    const start = (id = worker) => event(id, { type: "working" });
    const alarm = () => apply({ type: "alarm" });
    const advance = (minutes = 1) => mock.timers.tick(minutes * 60_000);
    const pending = () => state().mailbox.filter(m => m.source.kind === "silent");
    const targets = () => pending().map(m => m.target);
    const role = { orchestratorOf: projectId };
    const eng = { leadOf: projectId, lead: "eng" };
    const remote = { orchestratorOf: foreign };
    const current = () => state().sessions.get(worker).silence;
    const bind = (name, session) => command("projects_role", { projectId, role: name, session });
    const subscribe = supervisor => command("agents_supervise", { worker, supervisor, on: ["silent"] });
    const archive = archived => command("projects_update", { projectId, archived });
    const remove = () => command("projects_team_set", {
      projectId, digest: teamDigest(state().projects.get(projectId).team), team: null,
    });
    const ring = () => { start(); advance(); alarm(); reload(); };
    const end = session => event(session, { type: "ended", reason: "normal", stranded: false, evidence: null });
    const ready = session => event(session, { type: "ready" });
    function attempt(session) {
      const find = () => state().inFlight.find(p => p.key.session === session && p.mail.source.type === "wake");
      if (!find()) ready(session);
      const wake = find();
      assert.deepEqual(wake?.mail.source.events, [worker + ".silent." + current().since]);
      return wake.key;
    }
    const ack = key => apply({ type: "reply", key, result: { type: "delivered" } });
    function legacy(silence, supervisions) {
      const sessions = new Map(state().sessions).set(worker, { ...state().sessions.get(worker), silence });
      new Store(storage).commit(state(), { ...state(), sessions, supervisions }, { fired: false, asked: [] });
      reload();
    }
    run({ projectId, worker, orchestrator, other, backup, away, alarms, state, reload, apply, event, command, start,
      alarm, advance, pending, targets, role, eng, remote, current, bind, subscribe, archive, remove, ring, ready, end,
      attempt, ack, deliveries, legacy });
    return { waiting: pending().length, delivered: deliveries.length };
  } finally {
    mock.timers.reset();
    db.close();
  }
}

function link(id, worker, target, extra = {}) {
  return [id, { id, worker, target, createdAt: 0, updatedAt: 0, ...extra }];
}
function withForeign(state, { worker, foreign }) {
  return { ...state, supervisions: new Map([link("foreign", worker, { orchestratorOf: foreign })]) };
}

function member(state, { projectId, worker, other }) {
  const project = state.projects.get(projectId);
  const target = { leadOf: projectId, lead: "research" };
  return {
    ...state,
    projects: new Map(state.projects).set(projectId, { ...project, roleBindings: { ...project.roleBindings, research: other } }),
    sessions: new Map(state.sessions).set(worker, { ...state.sessions.get(worker), belongs: { project: projectId, lead: "research" } }),
    supervisions: new Map([link("local", worker, target)]),
  };
}

// No team history on the watched worker when the named wake first goes out.
// Only the role actually held at receipt time gets credit for that wake.
function awayReceipt({ returnFirst = false, handover = "none" } = {}) {
  return fixture(({ worker, command, projectId, remote, orchestrator, backup, subscribe, state, bind, start,
    advance, alarm, reload, current, targets, role, eng, attempt, ack, ready, deliveries }) => {
    const move = projectId => command("projects_move", { sessions: [worker], projectId });
    const named = { session: orchestrator };
    const subscription = () => [...state().supervisions.values()].find(link =>
      link.worker === worker && link.target.session === orchestrator);
    bind("research", null);
    command("agents_unsupervise", { worker });
    subscribe(orchestrator);
    move(remote.orchestratorOf);
    start();
    advance(30);
    alarm();
    reload();
    const since = current().since;
    assert.equal(subscription().toldSilence, since);
    assert.deepEqual(targets(), [named]);
    const key = attempt(orchestrator);
    if (returnFirst) move(projectId);
    if (handover === "before") bind("eng", backup);
    reload();
    assert.deepEqual(targets(), [named]);
    assert.deepEqual(current().readRoles ?? [], []);
    ack(key);
    reload();
    const credited = current().readRoles ?? [];
    assert.equal(subscription().toldSilence, since);
    assert.deepEqual(targets(), []);
    if (handover === "after") bind("eng", backup);
    if (!returnFirst) move(projectId);
    reload();
    bind("research", worker);
    reload();
    alarm();
    if (handover === "before") {
      assert.deepEqual(targets(), [role]);
      ack(attempt(backup));
    } else {
      ready(handover === "after" ? backup : orchestrator);
    }
    reload();
    assert.equal(current().since, since);
    assert.deepEqual(deliveries.map(d => d.session), handover === "before" ? [orchestrator, backup] : [orchestrator]);
    assert.deepEqual(new Set(credited), new Set(handover === "before" ? [] : [named, eng]));
    assert.deepEqual(new Set(current().readRoles), new Set([named, eng]));
    assert.deepEqual(targets(), []);
  });
}

function endAfterRead({ ordinary = false, replace = "before" } = {}) {
  return fixture(({ bind, subscribe, ring, orchestrator, other, backup, attempt, ack, reload, end, alarm,
    ready, deliveries, targets, current, eng, role }) => {
    if (ordinary) bind("research", null);
    subscribe(other);
    ring();
    ack(attempt(orchestrator));
    reload();
    assert.deepEqual(current().readRoles, [eng]);
    assert.deepEqual(targets(), [{ session: other }]);
    if (replace === "before") bind("eng", backup);
    end(other);
    reload();
    if (replace === "after") bind("eng", backup);
    alarm();
    const inherited = ordinary && replace === "before";
    if (inherited) {
      assert.deepEqual(targets(), [role]);
      ack(attempt(backup));
    } else {
      ready(replace === "none" ? orchestrator : backup);
    }
    reload();
    assert.deepEqual(deliveries.map(d => d.session), inherited ? [orchestrator, backup] : [orchestrator]);
    assert.deepEqual(targets(), []);
    assert.deepEqual(current().told, [eng]);
    assert.deepEqual(current().readRoles, [eng]);
  });
}

export const cases = {
  derived_deadline() {
    return fixture(({ worker, alarms, state, start, advance, alarm, targets, role, command, reload }) => {
      command("agents_unsupervise", { worker });
      assert.equal(state().supervisions.size, 0);
      start();
      const due = Date.now() + 60_000;
      reload();
      advance();
      assert.equal(Date.now(), due);
      alarm();
      reload();
      assert.deepEqual({ alarms, reports: targets() }, { alarms: [due], reports: [role] });
      assert.equal(state().supervisions.size, 0);
      alarm();
      assert.deepEqual(targets(), [role]);
    });
  },
  no_self() {
    return fixture(({ orchestrator, start, advance, alarms, targets, alarm, archive }) => {
      archive(true);
      start(orchestrator);
      advance();
      alarm();
      archive(false);
      assert.deepEqual({ alarms, targets: targets() }, { alarms: [], targets: [] });
    });
  },
  pending_on_restart() {
    return fixture(({ ring, current, eng, role, targets, alarm, orchestrator, attempt, ack, reload }) => {
      ring();
      assert.deepEqual(current().told, [eng]);
      assert.deepEqual(current().readRoles, []);
      alarm();
      assert.deepEqual(targets(), [role]);
      const key = attempt(orchestrator);
      reload();
      assert.deepEqual(current().readRoles, []);
      ack(key);
      reload();
      assert.deepEqual(current().readRoles, [eng]);
      assert.deepEqual(targets(), []);
    });
  },
  former_holder_receipt() {
    return fixture(({ ring, attempt, ack, orchestrator, other, bind, reload, targets, role, eng, current, alarm }) => {
      ring();
      const former = attempt(orchestrator);
      bind("eng", other);
      reload();
      ack(former);
      reload();
      assert.deepEqual(current().readRoles, []);
      assert.deepEqual(targets(), [role]);
      ack(attempt(other));
      reload();
      assert.deepEqual(current().readRoles, [eng]);
      bind("eng", orchestrator);
      alarm();
      assert.deepEqual(targets(), []);
    });
  },
  handover_to_worker() {
    return fixture(({ ring, attempt, ack, orchestrator, other, bind, reload, targets, eng, current, alarm, alarms }) => {
      ring();
      ack(attempt(orchestrator));
      bind("research", other);
      reload();
      assert.deepEqual(current().readRoles, [eng]);
      alarm();
      assert.deepEqual(targets(), []);
      assert.equal(alarms.filter(at => at <= Date.now()).length, 1);
    });
  },
  coalesced_name() {
    return fixture(({ subscribe, ring, attempt, ack, orchestrator, reload, targets, eng, role, current, deliveries }) => {
      subscribe(orchestrator);
      ring();
      assert.deepEqual(targets(), [role]);
      assert.deepEqual(current().readRoles, []);
      ack(attempt(orchestrator));
      reload();
      assert.deepEqual(new Set(current().readRoles), new Set([eng, { session: orchestrator }]));
      assert.equal(deliveries.length, 1);
    });
  },
  archived_and_back() {
    return fixture(({ archive, ring, ready, orchestrator, attempt, ack, reload, targets, role, eng, current, deliveries }) => {
      archive(true);
      ring();
      ready(orchestrator);
      assert.equal(deliveries.length, 0);
      assert.deepEqual(targets(), [role]);
      archive(false);
      assert.deepEqual(deliveries.map(d => d.session), [orchestrator]);
      ack(attempt(orchestrator));
      reload();
      assert.deepEqual(current().readRoles, [eng]);
    });
  },
  drop_unread() {
    return fixture(({ worker, ring, bind, reload, alarm, targets, role, current, other }) => {
      ring();
      bind("research", null);
      bind("eng", worker);
      reload();
      assert.deepEqual(targets(), []);
      assert.deepEqual(current().told, []);
      bind("eng", other);
      alarm();
      assert.deepEqual(targets(), [role]);
    });
  },
  drop_inherited_after_read() {
    return fixture(({ worker, ring, orchestrator, other, backup, subscribe, event, attempt, ack, bind, reload, targets, role,
      eng, current, alarm }) => {
      bind("research", null);
      subscribe(other);
      ring();
      ack(attempt(orchestrator));
      assert.deepEqual(targets(), [{ session: other }]);
      bind("eng", backup);
      event(other, { type: "ended", reason: "normal", stranded: false, evidence: null });
      reload();
      assert.deepEqual(targets(), [role]);
      bind("eng", worker);
      reload();
      assert.deepEqual(targets(), []);
      assert.ok(current().told.some(mark => mark.lead === eng.lead && mark.leadOf === eng.leadOf));
      bind("eng", orchestrator);
      alarm();
      assert.deepEqual(targets(), []);
    });
  },
  remove_and_renew() {
    return fixture(({ ring, orchestrator, away, remote, role, eng, current, attempt, ack, reload, targets, remove,
      state, projectId, alarm }) => {
      ring();
      ack(attempt(orchestrator));
      ack(attempt(away));
      reload();
      assert.deepEqual(new Set(current().readRoles), new Set([eng, remote]));
      remove();
      assert.deepEqual(new Set(current().readRoles), new Set([role, remote]));
      reload();
      assert.equal(state().projects.get(projectId).team, undefined);
      assert.deepEqual(new Set(current().told), new Set([role, remote]));
      assert.deepEqual(new Set(current().readRoles), new Set([role, remote]));
      alarm();
      assert.deepEqual(targets(), []);
      ring();
      assert.deepEqual(new Set(targets()), new Set([role, remote]));
      assert.deepEqual(current().readRoles ?? [], []);
    }, withForeign);
  },
  named_read_covers_role() {
    return fixture(({ worker, bind, command, subscribe, ring, orchestrator, attempt, ack, reload, targets, current, eng, alarm }) => {
      bind("research", null);
      command("agents_unsupervise", { worker });
      subscribe(orchestrator);
      ring();
      assert.deepEqual(targets(), [{ session: orchestrator }]);
      ack(attempt(orchestrator));
      reload();
      assert.deepEqual(new Set(current().readRoles), new Set([eng, { session: orchestrator }]));
      bind("research", worker);
      alarm();
      assert.deepEqual(targets(), []);
    });
  },
  named_read_during_archive() {
    return fixture(({ archive, subscribe, ring, orchestrator, attempt, ack, reload, targets, current, eng, role }) => {
      subscribe(orchestrator);
      archive(true);
      ring();
      ack(attempt(orchestrator));
      reload();
      assert.deepEqual(current().readRoles, [{ session: orchestrator }]);
      assert.deepEqual(targets(), [role]);
      archive(false);
      reload();
      assert.deepEqual(targets(), []);
      assert.deepEqual(new Set(current().readRoles), new Set([eng, { session: orchestrator }]));
    });
  },
  remove_unread_lead() {
    return fixture(({ projectId, role, ring, targets, remove, reload, alarm, current, ack, attempt, orchestrator }) => {
      ring();
      assert.deepEqual(targets(), [{ leadOf: projectId, lead: "research" }]);
      remove();
      assert.deepEqual(current().told, [role]);
      reload();
      alarm();
      assert.deepEqual(targets(), [role]);
      assert.deepEqual(current().readRoles, []);
      ack(attempt(orchestrator));
      reload();
      assert.deepEqual(current().readRoles, [role]);
    }, member);
  },
  remove_known_lead() {
    return fixture(({ projectId, role, subscribe, orchestrator, ring, ack, attempt, targets, remove, reload, alarm, current }) => {
      subscribe(orchestrator);
      ring();
      ack(attempt(orchestrator));
      assert.deepEqual(targets(), [{ leadOf: projectId, lead: "research" }]);
      remove();
      reload();
      alarm();
      assert.deepEqual(targets(), []);
      assert.deepEqual(new Set(current().readRoles), new Set([role, { session: orchestrator }]));
    }, member);
  },
  remove_read_lead() {
    return fixture(({ other, ring, ack, attempt, targets, remove, reload, alarm, current, role }) => {
      ring();
      ack(attempt(other));
      remove();
      reload();
      assert.deepEqual(current().readRoles, []);
      alarm();
      assert.deepEqual(targets(), [role]);
    }, member);
  },
  foreign_asker_ends() {
    return fixture(({ subscribe, ring, away, role, end, reload, targets, current, eng, alarm, state }) => {
      subscribe(away);
      ring();
      assert.deepEqual(new Set(targets()), new Set([role, { session: away }]));
      end(away);
      reload();
      alarm();
      assert.deepEqual(targets(), [role]);
      assert.deepEqual(current().told, [eng]);
      assert.deepEqual(current().readRoles, []);
      assert.equal(state().supervisions.size, 0);
    });
  },
  legacy_row_and_mail() {
    return fixture(({ ring, current, legacy, worker, role, eng, reload }) => {
      ring();
      const { since, notBefore } = current();
      legacy({ since, notBefore }, new Map([link("old", worker, role, { toldSilence: since })]));
      reload();
      assert.deepEqual(current().told, [eng]);
      assert.deepEqual(current().readRoles, []);
    });
  },
  legacy_pending() {
    return fixture(({ ring, current, legacy, role, eng, remote, alarm, targets, reload }) => {
      ring();
      const { since, notBefore } = current();
      legacy({ since, notBefore, readRoles: [{ session: "stale" }] }, new Map());
      reload();
      assert.deepEqual(new Set(current().told), new Set([eng, remote]));
      assert.deepEqual(current().readRoles, []);
      alarm();
      assert.deepEqual(new Set(targets()), new Set([role, remote]));
    }, withForeign);
  },
  legacy_backfill() {
    return fixture(({ worker, start, current, legacy, role, eng, remote, alarm, advance, targets, reload }) => {
      start();
      const { since, notBefore } = current();
      legacy({ since, notBefore }, new Map([
        link("old", worker, role, { toldSilence: since }), link("foreign", worker, remote, { toldSilence: since }),
      ]));
      reload();
      assert.deepEqual(new Set(current().readRoles), new Set([eng, remote]));
      advance();
      alarm();
      assert.deepEqual(targets(), []);
    });
  },
  remove_without_foreign_link() {
    return fixture(({ ring, orchestrator, away, remote, role, current, attempt, ack, reload, targets, remove,
      state, command, alarm }) => {
      ring();
      ack(attempt(orchestrator));
      ack(attempt(away));
      command("agents_unsupervise", { supervisionId: "foreign" });
      remove();
      reload();
      assert.equal(state().supervisions.has("foreign"), false);
      assert.deepEqual(new Set(current().told), new Set([role, remote]));
      assert.deepEqual(new Set(current().readRoles), new Set([role, remote]));
      alarm();
      assert.deepEqual(targets(), []);
    }, withForeign);
  },
  vacant() {
    return fixture(({ event, orchestrator, other, ring, bind, ack, attempt, reload, targets, role, deliveries, current, eng }) => {
      event(orchestrator, { type: "ended", reason: "normal", stranded: false, evidence: null });
      ring();
      assert.deepEqual(targets(), [role]);
      assert.equal(deliveries.length, 0);
      bind("eng", other);
      ack(attempt(other));
      reload();
      assert.deepEqual(current().readRoles, [eng]);
      assert.deepEqual(targets(), []);
    });
  },
  archived_self_inheritance() {
    return fixture(({ worker, other, bind, subscribe, archive, ring, event, reload, targets, current }) => {
      bind("research", null);
      bind("eng", worker);
      subscribe(other);
      archive(true);
      ring();
      assert.deepEqual(targets(), [{ session: other }]);
      event(other, { type: "ended", reason: "normal", stranded: false, evidence: null });
      reload();
      assert.deepEqual(targets(), []);
      assert.deepEqual(current().told, []);
    });
  },
  remove_while_away() {
    return fixture(({ command, worker, role, remote, orchestrator, away, attempt, ack, ring, reload,
      targets, current, remove, alarm }) => {
      ring();
      ack(attempt(orchestrator));
      const move = projectId => command("projects_move", { sessions: [worker], projectId });
      move(remote.orchestratorOf);
      remove();
      reload();
      assert.deepEqual(targets(), [remote]);
      assert.deepEqual(new Set(current().told), new Set([role, remote]));
      assert.deepEqual(current().readRoles, [role]);
      ack(attempt(away));
      move(role.orchestratorOf);
      reload();
      alarm();
      assert.deepEqual(targets(), []);
      assert.deepEqual(new Set(current().readRoles), new Set([role, remote]));
    }, withForeign);
  },
  muted_member() {
    return fixture(({ ring, alarms, targets }) => {
      ring();
      assert.deepEqual({ alarms, targets: targets() }, { alarms: [], targets: [] });
    }, (state, ids) => {
      const assigned = member(state, ids);
      const local = assigned.supervisions.get("local");
      return { ...assigned, supervisions: new Map([
        ["local", { ...local, on: ["completed"] }],
        link("stale", ids.worker, { orchestratorOf: ids.projectId }),
      ]) };
    });
  },
  named_ack_away() { return awayReceipt(); },
  named_ack_home() { return awayReceipt({ returnFirst: true }); },
  replace_after_away_ack() { return awayReceipt({ handover: "after" }); },
  replace_before_away_ack() { return awayReceipt({ handover: "before" }); },
  lead_read_then_replace() { return endAfterRead(); },
  lead_read_then_end() { return endAfterRead({ replace: "after" }); },
  ordinary_inherited_copy() { return endAfterRead({ ordinary: true }); },
  ordinary_same_reader() { return endAfterRead({ ordinary: true, replace: "none" }); },
  unread_lead_replaced() {
    return fixture(({ worker, bind, subscribe, ring, other, backup, orchestrator, end, attempt, ack, ready, reload, alarm,
      current, eng, role, targets, deliveries, state }) => {
      subscribe(other);
      ring();
      bind("eng", backup);
      end(other);
      reload();
      assert.deepEqual(targets(), [role]);
      assert.deepEqual(current().readRoles, []);
      assert.equal([...state().supervisions.values()].some(link => link.worker === worker), false);
      ack(attempt(backup));
      reload();
      alarm();
      ready(orchestrator);
      assert.deepEqual(targets(), []);
      assert.deepEqual(current().readRoles, [eng]);
      assert.deepEqual(deliveries.map(d => d.session), [backup]);
    });
  },
  ordinary_foreign_asker_ends() {
    return fixture(({ bind, subscribe, ring, away, remote, role, end, reload, targets, current, eng, alarm, state }) => {
      bind("research", null);
      subscribe(away);
      ring();
      end(away);
      reload();
      alarm();
      assert.deepEqual(new Set(targets()), new Set([role, remote]));
      assert.deepEqual(new Set(current().told), new Set([eng, remote]));
      assert.deepEqual(current().readRoles, []);
      assert.deepEqual(new Set([...state().supervisions.values()].map(link => link.target)), new Set([role, remote]));
    });
  },
  ordinary_member_inherits() {
    return fixture(({ worker, command, projectId, subscribe, ring, away, other, end, reload, targets, current,
      attempt, ack, state }) => {
      command("agents_unsupervise", { worker });
      subscribe(away);
      ring();
      assert.deepEqual(targets(), [{ session: away }]);
      end(away);
      reload();
      const lead = { leadOf: projectId, lead: "research" };
      assert.deepEqual(targets(), [lead]);
      assert.deepEqual([...state().supervisions.values()].map(link => link.target), [lead]);
      assert.deepEqual(current().told, [lead]);
      assert.deepEqual(current().readRoles, []);
      ack(attempt(other));
      reload();
      assert.deepEqual(current().readRoles, [lead]);
      assert.deepEqual(targets(), []);
    }, member);
  },
  other_audiences_stay() {
    return fixture(({ subscribe, other, backup, ring, end, reload, targets, role, remote, eng, current, state,
      attempt, ack }) => {
      subscribe(other);
      subscribe(backup);
      ring();
      end(other);
      reload();
      const remaining = { session: backup };
      assert.deepEqual(new Set(targets()), new Set([role, remote, remaining]));
      assert.deepEqual(new Set([...state().supervisions.values()].map(link => link.target)), new Set([remote, remaining]));
      assert.deepEqual(new Set(current().told), new Set([eng, remote, remaining]));
      ack(attempt(backup));
      reload();
      assert.deepEqual(current().readRoles, [remaining]);
      assert.deepEqual(new Set(targets()), new Set([role, remote]));
    }, withForeign);
  },
  away_non_orchestrator_reader() {
    return fixture(({ worker, command, projectId, remote, other, subscribe, bind, start, advance, alarm, reload,
      attempt, ack, current, targets, role }) => {
      bind("research", other);
      command("agents_unsupervise", { worker });
      subscribe(other);
      command("projects_move", { sessions: [worker], projectId: remote.orchestratorOf });
      start();
      advance(30);
      alarm();
      reload();
      ack(attempt(other));
      reload();
      const research = { leadOf: projectId, lead: "research" };
      assert.deepEqual(new Set(current().readRoles), new Set([{ session: other }, research]));
      command("projects_move", { sessions: [worker], projectId });
      bind("research", worker);
      reload();
      alarm();
      assert.deepEqual(targets(), [role]);
    });
  },
};
