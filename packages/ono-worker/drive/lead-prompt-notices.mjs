// The shipped Machine, Store and promotion view. Only the Durable Object SQLite
// API and the clock are local. Fire the earliest alarm requested by the Worker.
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock } from "node:test";
import { empty } from "ono-otp/transition";
import { prepare, World } from "../../ono-otp/drive/world.ts";
import { Machine } from "../src/machine.ts";
import { Store } from "../src/store.ts";
import { view } from "../src/view.ts";

const minute = 60_000;
function fixture(run) {
  const a = new World();
  a.online("boss");
  a.online("lab");
  const projectId = a.project("Here");
  const boss = a.open(projectId, "boss");
  const research = a.open(projectId, "lab");
  const next = a.open(projectId, "lab");
  const elsewhere = a.project("Elsewhere");
  const other = a.open(elsewhere, "boss");
  const projects = new Map(a.state.projects);
  for (const [id, session] of [[projectId, boss], [elsewhere, other]]) {
    const duty = { vacantSince: null, toldVacant: false };
    const here = id === projectId;
    projects.set(id, {
      ...projects.get(id), silentAfterMinutes: null, orchestrator: { session },
      workerRoles: { eng: "Engineering", research: "Research" },
      roleBindings: { eng: session, ...(here && { research }) },
      team: { orchestrator: "eng", leads: { eng: duty, ...(here && { research: duty }) } },
    });
  }
  const db = new DatabaseSync(":memory:");
  let alarm = Infinity;
  const storage = {
    sql: { exec(query, ...args) {
      if (/^\s*CREATE/.test(query)) return db.exec(query);
      const rows = db.prepare(query).all(...args);
      return Object.assign(rows, { toArray: () => rows });
    } },
    transactionSync(work) {
      db.exec("BEGIN");
      try { work(); db.exec("COMMIT"); }
      catch (error) { db.exec("ROLLBACK"); throw error; }
    },
    setAlarm(at) { alarm = at; },
  };
  mock.timers.enable({ apis: ["Date"], now: a.clock });
  try {
    new Store(storage).commit(empty, { ...a.state, projects }, { fired: false, asked: [] });
    let machine;
    const reload = () => { machine = new Machine(new Store(storage)); };
    reload();
    const state = () => machine.state;
    const deliveries = [];
    function apply(input) {
      const result = machine.apply(prepare(input), ({ effects }) => {
        for (const effect of effects) if (effect.type === "deliver") deliveries.push(effect.delivery);
      });
      if (!result.ok) throw new Error(JSON.stringify({ input, error: result.error }));
      return result.value.response;
    }
    function pass(ms) {
      const end = Date.now() + ms;
      while (alarm <= end) {
        mock.timers.tick(alarm - Date.now());
        alarm = Infinity;
        apply({ type: "alarm" });
        if (alarm <= Date.now()) throw new Error("alarm did not advance");
      }
      mock.timers.tick(end - Date.now());
    }
    const event = (session, event) => {
      const sequence = state().sessions.get(session).sequence + 1;
      const id = session + "." + sequence;
      apply({ type: "event", event: { session, sequence, id, event } });
      return id;
    };
    const ready = session => event(session, { type: "ready" });
    const command = (name, args) => apply({ type: "command", command: { name, args } });
    const prompt = (agentId, requestId) => command("agents_prompt", { agentId, requestId, text: requestId });
    const ack = ({ text, ...key }) => apply({ type: "reply", key, result: { type: "delivered" } });
    return run({
      projectId, boss, research, next, elsewhere, other, state, reload, deliveries,
      apply, pass, event, ready, command, prompt, ack, alarmAt: () => alarm,
    });
  } finally {
    mock.timers.reset();
    db.close();
  }
}

