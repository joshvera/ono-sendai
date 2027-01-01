// Real Miniflare driver for specs/role-host-wait.spock (`delete_wait_readme_timeout`, `replay_wait`, `configure_wait`).
// Runs real AccountOtp, Account, Machine, Store, ono-otp, and ono-mcp in workerd with SQLite storage and
// deterministic HOST_WAIT_MS timeout stepping. Never copies outcomes from the model.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { addTab } from "ono-otp/tabs";
import { empty } from "ono-otp/transition";
import { Draft } from "../../ono-otp/src/draft.ts";
import { Onod, Tab } from "../test/support/onod.ts";
import { accessFor, acknowledged, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const CONTEXT = { now: 0, inputId: "host-wait-drive", mailboxLimit: 50 };
const MODES = { Archiving: "archive", Erasing: "erase" };
const FROM_MODE = { archive: "Archiving", erase: "Erasing" };
const ACCOUNTS = Array.from({ length: 128 }, (_, i) => `a${i}`);
const ACCESS = accessFor(ACCOUNTS, ["mac"]);

/** Composes multiple single-occurrence replacements per source file without modifying test/support/breaking.mjs. */
function patchSources(label, edits) {
  const byFile = new Map();
  for (const [path, before, after] of edits) {
    const list = byFile.get(path) ?? [];
    list.push([before, after]);
    byFile.set(path, list);
  }
  const applied = new Set();
  return {
    name: `patch-${label}`,
    setup(build) {
      build.onLoad({ filter: /\.ts$/ }, ({ path: found }) => {
        for (const [suffix, list] of byFile) {
          if (!found.endsWith("/" + suffix)) continue;
          let source = readFileSync(found, "utf8");
          for (const [before, after] of list) {
            if (source.split(before).length !== 2) throw new Error(`stale patch (${label}) in ${suffix}: ${before}`);
            source = source.replace(before, () => after);
          }
          applied.add(suffix);
          return { contents: source, loader: "ts" };
        }
        return undefined;
      });
      build.onEnd(() => {
        for (const suffix of byFile.keys()) {
          if (!applied.has(suffix)) throw new Error(`unapplied patch (${label}) for ${suffix}`);
        }
      });
    },
  };
}

// Deterministic HOST_WAIT_MS controller inside the DO isolate (no wall-clock races).
const TIMER_HOOKS = [
  [
    "ono-worker/src/machine.ts",
    "const finish = (value: T | undefined) => {\n        clearTimeout(timer);\n        this.#listeners.delete(listener);\n        resolve(value);\n      };",
    "let _idx = -1;\n      const finish = (value: T | undefined) => {\n        clearTimeout(timer);\n        this.#listeners.delete(listener);\n        if (_idx >= 0) { const t = (globalThis as any).__onoTimers; if (t) t[_idx] = null; }\n        resolve(value);\n      };",
  ],
  [
    "ono-worker/src/machine.ts",
    "const timer = setTimeout(() => finish(undefined), ms);",
    "const timer = setTimeout(() => finish(undefined), ms === 30_000 ? 600_000 : ms);\n      if (ms === 30_000) { const t = (globalThis as any).__onoTimers ?? ((globalThis as any).__onoTimers = []); _idx = t.push(() => finish(undefined)) - 1; }",
  ],
  [
    "ono-worker/src/account.ts",
    "const principal = introduced(request);\n    this.#dropSilent();",
    "const principal = introduced(request);\n    const _u = new URL(request.url).pathname;\n    if (_u === \"/test/timers\") { const t = (globalThis as any).__onoTimers ?? []; return Response.json({ count: t.length, active: t.map((f: unknown, i: number) => f ? i : -1).filter((i: number) => i >= 0) }); }\n    const _e = /^\\/test\\/expire\\/(\\d+)$/.exec(_u);\n    if (_e) { const t = (globalThis as any).__onoTimers; t?.[Number(_e[1])]?.(); return Response.json({ ok: true }); }\n    if (_u === \"/test/reset-timers\") { (globalThis as any).__onoTimers = []; return Response.json({ ok: true }); }\n    this.#dropSilent();",
  ],
];

// Single-expression source mutants in packages/ono-worker/src/otp.ts paired with specs/role-host-wait.spock controls.
const FAULTS = {
  shipped_find_last: [
    ["ono-worker/src/otp.ts",
      'this.#emittedHostCommand(applied.value, "agents_delete")',
      'this.#replayHostCommand(applied.value, args.agentId, "agents_delete")'],
  ],
  shipped_ended_archive_waits: [
    ["ono-worker/src/otp.ts",
      'this.#emittedHostCommand(applied.value, "agents_delete")',
      'args.mode === "archive" ? this.#replayHostCommand(applied.value, args.agentId, "agents_delete") : this.#emittedHostCommand(applied.value, "agents_delete")'],
  ],
  shipped_ended_erase_waits: [
    ["ono-worker/src/otp.ts",
      'this.#emittedHostCommand(applied.value, "agents_delete")',
      'args.mode === "erase" ? this.#replayHostCommand(applied.value, args.agentId, "agents_delete") : this.#emittedHostCommand(applied.value, "agents_delete")'],
  ],
  readme_delete_timeout_as_failure: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      'return result === undefined ? no({ code: "unavailable", reason: "timed out" }) : result.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;'],
  ],
  delete_answers_early: [
    ["ono-worker/src/otp.ts",
      'return await this.#hostAnswer(this.#emittedHostCommand(applied.value, "agents_delete")) ?? ok(undefined);',
      "return ok(undefined);"],
  ],
  delete_failure_is_success: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      "return null;"],
  ],
  delete_waits_for_first: [
    ["ono-worker/src/otp.ts",
      'this.#emittedHostCommand(applied.value, "agents_delete")',
      '[...this.#state.pendingHostCommands.values()].find(other => workerOfCommand(other) === args.agentId && other.command.name === "agents_delete" && !other.confirmed)'],
  ],
  delete_ignores_tab: [
    ["ono-worker/src/otp.ts",
      "&& input.session === pending.session",
      ""],
  ],
  delete_checks_worker_not_tab: [
    ["ono-worker/src/otp.ts",
      "input.session === pending.session",
      "input.session === (ownerOf(this.#state, pending.session)?.id ?? pending.session)"],
  ],
  delete_checks_presence_before_result: [
    ["ono-worker/src/otp.ts",
      'if (input.type === "host_result" && input.request === pending.request && input.session === pending.session) return input.result;\n        // Only an adoption is given up without an answer when an older onod connects.\n        if (pending.command.name === "agents_adopt" && !this.#state.pendingHostCommands.has(pending.request)) {\n          return { type: "failed", reason: "The machine is connected with an ono that is too old to adopt an agent. Update it there." };\n        }',
      'if (pending.command.name === "agents_delete" && !this.#state.pendingHostCommands.has(pending.request)) return { type: "failed", reason: "vanished" };\n        if (input.type === "host_result" && input.request === pending.request && input.session === pending.session) return input.result;'],
  ],
  replay_effects_only: [
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, response.session.id, "agents_create")',
      'this.#emittedHostCommand(applied.value, "agents_create")'],
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, args.agentId, "agents_adopt")',
      'this.#emittedHostCommand(applied.value, "agents_adopt")'],
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, id, "agents_wake")',
      'this.#emittedHostCommand(applied.value, "agents_wake")'],
  ],
  adopt_replay_effects_only: [
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, args.agentId, "agents_adopt")',
      'this.#emittedHostCommand(applied.value, "agents_adopt")'],
  ],
  wake_replay_effects_only: [
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, id, "agents_wake")',
      'this.#emittedHostCommand(applied.value, "agents_wake")'],
  ],
  create_replay_effects_only: [
    ["ono-worker/src/otp.ts",
      'this.#replayHostCommand(applied.value, response.session.id, "agents_create")',
      'this.#emittedHostCommand(applied.value, "agents_create")'],
  ],
  replay_failure_is_success: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      "return null;"],
  ],
  replay_ignores_tab: [
    ["ono-worker/src/otp.ts",
      "&& input.session === pending.session",
      ""],
  ],
  replay_checks_worker_not_tab: [
    ["ono-worker/src/otp.ts",
      "input.session === pending.session",
      "input.session === (ownerOf(this.#state, pending.session)?.id ?? pending.session)"],
  ],
  replay_ignores_vanish: [
    ["ono-worker/src/otp.ts",
      'if (pending.command.name === "agents_adopt" && !this.#state.pendingHostCommands.has(pending.request))',
      "if (false)"],
  ],
  replay_timeout_as_failure: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      'return result === undefined ? no({ code: "unavailable", reason: "timed out" }) : result.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;'],
  ],
  configure_answers_early: [
    ["ono-worker/src/otp.ts",
      'return await this.#hostAnswer(this.#emittedHostCommand(applied.value, "agents_configure")) ?? this.#session(args.agentId);',
      "return this.#session(args.agentId);"],
  ],
  configure_failure_is_success: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      "return null;"],
  ],
  configure_waits_for_first: [
    ["ono-worker/src/otp.ts",
      'this.#emittedHostCommand(applied.value, "agents_configure")',
      '[...this.#state.pendingHostCommands.values()].find(other => workerOfCommand(other) === args.agentId && other.command.name === "agents_configure" && !other.confirmed)'],
  ],
  configure_ignores_tab: [
    ["ono-worker/src/otp.ts",
      "&& input.session === pending.session",
      ""],
  ],
  configure_checks_worker_not_tab: [
    ["ono-worker/src/otp.ts",
      "input.session === pending.session",
      "input.session === (ownerOf(this.#state, pending.session)?.id ?? pending.session)"],
  ],
  configure_timeout_as_failure: [
    ["ono-worker/src/otp.ts",
      'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;',
      'return result === undefined ? no({ code: "unavailable", reason: "timed out" }) : result.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;'],
  ],
};

