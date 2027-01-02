import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { project } from "ono-otp/queries";
import { empty } from "ono-otp/transition";
import { prepare } from "../../ono-otp/drive/world.ts";
import { Account } from "../../ono-otp/test/helpers.mjs";
import { Machine } from "../src/machine.ts";
import { handleMcp } from "../src/mcp.ts";
import { AccountOtp } from "../src/otp.ts";
import { Store } from "../src/store.ts";

// Seed an existing team, never timer rows or attempts. The only adapter
// is the Durable Object storage API. Rebuild Machine and Store after every input.
async function persisted(check, seedTeam = () => {}) {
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

  seedTeam(a, second);
  let writesLeft;
  const db = new DatabaseSync(":memory:");
  const storage = {
    sql: { exec(query, ...args) {
      if (/^\s*CREATE/.test(query)) return db.exec(query);
      const rows = db.prepare(query).all(...args);
      if (writesLeft && /INSERT|UPDATE|DELETE/.test(query) && --writesLeft === 0) throw new Error("interrupted write");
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
  mock.timers.enable({ apis: ["Date"], now: 12_000 });
  try {
    new Store(storage).commit(empty, a.state, { fired: false, asked: [] });
    let machine;
    function reload() { machine = new Machine(new Store(storage)); }
    reload();
    const state = () => machine.state;
    const snapshot = (id = projectId) => project(state(), { projectId: id }).value;
    const list = () => snapshot().timers;
    const effects = [];
    const deliveries = [];
    function send(input) {
      const result = machine.apply(input, applied => {
        effects.push(...applied.effects);
        for (const effect of applied.effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      reload();
      return result;
    }
    function apply(input) {
      const result = send(input);
      assert.ok(result.ok, JSON.stringify({ input, error: result.error }));
      return result.value.response;
    }
    const cmd = (name, args, caller = "viewer") => prepare({ type: "command", caller, command: { name, args } });
    const command = (name, args) => apply(cmd(name, { projectId, ...args }));
    const remove = () => command("projects_team_set", { team: null, digest: snapshot().teamDigest });
    const bind = session => command("projects_role", { role: "research", session });
    const tick = ms => mock.timers.tick(ms);
    const alarm = (ms = 600_000) => { tick(ms); apply({ type: "alarm" }); };
    const origin = lead => lead === null ? {} : { lead };
    function run(name, lead, minutes = 10, id = projectId) {
      command("projects_timer_set", { projectId: id, name, minutes, note: "Check " + name, ...origin(lead) });
      return [...state().timers.keys()].at(-1);
    }
    function fire(name, lead) {
      const id = run(name, lead, 1);
      alarm(60_000);
      return id;
    }
    const cancel = (name, lead = null) => command("projects_timer_cancel", { name, ...origin(lead) }).status;
    const set = (name, lead = null) => command("projects_timer_set", { name, minutes: 30, note: "replacement", ...origin(lead) }).replaced;
    const settle = (key, action) => apply({ type: "settle", settle: { ...key, action } });
    const release = key => settle(key, "release");
    const refuse = key => apply({ type: "reply", key, result: { type: "session_ended" } });
    function event(session, event) {
      const sequence = state().sessions.get(session).sequence + 1;
      apply({ type: "event", event: { session, sequence, id: session + "." + sequence, event } });
    }
    const ready = session => event(session, { type: "ready" });
    function attempt(session) {
      const before = deliveries.length;
      ready(session);
      assert.equal(deliveries.length, before + 1, "expected a delivery for " + session);
      const { text, ...key } = deliveries.at(-1);
      assert.equal(key.session, session);
      return key;
    }
    async function mcp(name, args) {
      const otp = new AccountOtp({ machine, run: command => send({ type: "command", caller: "mcp", command }) });
      const request = new Request("https://example.invalid/mcp", { method: "POST",
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }) });
      const { result } = await (await handleMcp(request, otp)).json();
      return result.structuredContent;
    }
    const disk = () => ["entries ORDER BY position", "meta ORDER BY key"].map(table => db.prepare("SELECT * FROM " + table).all());
    const interrupt = () => { writesLeft = 2; };
    await check({ projectId, orchestrator, worker, second, third, other, state, snapshot, list, reload, send, apply,
      cmd, command, remove, bind, tick, alarm, run, fire, cancel, set, settle, release, refuse, event, ready, attempt,
      effects, deliveries, mcp, disk, interrupt });
    const count = status => list().filter(t => t.state === status).length;
    return { running: count("running"), waiting: count("waiting"), unconfirmed: count("unconfirmed") };
  } finally {
    mock.timers.reset();
    db.close();
  }
}

function fixture(setup, check) {
  return persisted(world => {
    const value = setup(world);
    const foreign = world.snapshot(world.other).timers;
    world.deliveries.length = 0;
    world.remove();
    assert.deepEqual(world.deliveries, []);
    check({ ...world, value });
    assert.deepEqual(world.snapshot(world.other).timers, foreign);
  });
}

export const cases = {
  collision() {
    return fixture(({ fire, run, other }) => {
      const id = fire("CI", "research");
      run("ci", null);
      run("CI (research)", null, 10, other);
      return id;
    }, ({ value, state, list, set, cancel, projectId }) => {
      assert.deepEqual(list().map(t => t.name), ["CI (research)", "ci"]);
      const [mail] = state().mailbox;
      assert.equal(mail.message, value);
      assert.deepEqual(mail.target, { orchestratorOf: projectId });
      assert.equal(mail.source.note, "[Lead: research] Check CI");
      assert.match(mail.text, /^\[Timer: CI \(research\)\] Due .*\n\[Lead: research\] Check CI$/);
      assert.equal(set("CI"), true);
      assert.equal(state().mailbox[0].message, value);
      assert.equal(cancel("CI (RESEARCH)"), "cancelled");
      assert.equal(list()[0].note, "replacement");
    });
  },

  attempted_name() {
    return fixture(({ apply, state, fire, attempt, orchestrator, run }) => {
      fire("CAFÉ", null);
      const key = attempt(orchestrator);
      apply({ type: "unresolved", key });
      assert.equal(state().mailbox.length, 0);
      run("Cafe\u0301", "research");
      run("CAFÉ (RESEARCH)", null);
      return key;
    }, ({ value, state, list, cancel, release }) => {
      assert.deepEqual(state().unresolved[0].key, value);
      assert.deepEqual(list().map(t => t.name), ["CAFÉ", "Cafe\u0301 (research 2)", "CAFÉ (RESEARCH)"]);
      assert.equal(cancel("café"), "unconfirmed");
      release(value);
      assert.equal(cancel("café (research 2)"), "cancelled");
      assert.equal(state().mailbox[0].message, value.message);
      assert.equal(state().mailbox[0].source.name, "CAFÉ");
    });
  },

  latest_attempt() {
    return fixture(({ apply, tick, state, fire, attempt, worker, second, third, bind, run }) => {
      const message = fire("nightly", "research");
      const first = attempt(worker);
      bind(second);
      const last = attempt(second);
      bind(third);
      tick(10);
      apply({ type: "reply", key: first, result: { type: "busy", state: "working" } });
      assert.equal(first.message, message);
      assert.equal(last.message, message);
      const old = state().inFlight.find(p => p.key.session === worker);
      const recent = state().inFlight.find(p => p.key.session === second);
      assert.ok(old.startedAt > recent.startedAt && old.attemptOrder < recent.attemptOrder);
      run("Nightly", null);
      return { first, last };
    }, ({ value: { first, last }, state, list, refuse, cancel, deliveries, apply, ready }) => {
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
      assert.deepEqual(state().mailbox[0].target, target);
      refuse(first);
      assert.deepEqual(state().inFlight.map(p => p.key), [last]);
      apply({ type: "taken", key: first });
      assert.equal(list().find(t => t.name === name).state, "unconfirmed");
      refuse(last);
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
      assert.deepEqual(list(), []);
    });
  },

  explicit_own_lead() {
    return fixture(({ apply, fire, attempt, orchestrator, run }) => {
      fire("sync", "eng");
      const key = attempt(orchestrator);
      apply({ type: "unresolved", key });
      run("Sync", null);
      return key;
    }, ({ value, state, projectId, list, set }) => {
      const [attempt] = state().unresolved;
      assert.deepEqual(attempt.key, value);
      assert.deepEqual(attempt.mail.target, { orchestratorOf: projectId });
      assert.equal(attempt.mail.source.name, "sync (eng)");
      assert.equal(attempt.mail.source.note, "[Lead: eng] Check sync");
      assert.equal(set("SYNC"), true);
      assert.equal(list().length, 2);
    });
  },

  running_origin() {
    return fixture(({ run }) => {
      run("release", null);
      return run("Release", "eng");
    }, ({ state, value, alarm, list, projectId }) => {
      const timer = state().timers.get(value);
      assert.equal(timer.name, "Release (eng)");
      assert.ok(!Object.hasOwn(timer, "lead"));
      assert.equal(timer.note, "[Lead: eng] Check Release");
      alarm();
      const mail = state().mailbox.find(m => m.message === value);
      assert.deepEqual(mail.target, { orchestratorOf: projectId });
      assert.equal(mail.source.note, timer.note);
      assert.ok(mail.text.endsWith("\n" + timer.note));
      assert.deepEqual(list().map(t => t.name), ["release", "Release (eng)"]);
    });
  },

  released_attempt() {
    return fixture(({ apply, fire, attempt, worker, run }) => {
      fire("ping", "research");
      const key = attempt(worker);
      apply({ type: "unresolved", key });
      run("ping", null);
      return key;
    }, ({ value, state, release, cancel, set }) => {
      assert.deepEqual(state().unresolved[0].mail.target, { session: value.session });
      assert.equal(set("ping"), true);
      release(value);
      assert.equal(cancel("ping"), "cancelled");
      assert.deepEqual(state().mailbox[0].target, { session: value.session });
      assert.equal(state().mailbox[0].source.name, "ping (research)");
    });
  },
};

cases.protocol = () => persisted(async ({ mcp, state, disk, projectId, other, alarm, attempt, worker, apply }) => {
  const set = "projects_timer_set";
  const cancel = "projects_timer_cancel";
  const args = { projectId, name: "Check", note: "note", minutes: 2 };
  const implicit = await mcp(set, args);
  assert.equal(implicit.replaced, false);
  assert.ok(!Object.hasOwn(implicit.timer, "lead"));
  assert.ok(!Object.hasOwn([...state().timers.values()][0], "lead"));
  const before = disk();
  for (const lead of ["", null, 1, "unknown", "Research", " research ", "orchestrator", "constructor"]) {
    for (const name of [set, cancel]) {
      const result = await mcp(name, { ...(name === set ? args : { projectId, name: args.name }), lead });
      assert.equal(result.error?.code, "invalid_argument", JSON.stringify(result));
      assert.deepEqual(disk(), before);
    }
  }
  for (const name of [set, cancel]) {
    const result = await mcp(name, { ...(name === set ? args : { name: args.name }), projectId: other, lead: "eng" });
    assert.equal(result.error?.code, "invalid_argument");
    assert.deepEqual(disk(), before);
  }
  for (const lead of ["eng", "research"]) {
    assert.deepEqual(await mcp(set, { ...args, lead }), { timer: { ...implicit.timer, lead }, replaced: false });
    assert.equal([...state().timers.values()].at(-1).lead, lead);
  }
  const get = () => mcp("projects_get", { projectId });
  assert.deepEqual((await get()).timers, [undefined, "eng", "research"].map(lead =>
    ({ ...implicit.timer, ...(lead && { lead }), state: "running" })));
  assert.deepEqual(await mcp(cancel, { projectId, name: " check ", lead: "eng" }), { status: "cancelled" });
  assert.deepEqual((await get()).timers.map(t => t.lead), [undefined, "research"]);
  alarm(120_000);
  assert.deepEqual(state().mailbox.map(m => m.target), [{ orchestratorOf: projectId }, { leadOf: projectId, lead: "research" }]);
  const key = attempt(worker);
  apply({ type: "unresolved", key });
  assert.deepEqual((await get()).timers, [
    { ...implicit.timer, state: "waiting" }, { ...implicit.timer, lead: "research", state: "unconfirmed" },
  ]);
  assert.deepEqual(await mcp(cancel, { projectId, name: "CHECK", lead: "research" }), { status: "unconfirmed" });
});

// Send to A then B. On handback the older key can be the live decision.
function pair({ worker, second, fire, tick, attempt, bind, state }, sameClock = false) {
  tick(1000);
  const message = fire("nightly", "research");
  tick(1000);
  const a = attempt(worker);
  bind(second);
  if (!sameClock) tick(2000);
  const b = attempt(second);
  assert.equal(a.message, message);
  assert.equal(b.message, message);
  assert.deepEqual(state().inFlight.map(p => p.attemptOrder), [74000, sameClock ? 74001 : 76000]);
  return { a, b };
}

function decision(world, older = true) {
  const { a, b } = pair(world, !older);
  if (older) world.bind(a.session);
  const asked = older ? a : b;
  const out = older ? b : a;
  world.apply({ type: "unresolved", key: asked });
  assert.deepEqual(world.state().unresolved.map(p => p.key), [asked]);
  assert.deepEqual(world.state().inFlight.map(p => p.key), [out]);
  assert.equal(world.state().mailbox.length, 0);
  return { asked, out };
}

function recovery(action, older = true) {
  return persisted(world => {
    const { state, apply, ready, settle, deliveries, remove, send } = world;
    const { asked, out } = decision(world, older);
    const before = state();
    remove();
    const after = state();
    apply({ type: "taken", key: out });
    const receipt = state();
    settle(asked, action);
    ready(out.session);
    // Check the effect first so the pooled-order control reaches the actual replay.
    assert.deepEqual(deliveries.slice(2), [], "the other reader got another delivery after taking the first");
    ready(asked.session);
    assert.deepEqual(deliveries.slice(2).map(d => [d.message, d.session]),
      action === "read" ? [] : [[asked.message, asked.session]]);
    for (const field of ["inFlight", "unresolved"]) {
      const [{ mail, ...attempt }] = after[field];
      const [{ mail: original, ...prior }] = before[field];
      assert.deepEqual(attempt, prior);
      assert.deepEqual(original.target, { leadOf: world.projectId, lead: "research" });
      assert.deepEqual(mail.target, { session: asked.session });
      assert.equal(mail.message, asked.message);
      assert.equal(mail.source.note, "[Lead: research] Check nightly");
    }
    assert.deepEqual(after.pendingSettles, before.pendingSettles);
    assert.deepEqual(after.uncleared, before.uncleared);
    assert.deepEqual(receipt.pendingConfirmations, [out]);
    assert.deepEqual(receipt.inFlight, after.inFlight);
    assert.deepEqual(receipt.unresolved, after.unresolved);
    assert.deepEqual(state().pendingSettles, [{ ...asked, action }]);
    assert.equal(send({ type: "settle", settle: { ...asked, action: "resend" } }).error?.code, "stale_attempt");
    if (action !== "read") {
      const retry = state().inFlight.find(p => p.key.session === asked.session);
      assert.notEqual(retry.key.attempt, asked.attempt);
      apply({ type: "taken", key: asked });
      apply({ type: "taken", key: retry.key });
    }
    ready(out.session);
    ready(asked.session);
    assert.equal(deliveries.length, action === "read" ? 2 : 3);
    assert.deepEqual(world.list(), []);
    assert.deepEqual(state().unresolved, []);
    assert.deepEqual(state().inFlight, []);
  });
}

cases.resend = () => recovery("resend");
cases.release = () => recovery("release");
cases.read = () => recovery("read");
cases.newer_decision = () => recovery("resend", false);

cases.early = () => persisted(world => {
  const { a, b } = pair(world);
  world.apply({ type: "taken", key: b });
  world.bind(a.session);
  world.apply({ type: "unresolved", key: a });
  world.remove();
  world.ready(a.session);
  world.ready(b.session);
  assert.equal(world.deliveries.length, 2);
  assert.deepEqual(world.list(), []);
  assert.deepEqual(world.state().pendingSettles, [{ ...a, action: "release" }]);
});

cases.consumed = () => persisted(world => {
  const { asked, out } = decision(world);
  world.release(asked);
  world.remove();
  assert.deepEqual(world.state().mailbox[0].target, { session: out.session });
  world.apply({ type: "taken", key: asked });
  assert.deepEqual(world.state().inFlight.map(p => p.key), [out]);
  world.apply({ type: "taken", key: out });
  assert.deepEqual(world.list(), []);
});

cases.receipts = () => persisted(world => {
  const { state, apply, send, release, attempt, ready, deliveries, orchestrator, fire, remove, disk } = world;
  const { asked, out } = decision(world);
  const other = fire("other", "eng");
  const independent = attempt(orchestrator);
  assert.equal(independent.message, other);
  apply({ type: "unresolved", key: independent });
  remove();
  const before = disk();
  for (const wrong of [out, { ...asked, attempt: out.attempt }, { ...asked, message: other }, { ...asked, session: out.session }]) {
    assert.equal(send({ type: "settle", settle: { ...wrong, action: "read" } }).error?.code, "stale_attempt");
    assert.deepEqual(disk(), before);
  }
  apply({ type: "turn_linked", key: out, turn: "linked" });
  assert.equal(state().inFlight[0].turn, "linked");
  assert.deepEqual(state().pendingConfirmations, [out]);
  apply({ type: "reply", key: out, result: { type: "busy", state: "working" } });
  ready(out.session);
  assert.equal(deliveries.length, 3);
  apply({ type: "unresolved", key: out });
  assert.deepEqual(state().inFlight, []);
  assert.deepEqual(state().pendingSettles, [{ ...out, action: "release" }]);
  apply({ type: "taken", key: out });
  assert.deepEqual(state().unresolved.map(p => p.key), [asked, independent]);
  release(asked);
  const retry = attempt(asked.session);
  apply({ type: "unresolved", key: retry });
  assert.equal(send({ type: "settle", settle: { ...asked, action: "resend" } }).error?.code, "stale_attempt");
  assert.deepEqual(state().unresolved.map(p => p.key), [independent, retry]);
  apply({ type: "taken", key: asked });
  assert.deepEqual(state().pendingSettles.at(-1), { ...retry, action: "release" });
  assert.deepEqual(state().unresolved.map(p => p.key), [independent]);
  assert.deepEqual(world.list().map(t => t.name), ["other"]);
  world.settle(independent, "read");
  ready(out.session);
  ready(asked.session);
  assert.equal(deliveries.length, 4);
});

cases.archive = () => persisted(world => {
  const { state, apply, command, list, run, fire, attempt, orchestrator, release, remove, ready, deliveries } = world;
  const { asked, out } = decision(world);
  run("typed", "eng", 1);
  fire("waiting", "research");
  attempt(orchestrator);
  run("scheduled", "research");
  assert.deepEqual(list().map(t => t.state).sort(), ["running", "unconfirmed", "unconfirmed", "waiting"]);
  command("projects_update", { archived: true });
  assert.deepEqual(state().mailbox, []);
  assert.deepEqual(state().inFlight, []);
  assert.deepEqual(state().unresolved.map(p => p.key), [asked]);
  remove();
  assert.deepEqual(state().unresolved[0].mail.target, { session: asked.session });
  release(asked);
  apply({ type: "taken", key: out });
  command("projects_update", { archived: false });
  ready(asked.session);
  ready(out.session);
  ready(orchestrator);
  assert.deepEqual(deliveries.slice(3), []);
  assert.deepEqual(list(), []);
});

cases.shelf = () => persisted(world => {
  const { a, b } = pair(world);
  world.remove();
  world.event(b.session, { type: "ended", reason: "normal", stranded: false, evidence: null });
  assert.deepEqual(world.state().retained.map(p => p.mail.message), [b.message]);
  assert.equal(world.cancel("nightly"), "not_found");
  world.ready(a.session);
  assert.equal(world.deliveries.length, 2);
});

cases.vacancy = () => persisted(({ projectId, worker, second, orchestrator, ready, bind, run, alarm, deliveries, state, list }) => {
  bind(null);
  const id = run("check", "research", 1);
  alarm(59_999);
  const row = state().timers.get(id);
  assert.equal(row.dueAt, row.setAt + 60_000);
  alarm(1);
  const [mail] = state().mailbox;
  assert.deepEqual(mail.source, { type: "timer", projectId, name: row.name, note: row.note, dueAt: row.dueAt });
  assert.deepEqual(mail.target, { leadOf: projectId, lead: "research" });
  assert.equal(mail.createdAt, row.dueAt);
  assert.match(mail.text, /^\[Timer: check\] Due 1970-01-01 00:01 UTC, set 1 minute before, for lead research of Ono\.\nCheck check$/);
  ready(worker);
  ready(orchestrator);
  assert.deepEqual(deliveries, []);
  assert.deepEqual(list().map(t => [t.lead, t.state]), [["research", "waiting"]]);
  bind(second);
  ready(second);
  assert.deepEqual(deliveries.map(d => [d.message, d.session, d.text]), [[id, second, mail.text]]);
});

cases.limit = () => persisted(({ state, projectId, other, worker, run, set, fire, attempt, apply, send, cmd, cancel, release, list, disk }) => {
  const original = fire("CAFÉ", "research");
  const key = attempt(worker);
  assert.equal(key.message, original);
  assert.equal(cancel("Café", "research"), "unconfirmed");
  assert.equal(set("Cafe\u0301", "research"), false);
  assert.equal(list()[0].state, "running");
  assert.equal(cancel(" café ", "research"), "unconfirmed");
  assert.equal(list()[0].state, "unconfirmed");
  const waiting = fire("cafe\u0301", "research");
  assert.equal(list()[0].state, "waiting");
  assert.equal(state().mailbox.length, 2);
  const foreign = run("CAFÉ", null, 10, other);
  run("CAFÉ", null);
  run("CAFÉ", "eng");
  for (let n = 0; n < 17; n++) run("timer" + n, n % 2 ? "eng" : null);
  assert.equal(list().length, 20);
  assert.equal(set(" café ", "eng"), true);
  assert.equal(state().timers.size, 20);
  const refuse = name => {
    const before = disk();
    const result = send(cmd("projects_timer_set", { projectId, lead: "eng", name, minutes: 4, note: "ignored" }));
    assert.deepEqual(result.error, { code: "too_many_timers", limit: 20 });
    assert.deepEqual(disk(), before);
  };
  refuse("new");
  apply({ type: "unresolved", key });
  assert.equal(state().mailbox[0].message, waiting);
  release(key);
  // There are 21, though the two waiting copies collapse to one list entry.
  assert.equal(list().length, 20);
  refuse("café");
  assert.equal(cancel("CAFÉ", "research"), "cancelled");
  assert.deepEqual(state().mailbox, []);
  assert.equal(cancel("CAFÉ", "eng"), "cancelled");
  assert.equal(cancel("CAFÉ", "eng"), "not_found");
  assert.equal(cancel("CAFÉ"), "cancelled");
  assert.equal(state().timers.get(foreign).name, "CAFÉ");
});

cases.suffix = () => persisted(({ state, projectId, other, run, fire, remove, cancel, bind }) => {
  const base = "🕰".repeat(64);
  const suffix = n => {
    const end = n === 1 ? " (research)" : " (research " + n + ")";
    return "🕰".repeat(64 - end.length) + end;
  };
  bind(null);
  const id = fire(base, "research");
  const implicit = run(base, null);
  const own = run(suffix(1), "eng");
  const foreign = run(suffix(2), null, 20, other);
  const before = state();
  remove();
  for (const timer of [implicit, foreign]) assert.deepEqual(state().timers.get(timer), before.timers.get(timer));
  const { lead, ...row } = before.timers.get(own);
  assert.equal(lead, "eng");
  assert.deepEqual(state().timers.get(own), { ...row, note: "[Lead: eng] " + row.note });
  const [mail] = state().mailbox;
  assert.equal(mail.message, id);
  assert.deepEqual(mail.target, { orchestratorOf: projectId });
  assert.deepEqual(mail.source, { ...before.mailbox[0].source, name: suffix(2), note: "[Lead: research] Check " + base });
  assert.equal([...mail.source.name].length, 64);
  assert.equal(cancel(suffix(2)), "cancelled");
  assert.deepEqual(state().timers.get(foreign), before.timers.get(foreign));
});

function frozen({ state, disk, effects }) {
  const memory = state();
  const saved = structuredClone(memory);
  const rows = disk();
  const count = effects.length;
  return () => {
    assert.deepEqual(disk(), rows, "ordered entries and alarm must stutter");
    assert.deepEqual(memory, saved, "no mutations through references");
    assert.deepEqual(state(), saved);
    assert.equal(effects.length, count, "no effects on refusal or interruption");
  };
}

cases.atomic = () => persisted(world => {
  const { projectId, other, second, worker, state, run, command, event, alarm, snapshot, send, cmd, remove, interrupt, reload } = world;
  const digest = snapshot().teamDigest;
  const request = (caller, value = digest) => cmd("projects_team_set", { projectId, digest: value, team: null }, caller);
  command("projects_update", { silentAfterMinutes: 1 });
  command("agents_unsupervise", { worker });
  event(worker, { type: "working" });
  const id = run("daily", "research", 1);
  const active = run("Daily", null);
  const own = run("later", "eng");
  const foreign = run("daily", null, 1, other);
  alarm(60_000);
  command("agents_prompt", { agentId: second, text: "keep", requestId: "unrelated" });
  const original = state();
  const lookup = message => state().mailbox.find(m => m.message === message);
  const unrelated = state().mailbox.filter(m => m.source.type === "prompt" || m.message === foreign);
  assert.equal(unrelated.length, 2);
  const silent = () => state().mailbox.filter(m => m.source.kind === "silent");
  assert.equal(silent().length, 1);
  assert.deepEqual(state().sessions.get(worker).silence.told, [{ leadOf: projectId, lead: "eng" }]);
  const unchanged = frozen(world);
  assert.equal(send(request("mcp")).error?.code, "forbidden");
  unchanged();
  assert.equal(send(request("viewer", "wrong")).error?.field, "digest");
  unchanged();
  interrupt();
  assert.throws(() => send(request("viewer")), /interrupted write/);
  unchanged();
  reload();
  unchanged();
  remove();
  assert.equal(state().projects.get(projectId).team, undefined);
  assert.deepEqual(state().timers.get(active), original.timers.get(active));
  assert.equal(state().timers.get(own).note, "[Lead: eng] Check later");
  assert.equal(lookup(id).source.name, "daily (research)");
  assert.deepEqual(state().sessions.get(worker).silence.told, [{ orchestratorOf: projectId }]);
  assert.equal(silent().length, 1);
  for (const mail of unrelated) assert.deepEqual(lookup(mail.message), mail);
  const once = frozen(world);
  assert.equal(send(request("viewer")).error?.field, "digest");
  once();
  remove();
  once();
});

// This base has no lead-prompt producer. Use an existing team's stored prompt
// for this guard only. All timers, including the waiting one, come from commands.
function vacantPrompt(retained) {
  return persisted(world => {
    const { state, bind, fire, send, cmd, projectId, snapshot, second, remove } = world;
    bind(null);
    const id = fire("waiting", "research");
    const before = frozen(world);
    const result = send(cmd("projects_team_set", { projectId, team: null, digest: snapshot().teamDigest }));
    assert.equal(result.error?.field, "team");
    assert.match(result.error.reason, /research/);
    before();
    bind(second);
    remove();
    const prompt = retained ? state().retained[0].mail : state().mailbox.find(m => m.source.type === "prompt");
    assert.deepEqual(prompt.target, { session: second });
    assert.deepEqual(state().mailbox.find(m => m.message === id).target, { orchestratorOf: projectId });
  }, a => {
    assert.ok(a.prompt(a.worker, "guard"));
    const mail = { ...a.state.mailbox[0], target: { leadOf: a.projectId, lead: "research" } };
    a.state = { ...a.state, mailbox: retained ? [] : [mail], retained: retained ? [{ mail, expiresAt: 900_000 }] : [] };
  });
}

cases.vacant_prompt = () => vacantPrompt(false);
cases.retained_prompt = () => vacantPrompt(true);

cases.taken = () => persisted(world => {
  const { a, b } = pair(world);
  world.bind(a.session);
  world.apply({ type: "taken", key: b });
  assert.equal(world.state().inFlight.length, 2);
  world.apply({ type: "unresolved", key: a });
  world.remove();
  assert.deepEqual(world.state().unresolved[0].mail.target, { session: a.session });
  world.apply({ type: "taken", key: a });
  assert.deepEqual(world.state().pendingConfirmations, [b, a]);
  assert.deepEqual(world.state().pendingSettles, []);
  assert.deepEqual(world.state().unresolved, []);
  assert.deepEqual(world.state().inFlight, []);
  world.ready(b.session);
  world.ready(a.session);
  assert.equal(world.deliveries.length, 2);
});

cases.composition = () => persisted(({ projectId, second, orchestrator, command, event, state, fire, remove }) => {
  command("projects_update", { silentAfterMinutes: 1 });
  event(second, { type: "working" });
  event(orchestrator, { type: "working" });
  const id = fire("migration", "research");
  const reports = () => state().mailbox.filter(m => m.source.kind === "silent");
  assert.equal(reports().length, 3);
  remove();
  assert.deepEqual(reports().map(m => [m.source.worker, m.target]), [[second, { orchestratorOf: projectId }]]);
  assert.deepEqual(state().mailbox.find(m => m.message === id).target, { orchestratorOf: projectId });
}, (a, second) => {
  // Older team subscriptions can overlap or point back at the new reader.
  const subscriptions = [[second, "eng"], [second, "research"], [a.orchestrator, "research"]];
  const supervisions = new Map(subscriptions.map(([worker, lead]) => {
    const id = worker + "." + lead;
    return [id, { id, worker, target: { leadOf: a.projectId, lead }, createdAt: 0, updatedAt: 0 }];
  }));
  a.state = { ...a.state, supervisions };
});