function notice(offline) {
  return fixture(({ projectId, boss, research, ready, event, apply, prompt, state, reload, deliveries, pass, ack }) => {
    ready(boss);
    if (offline) apply({ type: "connection", host: { id: "lab", online: false } });
    const turn = offline ? null : event(research, { type: "working" });
    const sent = prompt(research, "for-research");
    assert.equal(sent.submission.status, "queued");
    assert.deepEqual(sent.waitsBehind, offline ? null : { turn, ahead: 0 });
    const [mail] = state().mailbox;
    assert.deepEqual(mail.target, { leadOf: projectId, lead: "research" });
    reload();
    pass((offline ? 5 : 20) * minute - 1);
    assert.deepEqual(deliveries, []);
    pass(1);
    assert.deepEqual(deliveries.map(d => d.session), [boss]);
    const [wake] = deliveries;
    assert.ok(wake.text.startsWith(offline ? "[Supervision: stuck]" : "[Supervision: waiting]"));
    assert.ok(wake.text.includes(research) && wake.text.includes("for-research"));
    assert.ok(wake.text.includes(offline ? "offline" : turn));
    assert.equal(state().toldWaits.has(mail.message), false);
    ack(wake);
    reload();
    if (offline) assert.deepEqual(state().stuck.get(mail.message).told, ["offline"]);
    else assert.equal(state().toldWaits.get(mail.message), projectId);
    ready(boss);
    pass(21 * minute);
    assert.deepEqual(deliveries, [wake]);
    assert.equal(state().mailbox[0].message, mail.message);
    return deliveries.length;
  });
}

export const offline = () => notice(true);
export const busy = () => notice(false);

export function promotion() {
  return fixture(({ projectId, boss, research, next, elsewhere, other, event, prompt, state, reload, command, deliveries, ready, ack }) => {
    for (const session of [boss, research, other]) event(session, { type: "working" });
    prompt(boss, "for-eng");
    prompt(research, "for-research");
    prompt(other, "elsewhere");
    event(research, { type: "blocked", record: null, on: "permission" });
    reload();
    const waiting = () => view(state(), []).projects.map(p => p.waiting);
    assert.deepEqual(state().mailbox.map(m => m.target), [
      { leadOf: projectId, lead: "eng" }, { leadOf: projectId, lead: "research" },
      { leadOf: elsewhere, lead: "eng" }, { orchestratorOf: projectId },
    ]);
    const before = waiting();
    command("projects_orchestrate", { projectId, session: next });
    ready(next);
    assert.equal(deliveries[0].text, "for-eng");
    ack(deliveries[0]);
    ready(next);
    assert.match(deliveries[1].text, /^\[Supervision: blocked\]/);
    ack(deliveries[1]);
    reload();
    assert.deepEqual(deliveries.map(d => d.session), [next, next]);
    assert.deepEqual(before, [deliveries.length, 1]);
    assert.deepEqual(waiting(), [0, 1]);
    return deliveries.length;
  });
}

export function designated() {
  return fixture(({ boss, event, prompt, state, pass, apply, deliveries, alarmAt }) => {
    const turn = event(boss, { type: "working" });
    assert.deepEqual(prompt(boss, "for-eng").waitsBehind, { turn, ahead: 0 });
    assert.equal(alarmAt(), Infinity, "no alarm for a report to the busy holder about itself");
    pass(21 * minute);
    apply({ type: "connection", host: { id: "boss", online: false } });
    pass(6 * minute);
    assert.equal(state().stuck.size, 0);
    assert.deepEqual(state().mailbox.map(m => m.text), ["for-eng"]);
    return deliveries.length;
  });
}

export function change_tab() {
  return fixture(({ projectId, boss, research, next, command, ready, prompt, state, pass, apply, reload, deliveries }) => {
    apply({ type: "connection", host: { id: "lab", online: false } });
    prompt(research, "for-research");
    pass(5 * minute);
    const alerts = () => state().mailbox.filter(m => m.source.kind === "stuck").map(m => m.source.worker);
    assert.deepEqual(alerts(), [research]);
    // The same cause in a different tab. The alert about the previous one was never read.
    command("projects_role", { projectId, role: "research", session: next });
    reload();
    assert.deepEqual(alerts(), []);
    ready(boss);
    pass(5 * minute - 1);
    assert.deepEqual(deliveries, []);
    pass(1);
    assert.deepEqual(alerts(), [next]);
    assert.deepEqual(deliveries.map(d => d.session), [boss]);
    assert.ok(deliveries[0].text.includes(next));
    return deliveries.length;
  });
}