const [suite, fault] = process.argv.slice(2);
if (!["delete", "replay", "configure"].includes(suite)) {
  throw new Error(`usage: role-host-wait.mjs <delete|replay|configure> [fault]`);
}
if (fault && !FAULTS[fault]) throw new Error(`unknown fault: ${fault}`);

const edits = [...TIMER_HOOKS, ...(fault ? FAULTS[fault] : [])];
const script = await bundled("../../src/index.ts", [patchSources(fault ?? suite, edits)]);

// Guarantee partial-boot cleanup without editing test/support/worker.mjs.
const listWorkerTmp = () => new Set(readdirSync(tmpdir()).filter(name => name.startsWith("ono-worker-")));
const cleanups = [];
async function closeAll() {
  for (const cleanup of cleanups.splice(0).reverse()) await cleanup().catch(() => {});
}
process.on("SIGINT", async () => { await closeAll(); process.exit(130); });
process.on("SIGTERM", async () => { await closeAll(); process.exit(143); });

let cloud = null;
async function ensureWorker() {
  if (cloud) return cloud;
  const before = listWorkerTmp();
  try {
    cloud = await Worker.start({ after: cb => cleanups.push(cb) }, { access: ACCESS, script });
    return cloud;
  } catch (error) {
    for (const name of listWorkerTmp()) {
      if (!before.has(name)) await rm(join(tmpdir(), name), { recursive: true, force: true }).catch(() => {});
    }
    throw error;
  }
}

async function resetTimers(account) {
  await cloud.fetch("/test/reset-timers", { token: tokenOf(account, "viewer") });
}
async function getTimers(account) {
  const res = await cloud.fetch("/test/timers", { token: tokenOf(account, "viewer") });
  return res.json();
}
async function expireTimer(account, idx) {
  await cloud.fetch(`/test/expire/${idx}`, { token: tokenOf(account, "viewer") });
}

let syncSeq = 0;
/** FIFO barrier on the host WebSocket so preceding host_result frames have run webSocketMessage + Machine#apply. */
async function syncHost(onod, account) {
  const request = `sync-${++syncSeq}`;
  onod.say({ type: "ask_unresolved", request, session: "__sync__" });
  await eventually(() => onod.heard.some(m => m.type === "unresolved_list" && m.request === request), "host ws sync");
  // Flush any HTTP/DO microtasks triggered by Machine#apply listeners.
  await cloud.view(account);
}

/** Runs an RPC and waits until EITHER it settles immediately OR registers a HOST_WAIT_MS timer. */
async function startCall(account, rpc, before) {
  const box = { settled: false, value: null, error: null, timerId: null, promise: rpc };
  rpc.then(
    value => { box.settled = true; box.value = value; },
    error => { box.settled = true; box.error = error; },
  );
  await eventually(async () => {
    if (box.settled) return true;
    const now = await getTimers(account);
    if (now.count > before) {
      box.timerId = before;
      return true;
    }
    return false;
  }, "call to settle or enter #hostAnswer wait");
  return box;
}