export function change_turn() {
  return fixture(({ projectId, boss, research, next, command, ready, prompt, pass, event, reload, deliveries }) => {
    ready(boss);
    event(research, { type: "working" });
    prompt(research, "for-research");
    pass(19 * minute);
    command("projects_role", { projectId, role: "research", session: null });
    pass(2 * minute);
    assert.deepEqual(deliveries, []);
    reload();
    const turn = event(next, { type: "working" });
    command("projects_role", { projectId, role: "research", session: next });
    assert.deepEqual(deliveries.map(d => d.session), [boss]);
    assert.ok(deliveries[0].text.includes(turn));
    return deliveries.length;
  });
}

// A second, direct prompt keeps the grouped wake alive after the role changes tabs.
function grouped(late) {
  return fixture(({ projectId, boss, research, next, ready, apply, prompt, command, pass, reload, state, deliveries, ack }) => {
    ready(boss);
    apply({ type: "connection", host: { id: "lab", online: false } });
    prompt(research, "role-prompt");
    prompt(next, "direct-prompt");
    const [role, direct] = state().mailbox;
    assert.deepEqual(role.target, { leadOf: projectId, lead: "research" });
    assert.deepEqual(direct.target, { session: next });
    const notices = () => state().mailbox.filter(m => m.source.kind === "stuck").map(m => m.source);
    pass(5 * minute);
    reload();
    const [original] = deliveries;
    assert.equal(original.session, boss);
    const { text, ...key } = original;
    assert.match(text, /2 agents/);
    const [first, companion] = notices();
    assert.deepEqual([first.prompt, first.worker], [role.message, research]);
    assert.deepEqual([companion.prompt, companion.worker], [direct.message, next]);
    const pending = () => state().inFlight.find(p => p.key.attempt === key.attempt);
    command("projects_role", { projectId, role: "research", session: next });
    reload();
    assert.deepEqual(notices(), [companion]);
    assert.deepEqual(pending().key, key);
    assert.deepEqual(new Set(pending().mail.source.events), new Set([first.eventId, companion.eventId]));
    if (!late) ack(original);
    reload();
    pass(5 * minute - 1);
    assert.deepEqual(notices(), late ? [companion] : []);
    pass(1);
    reload();
    const successor = notices().find(n => n.prompt === role.message);
    assert.equal(successor.worker, next);
    if (late) ack(original);
    reload();
    assert.deepEqual(notices(), [successor], "the original receipt must settle only its unchanged companion");
    assert.equal(pending(), undefined);
    if (late) assert.notEqual(successor.eventId, first.eventId);
    ready(boss);
    // A retry during the second five minutes must still be the original wake.
    for (const d of deliveries) if (d.attempt === key.attempt) assert.deepEqual(d, original);
    const fresh = deliveries.filter(d => d.attempt !== key.attempt);
    assert.equal(fresh.length, 1);
    const [wake] = fresh;
    assert.equal(wake.session, boss);
    assert.match(wake.text, /^\[Supervision: stuck\]/);
    assert.ok(wake.text.includes(next) && wake.text.includes("role-prompt"));
    assert.ok(!wake.text.includes("direct-prompt"));
    assert.deepEqual(state().inFlight.find(p => p.key.attempt === wake.attempt).mail.source.events, [successor.eventId]);
    ack(wake);
    reload();
    ready(boss);
    pass(6 * minute);
    assert.deepEqual(notices(), []);
    assert.deepEqual(deliveries.filter(d => d.attempt !== key.attempt), [wake]);
    return new Set(deliveries.map(d => d.attempt)).size;
  });
}

export const grouped_late = () => grouped(true);
export const grouped_early = () => grouped(false);