async function moveToSecondTab(account, onod, worker) {
  await acknowledged(onod);
  onod.disconnect();
  await eventually(async () => (await cloud.view(account)).hosts.some(({ id, online }) => id === "mac" && !online), "host offline");
  await cloud.change("sessions", worker.session, session => {
    const draft = new Draft({ ...empty, sessions: new Map([[session.id, session]]) }, CONTEXT);
    addTab(draft, session.id, "second");
    return draft.next.sessions.get(session.id);
  }, account);
  worker.ended = true;
  const tab2 = new Tab(onod, "second", worker.label);
  onod.tabs.set("second", tab2);
  await cloud.connect(onod, account);
  tab2.ready();
  await acknowledged(onod);
  await eventually(async () => (await cloud.tool("agents_get", { agentId: worker.agentId }, account)).agent.status === "idle", "Tab2 idle");
  return tab2;
}

async function setupTeam(account) {
  await ensureWorker();
  const onod = new Onod("mac");
  await cloud.connect(onod, account);
  const { project } = await cloud.tool("projects_create", { name: `P-${account}`, instructions: "Test." }, account);
  const open = async name => {
    const { agent } = await cloud.tool("agents_create", {
      idempotencyKey: `create-${account}-${name}`, harness: "claude-code", workspace: "file://mac/w", name, projectId: project.id,
    }, account);
    const tab = onod.tab(agent.id.slice("mac:".length));
    tab.ready();
    await eventually(async () => (await cloud.tool("agents_get", { agentId: agent.id }, account)).agent.status === "idle", `${name} idle`);
    return tab;
  };
  const boss = await open("boss");
  await cloud.tool("projects_orchestrate", { projectId: project.id, session: boss.agentId }, account, "viewer");
  const member = await open("member");
  return { onod, project, boss, member };
}

// ─── Suite 1: DeleteWait (`delete_wait_readme_timeout`) ──────────────────────

let seedCount = 0;

async function beginDelete() {
  const idx = seedCount++;
  const account = ACCOUNTS[idx % ACCOUNTS.length];
  if (idx >= ACCOUNTS.length) {
    await closeAll();
    cloud = null;
  }
  const { onod, project, member } = await setupTeam(account);
  const startTab = idx % 2 === 1 ? "Tab2" : "Tab1";
  let activeTab = member;
  if (startTab === "Tab2") activeTab = await moveToSecondTab(account, onod, member);
  await resetTimers(account);
  onod.answers = false;

  const reqs = [null, null];
  const reqTabs = [startTab, startTab];
  const real = ["Unasked", "Unasked"];
  const callers = [0, 1, 2].map(() => ({
    kind: "NoCall", box: null, req: null, timedOut: false,
  }));
  let sawTimeoutThenRestore = false;
  let sawEndedBeforeEraseOk = false;

  const tabNameOf = t => t === "Tab1" ? member.session : "second";
  const currentSession = async () => (await cloud.stored("sessions", account)).find(s => s.id === member.session);
  const pendingList = async () => (await cloud.stored("pendingHostCommands", account))
    .filter(e => e.command?.name === "agents_delete" && (e.worker ?? e.session) === member.session);

  return {
    async step(action, args) {
      switch (action) {
        case "call_live": {
          const [c, r, mode] = args;
          const s = await currentSession();
          if (!s || s.ended || callers[c].kind !== "NoCall" || real[r] !== "Unasked") return false;
          for (let q = 0; q < r; q++) if (real[q] === "Unasked") return false;
          for (let d = 0; d < c; d++) if (callers[d].kind === "NoCall") return false;

          const beforeHeard = onod.heard.length;
          const beforeTimers = (await getTimers(account)).count;
          const rpc = cloud.rpc("tools/call", {
            name: "agents_delete", arguments: { agentId: member.agentId, mode: MODES[mode] },
          }, tokenOf(account, "viewer"));
          const cmd = await eventually(() => onod.heard.slice(beforeHeard).find(m => m.type === "host_command" && m.command?.name === "agents_delete"), "delete host_command");
          const box = await startCall(account, rpc, beforeTimers);
          reqs[r] = cmd.request;
          reqTabs[r] = startTab;
          real[r] = { Pending: mode };
          callers[c] = { kind: { LiveDel: [mode, r] }, box, req: r, timedOut: false };
          return true;
        }
        case "call_ended": {
          const [c, mode] = args;
          const s = await currentSession();
          if (!s || !s.ended || callers[c].kind !== "NoCall") return false;
          for (let d = 0; d < c; d++) if (callers[d].kind === "NoCall") return false;

          const beforeTimers = (await getTimers(account)).count;
          const rpc = cloud.rpc("tools/call", {
            name: "agents_delete", arguments: { agentId: member.agentId, mode: MODES[mode] },
          }, tokenOf(account, "viewer"));
          const box = await startCall(account, rpc, beforeTimers);
          callers[c] = { kind: { EndedDel: mode }, box, req: null, timedOut: false };
          return true;
        }
        case "session_ends": {
          const s = await currentSession();
          if (!s || s.ended) return false;
          activeTab.end("normal", false);
          await acknowledged(onod);
          await syncHost(onod, account);
          return true;
        }
        case "host_answers": {
          const [r, tab, ok] = args;
          if (real[r] === "Unasked") return false;
          const beforeSession = await currentSession();
          const beforeArchived = beforeSession?.archived === true;
          const beforePending = (await pendingList()).find(e => e.request === reqs[r]);
          const tabMatchesOtp = tab === reqTabs[r];
          const otpActs = tabMatchesOtp && beforePending && !beforePending.confirmed;
          if (otpActs && ok && beforeSession?.ended && beforePending.command.args.mode === "erase") {
            sawEndedBeforeEraseOk = true;
          }
          onod.say({
            type: "host_result", request: reqs[r], session: tabNameOf(tab),
            result: ok ? { type: "ok" } : { type: "failed", reason: `fail-${r}` },
          });
          await syncHost(onod, account);
          if (tabMatchesOtp && typeof real[r] === "object" && "Pending" in real[r]) {
            real[r] = ok ? { Done: real[r].Pending } : "Failed";
          }
          const afterSession = await currentSession();
          const afterArchived = afterSession?.archived === true;
          if (beforeArchived && !afterArchived && callers.some(w => w.timedOut)) {
            sawTimeoutThenRestore = true;
          }
          return true;
        }
        case "host_timeout": {
          const [c] = args;
          const w = callers[c];
          if (!w.box || w.box.settled || w.box.timerId === null) return false;
          w.timedOut = true;
          await expireTimer(account, w.box.timerId);
          await w.box.promise;
          return true;
        }
        default: throw new Error(`unknown DeleteWait action ${action}`);
      }
    },
    async snapshot() {
      const s = await currentSession();
      const pending = await pendingList();
      const known = new Set(reqs.filter(Boolean));
      const stored = [0, 1].map(r => {
        const e = reqs[r] ? pending.find(p => p.request === reqs[r]) : undefined;
        if (!e) return [r, "NotStored"];
        const m = FROM_MODE[e.command.args.mode];
        return [r, e.confirmed ? { Certain: m } : { Unanswered: m }];
      });
      const extra = pending.filter(p => !known.has(p.request));
      assert.ok(extra.length <= 1, `unexpected extra delete marks: ${extra.length}`);
      const callerSnap = [0, 1, 2].map(c => {
        const w = callers[c];
        if (w.kind === "NoCall") {
          return [c, { kind: "NoCall", waiting_for: "None", outcome: "DelNone", timed_out: false }];
        }
        if (!w.box.settled) {
          return [c, { kind: w.kind, waiting_for: { Some: w.req ?? 0 }, outcome: "Waiting", timed_out: w.timedOut }];
        }
        const isErr = w.box.value?.result?.isError === true;
        return [c, { kind: w.kind, waiting_for: "None", outcome: isErr ? "HostFailed" : "Confirmed", timed_out: w.timedOut }];
      });
      return {
        tab: startTab,
        life: !s ? "Erased" : s.ended ? "Over" : "Running",
        archived: s?.archived === true,
        stored,
        stored_tab: [[0, reqTabs[0]], [1, reqTabs[1]]],
        mark: extra.length === 1,
        real: [[0, real[0]], [1, real[1]]],
        callers: callerSnap,
        saw_timeout_then_restore: sawTimeoutThenRestore,
        saw_ended_before_erase_ok: sawEndedBeforeEraseOk,
      };
    },
    async teardown() {
      onod.disconnect();
    },
  };
}

// ─── Suite 2: ReplayWait (`replay_wait`) ─────────────────────────────────────

const OPS = ["Adopt", "WakeNew", "WakeTab", "Create"];

async function beginReplay() {
  const idx = seedCount++;
  const account = ACCOUNTS[idx % ACCOUNTS.length];
  if (idx >= ACCOUNTS.length) {
    await closeAll();
    cloud = null;
  }
  const op = OPS[idx % OPS.length];
  const { onod, project, member } = await setupTeam(account);
  const cmdTab = op === "WakeTab" ? "Tab2" : "Tab1";

  let phase = "Idle";
  let targetReq = null;
  let tab1Name = null;
  let first = { called: false, calledWhilePending: false, box: null, timedOut: false, settledInPending: false };
  let replay = { called: false, calledWhilePending: false, box: null, timedOut: false, settledInPending: false };

  const createKey = `create-replay-${account}-${idx}`;
  const isOffered = (session) => eventually(async () => {
    const { hosts } = await cloud.tool("agents_adoptable", {}, account);
    return hosts.flatMap(h => h.agents).find(a => a.id.endsWith(`:${session}`));
  }, `${session} adoptable`);

  if (op === "Adopt") {
    onod.start("guest1", "Guest");
    await isOffered("guest1");
    tab1Name = "guest1";
  } else if (op === "WakeNew") {
    member.end("normal", false);
    await acknowledged(onod);
  } else if (op === "WakeTab") {
    // Seed an unconfirmed multi-tab agents_wake opening "second", exactly as tabs.test.mjs:233-262 does.
    member.end("normal", false);
    await acknowledged(onod);
    onod.answers = false;
    const initCall = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: member.agentId } }, tokenOf(account, "mcp")).catch(() => null);
    const cmd = await eventually(() => onod.heard.findLast(({ command }) => command?.name === "agents_wake"), "initial wake");
    onod.disconnect();
    await eventually(async () => (await cloud.view(account)).hosts.some(({ id, online }) => id === "mac" && !online), "host offline");
    await cloud.change("pendingHostCommands", cmd.request, stored => ({ ...stored, worker: member.session, session: "second" }), account);
    await initCall;
    await cloud.change("sessions", member.session, old => ({ ...old, ended: null, sequence: 0, tabs: [member.session, "second"] }), account);
    await cloud.connect(onod, account);
    const repeat = await eventually(() => onod.heard.find(({ command, session }) => command?.name === "agents_wake" && session === "second"), "repeated Tab2 wake");
    targetReq = repeat.request;
    tab1Name = member.session;
    phase = "Pending";
    await resetTimers(account);
    // Start a real waiting first caller on this pending Tab2 wake so first + replay both run through real #hostAnswer.
    const beforeTimers = (await getTimers(account)).count;
    const firstBox = await startCall(account, cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: member.agentId } }, tokenOf(account, "mcp")), beforeTimers);
    first = { called: true, calledWhilePending: false, box: firstBox, timedOut: false, settledInPending: firstBox.settled };
  }

  if (op !== "WakeTab") {
    await resetTimers(account);
    onod.answers = false;
  }

  const invokeOp = () => {
    switch (op) {
      case "Adopt":
        return cloud.rpc("tools/call", { name: "agents_adopt", arguments: { agentId: "mac:guest1", projectId: project.id } }, tokenOf(account, "mcp"));
      case "WakeNew":
      case "WakeTab":
        return cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId: member.agentId } }, tokenOf(account, "mcp"));
      case "Create":
        return cloud.rpc("tools/call", { name: "agents_create", arguments: { idempotencyKey: createKey, harness: "codex", workspace: "file://mac/w" } }, tokenOf(account, "mcp"));
    }
  };
  const cmdNameOf = () => ({ Adopt: "agents_adopt", WakeNew: "agents_wake", WakeTab: "agents_wake", Create: "agents_create" }[op]);
  const hasPending = async () => {
    if (!targetReq) return false;
    return (await cloud.stored("pendingHostCommands", account)).some(e => e.request === targetReq);
  };
  const tabNameOf = t => t === "Tab1" ? (tab1Name ?? "tab1-wrong") : "second";

  const outcomeOf = async (c, pendingNow) => {
    if (!c.called) return "RepNone";
    if (!c.box.settled) return "RepWaiting";
    if (c.box.value?.result?.isError === true) return "RepFailed";
    if (c.timedOut || c.settledInPending || pendingNow) return "StillStarting";
    return "Ready";
  };

  return {
    async step(action, args) {
      switch (action) {
        case "call_first": {
          if (phase !== "Idle" || first.called) return false;
          const beforeHeard = onod.heard.length;
          const beforeTimers = (await getTimers(account)).count;
          const rpc = invokeOp();
          const cmd = await eventually(() => onod.heard.slice(beforeHeard).find(m => m.type === "host_command" && m.command?.name === cmdNameOf()), `${op} host_command`);
          const box = await startCall(account, rpc, beforeTimers);
          targetReq = cmd.request;
          tab1Name = cmd.session;
          phase = "Pending";
          first = { called: true, calledWhilePending: false, box, timedOut: false, settledInPending: box.settled && await hasPending() };
          return true;
        }
        case "call_replay": {
          if (replay.called || (phase !== "Pending" && phase !== "Done")) return false;
          const wasPending = phase === "Pending";
          const beforeTimers = (await getTimers(account)).count;
          const box = await startCall(account, invokeOp(), beforeTimers);
          replay = { called: true, calledWhilePending: wasPending, box, timedOut: false, settledInPending: box.settled && await hasPending() };
          return true;
        }
        case "host_answers": {
          const [tab, ok] = args;
          if (phase !== "Pending") return false;
          const otpActs = tab === cmdTab;
          onod.say({
            type: "host_result", request: targetReq, session: tabNameOf(tab),
            result: ok ? { type: "ok" } : { type: "failed", reason: `fail-${op}` },
          });
          await syncHost(onod, account);
          if (otpActs) {
            phase = ok ? "Done" : "FailedByHost";
            if (op === "Create" && !ok) {
              const creations = await cloud.stored("creations", account);
              assert.ok(!creations.some(c => c.key === createKey), "failed agents_create must clear creations");
            }
          } else {
            // If a fault wrongly settled a waiter while still pending, note whether pending stayed true.
            const p = await hasPending();
            if (first.box?.settled && !first.timedOut && !first.box.value?.result?.isError) first.settledInPending = false;
            if (replay.box?.settled && !replay.timedOut && !replay.box.value?.result?.isError) replay.settledInPending = false;
            void p;
          }
          return true;
        }
        case "old_onod_connects": {
          if (op !== "Adopt" || phase !== "Pending") return false;
          onod.disconnect();
          await eventually(async () => (await cloud.view(account)).hosts.some(({ id, online }) => id === "mac" && !online), "host offline");
          onod.features = "effort,names";
          await cloud.connect(onod, account);
          await syncHost(onod, account);
          phase = "FailedOldOnod";
          return true;
        }
        case "timeout_first": {
          if (!first.box || first.box.settled || first.box.timerId === null) return false;
          first.timedOut = true;
          await expireTimer(account, first.box.timerId);
          await first.box.promise;
          first.settledInPending = await hasPending();
          return true;
        }
        case "timeout_replay": {
          if (!replay.box || replay.box.settled || replay.box.timerId === null) return false;
          replay.timedOut = true;
          await expireTimer(account, replay.box.timerId);
          await replay.box.promise;
          replay.settledInPending = await hasPending();
          return true;
        }
        default: throw new Error(`unknown ReplayWait action ${action}`);
      }
    },
    async snapshot() {
      const inPending = await hasPending();
      return {
        op,
        cmd_tab: cmdTab,
        phase,
        in_pending: inPending,
        first: {
          called: first.called,
          called_while_pending: first.calledWhilePending,
          waiting: first.called && !first.box.settled,
          outcome: await outcomeOf(first, inPending),
          timed_out: first.timedOut,
        },
        replay: {
          called: replay.called,
          called_while_pending: replay.calledWhilePending,
          waiting: replay.called && !replay.box.settled,
          outcome: await outcomeOf(replay, inPending),
          timed_out: replay.timedOut,
        },
      };
    },
    async teardown() {
      onod.disconnect();
    },
  };
}

// ─── Suite 3: ConfigureWait (`configure_wait`) ───────────────────────────────

async function beginConfigure() {
  const idx = seedCount++;
  const account = ACCOUNTS[idx % ACCOUNTS.length];
  if (idx >= ACCOUNTS.length) {
    await closeAll();
    cloud = null;
  }
  const { onod, member } = await setupTeam(account);
  const startTab = idx % 2 === 1 ? "Tab2" : "Tab1";
  if (startTab === "Tab2") await moveToSecondTab(account, onod, member);
  await resetTimers(account);
  onod.answers = false;

  const reqs = [null, null];
  const reqTabs = [startTab, startTab];
  const real = ["CfgUnasked", "CfgUnasked"];
  const callers = [0, 1].map(() => ({ called: false, box: null, timedOut: false }));
  const tabNameOf = t => t === "Tab1" ? member.session : "second";

  return {
    async step(action, args) {
      switch (action) {
        case "call_configure": {
          const [r] = args;
          if (real[r] !== "CfgUnasked") return false;
          for (let q = 0; q < r; q++) if (real[q] === "CfgUnasked") return false;
          const beforeHeard = onod.heard.length;
          const beforeTimers = (await getTimers(account)).count;
          const rpc = cloud.rpc("tools/call", {
            name: "agents_configure", arguments: { agentId: member.agentId, thinkingLevel: r === 0 ? "low" : "high" },
          }, tokenOf(account, "mcp"));
          const cmd = await eventually(() => onod.heard.slice(beforeHeard).find(m => m.type === "host_command" && m.command?.name === "agents_configure"), "configure host_command");
          const box = await startCall(account, rpc, beforeTimers);
          reqs[r] = cmd.request;
          reqTabs[r] = startTab;
          real[r] = "CfgPending";
          callers[r] = { called: true, box, timedOut: false };
          return true;
        }
        case "host_answers": {
          const [r, tab, ok] = args;
          if (real[r] === "CfgUnasked") return false;
          const beforePending = (await cloud.stored("pendingHostCommands", account)).some(e => e.request === reqs[r]);
          onod.say({
            type: "host_result", request: reqs[r], session: tabNameOf(tab),
            result: ok ? { type: "ok" } : { type: "failed", reason: `cfg-fail-${r}` },
          });
          await syncHost(onod, account);
          if (tab === reqTabs[r] && beforePending) {
            real[r] = ok ? "CfgDone" : "CfgFailed";
          }
          return true;
        }
        case "host_timeout": {
          const [r] = args;
          const w = callers[r];
          if (!w.box || w.box.settled || w.box.timerId === null) return false;
          w.timedOut = true;
          await expireTimer(account, w.box.timerId);
          await w.box.promise;
          return true;
        }
        default: throw new Error(`unknown ConfigureWait action ${action}`);
      }
    },
    async snapshot() {
      const pending = await cloud.stored("pendingHostCommands", account);
      const stored = [0, 1].map(r => [r, Boolean(reqs[r] && pending.some(e => e.request === reqs[r]))]);
      const callerSnap = [0, 1].map(r => {
        const w = callers[r];
        if (!w.called) return [r, { called: false, waiting_for: "None", outcome: "DelNone", timed_out: false }];
        if (!w.box.settled) return [r, { called: true, waiting_for: { Some: r }, outcome: "Waiting", timed_out: w.timedOut }];
        const isErr = w.box.value?.result?.isError === true;
        return [r, { called: true, waiting_for: "None", outcome: isErr ? "HostFailed" : "Confirmed", timed_out: w.timedOut }];
      });
      return {
        tab: startTab,
        stored,
        stored_tab: [[0, reqTabs[0]], [1, reqTabs[1]]],
        real: [[0, real[0]], [1, real[1]]],
        callers: callerSnap,
      };
    },
    async teardown() {
      onod.disconnect();
    },
  };
}

const begin = suite === "delete" ? beginDelete : suite === "replay" ? beginReplay : beginConfigure;

let run = null;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const request = JSON.parse(line);
    if (request.op === "quit") break;
    let outcome;
    if (request.op === "reset") {
      if (run) await run.teardown();
      run = await begin();
    } else {
      const name = request.action.split("::").pop();
      outcome = (await run.step(name, request.args ?? [])) ? "took" : "refused";
    }
    console.log(JSON.stringify({ outcome, state: await run.snapshot() }));
  }
} finally {
  if (run) await run.teardown().catch(() => {});
  await closeAll();
}
