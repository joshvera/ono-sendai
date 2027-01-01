// Drives specs/role-change-worker.spock against the real shipped ono-worker in Miniflare (workerd)
// with SQLite Durable Object storage, two simulated onod hosts, Viewer/Token over /mcp, and a
// deterministic pause gate for `yields` (zero arbitrary sleeps).
//
// Args: <model> [fault]
//   model: "worker" | "move_destinations" | "yields"
//   fault: optional key in FAULTS (paired single-occurrence source mutant)
import { createInterface } from "node:readline";
import { workerOfCommand } from "ono-otp/tabs";
import { patching } from "../test/support/breaking.mjs";
import { Onod, Tab } from "../test/support/onod.ts";
import { accessFor, bundled, eventually, tokenOf, Worker } from "../test/support/worker.mjs";

const ACCOUNT = "ono-worker/src/account.ts";
const ACCESS = "ono-worker/src/access.ts";
const MACHINE = "ono-worker/src/machine.ts";
const PROTOCOL = "ono-worker/src/protocol.ts";
const OTP = "ono-worker/src/otp.ts";
const PROJECTS = "ono-otp/src/projects.ts";

// Exact wire refusal strings (RFD 0018 §4 / packages/ono-mcp/src/errors.ts).
const NOT_CURRENT_WIRE = "This is not a current tab of this project on this host.";
const NOT_HERE_WIRE = JSON.stringify({
  code: "forbidden",
  retry: "never",
  message: "The session does not belong to the specified project.",
});
const FORBIDDEN_MESSAGE =
  "Only the viewer or this project's orchestrator can change roles. A holder may give up its own role. Agents must use change_role through ono mcp handoff.";
const FORBIDDEN_WIRE = JSON.stringify({ code: "forbidden", retry: "never", message: FORBIDDEN_MESSAGE });
const ORCH_PROTECTED_MESSAGES = new Set([
  "This session orchestrates a project. Choose another orchestrator with projects_orchestrate first.",
  "This session orchestrates an archived project, and has the role again with it. Restore the project and choose another orchestrator with projects_orchestrate first.",
]);
const HOST_FAIL_REASON = "host close failed";

const AGENTS = ["Boss", "Member", "By", "Far"];
const ROLES = ["Orch", "Build"];
const PROJECT_NAMES = ["Mine", "Other"];
const ALL_TAB_SPEAKERS = new Set([
  "Mac:BossTab:Mine",
  "Linux:BossTab:Mine",
  "Mac:BossTab:Other",
  "Mac:MemberTab:Mine",
  "Mac:NextTab:Mine",
  "Mac:ByTab:Mine",
  "Linux:FarTab:Other",
  "Linux:FarTab:Mine",
]);
const YIELDS_TAB_SPEAKERS = new Set([
  "Mac:BossTab:Mine",
  "Mac:MemberTab:Mine",
  "Mac:NextTab:Mine",
]);
const ALONE_TAB_SPEAKERS = new Set(["Mac:MemberTab:Mine"]);
const YIELDS_RACES_TAB_SPEAKERS = new Set(["Mac:BossTab:Mine"]);
const OTHER_TAB_SPEAKERS = new Set(["Linux:FarTab:Other"]);
const ALLOWED_MODELS = new Set([
  "worker", "move_destinations", "move_from_other", "alone", "yields", "yields_here_race", "yields_authority_race",
]);

const BASE_EDITS = [
  [
    MACHINE,
    "  get state(): State {\n    return this.#state;\n  }",
    `  get state(): State {
    return this.#state;
  }
  commitDriveState(next: State): void {
    this.#store.commit(this.#state, next, { fired: false, asked: [] });
    this.#state = next;
  }`,
  ],
  [
    ACCOUNT,
    'import { ownerOf, tabFor, tabOf, tabsOf, workerOf } from "ono-otp/tabs";',
    'import { addTab, ownerOf, tabFor, tabOf, tabsOf, workerOf } from "ono-otp/tabs";\nimport { Draft } from "../../ono-otp/src/draft.ts";\nimport { transition as driveTransition } from "ono-otp/transition";',
  ],
  [
    ACCOUNT,
    "  readonly #watchers = new Set<() => void>();",
    `  readonly #watchers = new Set<() => void>();
  #driveGate: { released: boolean; release: () => void; settled: Promise<string>; finish: (why: string) => void } | null = null;
  driveResume(workerId: string, nextTab: string): void {
    const before = this.#machine.state;
    const draft = new Draft(before, { now: Date.now(), inputId: "drive-resume", mailboxLimit: 50 });
    addTab(draft, workerId, nextTab);
    this.#machine.commitDriveState(draft.next);
  }
  driveGateStatus(): { waiting: boolean } {
    return { waiting: this.#driveGate !== null };
  }
  async driveGateRelease(): Promise<{ why: string }> {
    const gate = this.#driveGate;
    if (!gate) return { why: "none" };
    gate.released = true;
    gate.release();
    const why = await gate.settled;
    if (this.#driveGate === gate) this.#driveGate = null;
    return { why };
  }`,
  ],
];

// Deterministic pause gate injected between arrival current() and callTool(otp, change) for `yields`.
const WAIT_EDITS = [
  [
    ACCOUNT,
    'void this.#changeRole(socket, host, message).then(answer, () => answer("Unknown outcome. Check the project before trying again."));',
    'void this.#changeRole(socket, host, message).then(answer, () => answer("Unknown outcome. Check the project before trying again.")).finally(() => { this.#driveGate?.finish("done"); });',
  ],
  [
    ACCOUNT,
    'if (!current()) return "This is not a current tab of this project on this host.";',
    `if (!current()) return "This is not a current tab of this project on this host.";
    const __arrivalState = this.#machine.state;
    let __release!: () => void;
    let __finish!: (why: string) => void;
    const __held = new Promise<void>(resolve => { __release = resolve; });
    const __settled = new Promise<string>(resolve => { __finish = resolve; });
    this.#driveGate = { released: false, release: __release, settled: __settled, finish: __finish };
    await __held;`,
  ],
  [
    ACCOUNT,
    '      case "host_command": return this.#send(effect.host, effect);',
    '      case "host_command": if (this.#driveGate?.released) this.#driveGate.finish("waiting"); return this.#send(effect.host, effect);',
  ],
];

// Paired single-occurrence source mutants (M2 `archive_waits_for_another` belongs to role-host-wait / otp.ts).
const FAULTS = {
  token_is_viewer: [[ACCOUNT, "caller: reader", 'caller: "viewer"']],
  believes_header: [[
    ACCESS,
    "inner.headers.set(HEADER, JSON.stringify(principal));",
    "if (!inner.headers.has(HEADER)) inner.headers.set(HEADER, JSON.stringify(principal));",
  ]],
  believes_argument: [[
    ACCOUNT,
    "caller: { host, tab: session }",
    'caller: { host, tab: typeof change.arguments.expectedSession === "string" ? change.arguments.expectedSession.split(":")[1] : session }',
  ]],
  passes_no_caller: [[ACCOUNT, "caller: { host, tab: session }", 'caller: "viewer"']],
  other_host_speaks: [[ACCOUNT, "return worker?.host === host ? worker : undefined;", "return worker;"]],
  old_tab_speaks: [[ACCOUNT, "const worker = workerOf(this.#machine.state, tab);", "const worker = ownerOf(this.#machine.state, tab);"]],
  ended_tab_speaks: [[ACCOUNT, "&& !tab.ended && tab.assignment.projectId === project", "&& tab.assignment.projectId === project"]],
  any_project: [[ACCOUNT, "&& !tab.ended && tab.assignment.projectId === project", "&& !tab.ended"]],
  skips_here_project: [[
    ACCOUNT,
    'case "projects_orchestrate": return command.args.projectId === project;',
    'case "projects_orchestrate": return true;',
  ]],
  skips_here_batch: [[ACCOUNT, "sessions?.every(member) === true", "true"]],
  skips_here_destination: [[ACCOUNT, "(command.args.projectId === null || command.args.projectId === project)", "true"]],
  only_null_move: [[
    ACCOUNT,
    "(command.args.projectId === null || command.args.projectId === project)",
    "(command.args.projectId === null)",
  ]],
  skips_here_delete: [[ACCOUNT, 'case "agents_delete": return member(command.args.agentId);', 'case "agents_delete": return true;']],
  unlisted_tool: [
    [PROTOCOL, '"projects_update", "agents_delete"),', '"projects_update", "agents_delete", "agents_prompt"),'],
    [ACCOUNT, "default: return false;", "default: return true;"],
  ],
  unlisted_parses: [[PROTOCOL, '"projects_update", "agents_delete"),', '"projects_update", "agents_delete", "agents_prompt"),']],
  delete_answers_early: [[OTP, 'return await this.#hostAnswer(this.#emittedHostCommand(applied.value, "agents_delete")) ?? ok(undefined);', "return ok(undefined);"]],
  failure_is_success: [[OTP, 'return result?.type === "failed" ? no({ code: "unavailable", reason: result.reason }) : null;', "return null;"]],
  any_target: [
    [PROJECTS, 'if (member !== projectId && member !== null) return { code: "session_in_other_project" };', 'if (false) return { code: "session_in_other_project" };'],
    [PROJECTS, 'if (session.assignment.projectId !== projectId) return { code: "not_a_member" };', 'if (false) return { code: "not_a_member" };'],
  ],
  // Yields-only mutants (composed with WAIT_EDITS).
  no_second_look: [[
    ACCOUNT,
    "run: command => current() && command.name === change.name && here(command)",
    "run: command => command.name === change.name && here(command)",
  ]],
  replaced_socket_writes: [[
    ACCOUNT,
    "return !linkOf(socket).retired && socket.readyState === OPEN && tab && !tab.ended",
    "return tab && !tab.ended",
  ]],
  here_on_arrival: [[
    ACCOUNT,
    "const member = (id: string) => this.#machine.state.sessions.get(id)?.assignment.projectId === project;",
    "const member = (id: string) => __arrivalState.sessions.get(id)?.assignment.projectId === project;",
  ]],
  authority_on_arrival: [[
    ACCOUNT,
    "caller: { host, tab: session }",
    'caller: (() => { const __r = driveTransition(__arrivalState, { type: "command", command, caller: { host, tab: session } }, { now: Date.now(), inputId: "arr", mailboxLimit: 50 }); return !__r.ok && __r.error.code === "forbidden" ? { host, tab: session } : "viewer"; })()',
  ]],
};

const [model, fault] = process.argv.slice(2);
if (!ALLOWED_MODELS.has(model)) throw new Error("unknown model " + model);
if (fault !== undefined && !FAULTS[fault]) throw new Error("unknown control " + fault);
const waits = model === "yields" || model === "yields_here_race" || model === "yields_authority_race";
const edits = [...BASE_EDITS, ...(waits ? WAIT_EDITS : []), ...(fault ? FAULTS[fault] : [])];
const script = await bundled("../../drive/role-changes-entry.mjs", [patching(fault ?? model, edits)]);

const cleanups = [];
async function disposeAll() {
  for (const cleanup of cleanups.splice(0)) await cleanup();
}
for (const sig of ["SIGINT", "SIGTERM"]) {
  process.on(sig, () => {
    void disposeAll().finally(() => process.exit(1));
  });
}

const ACCOUNTS = 1_000;
const HOSTS = ["mac", "linux"];
let worker;
let accounts = [];
async function nextAccount() {
  if (!accounts.length) {
    await disposeAll();
    accounts = Array.from({ length: ACCOUNTS }, (_, n) => "rc" + n);
    worker = await Worker.start({ after: cleanup => cleanups.push(cleanup) }, { access: accessFor(accounts, HOSTS), script });
  }
  return accounts.pop();
}

// ─── Ground-truth RFD 0018 §4 verdict (independent of worker code) ──────────

const hostOf = agent => (agent === "Far" ? "Linux" : "Mac");
const placeTag = place => (typeof place === "object" && "In" in place ? place.In : place);

function holds(world, role, agent) {
  return world.held[role] === agent && !world.archived && world.life[agent] === "Live";
}

function speakerOf(world, from) {
  if (from === "Viewer") return "Anyone";
  if (typeof from === "object" && "Token" in from) return "Nobody";
  const { host, tab, project } = from.Speaks;
  const memberTab = world.resumed ? "NextTab" : "MemberTab";
  const of = host === "Mac" && tab === "BossTab" ? "Boss"
    : host === "Mac" && tab === memberTab ? "Member"
    : host === "Mac" && tab === "ByTab" ? "By"
    : host === "Linux" && tab === "FarTab" ? "Far"
    : null;
  if (!of) return "Nobody";
  return world.life[of] !== "Ended" && placeTag(world.place[of]) === project ? of : "Nobody";
}

function hasSay(world, who, role, leaves) {
  if (who === "Anyone") return true;
  if (who === "Nobody") return false;
  return holds(world, "Orch", who) || (leaves && holds(world, role, who));
}

function touchesWithoutSay(before, after, who) {
  for (const r of ROLES) {
    const changed = before.held[r] !== after.held[r]
      || before.last[r] !== after.last[r]
      || (!before.archived && after.archived && (before.held[r] !== null || before.last[r] !== null))
      || AGENTS.some(a => before.held[r] === a && before.life[a] === "Live" && after.life[a] !== "Live");
    const nobodyGetsIt = !AGENTS.some(a => holds(after, r, a));
    if (changed && !hasSay(before, who, r, nobodyGetsIt)) return true;
  }
  return false;
}

function wouldAsViewer(before, command) {
  const next = {
    place: { ...before.place },
    life: { ...before.life },
    held: { ...before.held },
    last: { ...before.last },
    archived: before.archived,
    created: before.created,
    renamed: { ...before.renamed },
    resumed: before.resumed,
    mac_online: true,
  };
  const refile = (batch, to) => {
    for (const a of batch) {
      next.place[a] = to;
      for (const r of ROLES) {
        if (next.held[r] === a) next.held[r] = null;
        if (next.last[r] === a) next.last[r] = null;
      }
    }
  };
  if (command === "Shelve") {
    next.archived = true;
    return next;
  }
  if (command === "Prompt") return next;
  const [[kind, payload]] = Object.entries(command);
  if (kind === "Move") {
    const [dest, batch] = payload;
    if (dest !== "None" && dest.Some === "Mine" && before.archived) return next;
    const to = dest === "None" ? "Nowhere" : { In: dest.Some };
    const moving = batch.filter(a => placeTag(before.place[a]) !== placeTag(to));
    refile(moving, to);
  } else if (kind === "Create") {
    refile(payload, "New");
    next.created = true;
  } else if (kind === "Archive") {
    const a = payload;
    if (before.held.Orch !== a && before.life[a] !== "Ended") next.life[a] = "Closing";
  } else if (kind === "Rename") {
    next.renamed[payload] = true;
  }
  return next;
}

function lacksSay(before, who, command) {
  if (typeof command === "object" && "Give" in command) {
    const [role, to] = command.Give;
    return !hasSay(before, who, role, to === "None");
  }
  if (typeof command === "object" && "GiveExpecting" in command) {
    return !hasSay(before, who, "Build", false);
  }
  return touchesWithoutSay(before, wouldAsViewer(before, command), who);
}

function reachesElsewhere(before, project, command) {
  if (command === "Prompt") return true;
  if (command === "Shelve") return project !== "Mine";
  const [[kind, payload]] = Object.entries(command);
  switch (kind) {
    case "Archive": return placeTag(before.place[payload]) !== project;
    case "Move": {
      const [dest, batch] = payload;
      const destProj = dest === "None" ? null : dest.Some;
      return (destProj !== null && destProj !== project) || batch.some(a => placeTag(before.place[a]) !== project);
    }
    case "Create": return payload.some(a => placeTag(before.place[a]) !== project);
    case "Rename": return payload !== project;
    case "Give":
    case "GiveExpecting": return project !== "Mine";
    default: throw new Error("unknown command " + JSON.stringify(command));
  }
}

function strays(before, after, from) {
  if (from === "Viewer" || (typeof from === "object" && "Token" in from)) return false;
  const { project } = from.Speaks;
  for (const a of AGENTS) {
    const bp = placeTag(before.place[a]);
    const ap = placeTag(after.place[a]);
    if (bp !== project && bp !== "Nowhere" && (bp !== ap || before.life[a] !== after.life[a])) return true;
    for (const p of PROJECT_NAMES) {
      if (p !== project && bp !== p && ap === p) return true;
    }
  }
  for (const p of PROJECT_NAMES) {
    if (p !== project && before.renamed[p] !== after.renamed[p]) return true;
  }
  if (project !== "Mine" && (before.held.Orch !== after.held.Orch || before.held.Build !== after.held.Build || before.archived !== after.archived)) {
    return true;
  }
  return false;
}

function sameWorld(a, b, ignoreMacOnline = false) {
  for (const agent of AGENTS) {
    if (placeTag(a.place[agent]) !== placeTag(b.place[agent])) return false;
    if (a.life[agent] !== b.life[agent]) return false;
  }
  for (const role of ROLES) {
    if (a.held[role] !== b.held[role]) return false;
    if (a.last[role] !== b.last[role]) return false;
  }
  if (a.archived !== b.archived || a.created !== b.created || a.resumed !== b.resumed) return false;
  for (const p of PROJECT_NAMES) {
    if (a.renamed[p] !== b.renamed[p]) return false;
  }
  return ignoreMacOnline || a.mac_online === b.mac_online;
}

function judgeStep(before, after, who, from, command, answer) {
  const lacks = lacksSay(before, who, command);
  const overSocket = typeof from === "object" && "Speaks" in from;
  const elsewhere = overSocket ? reachesElsewhere(before, from.Speaks.project, command) : false;
  const takes = answer === "Accepted" || answer === "Waiting";
  const same = sameWorld(before, after, answer === "Closed");
  let misled = false;
  if (command === "Prompt") misled = overSocket && answer !== "Closed" && answer !== "NotCurrent";
  else if (typeof command === "object" && "Archive" in command) {
    misled = takes && (answer === "Accepted") !== (before.life[command.Archive] === "Ended");
  } else {
    misled = answer === "Waiting";
  }
  if (!takes && !same) return "Torn";
  if (overSocket && takes && (who === "Nobody" || strays(before, after, from) || command === "Prompt")) return "Strayed";
  if (touchesWithoutSay(before, after, who) || (takes && lacks)) return "Wronged";
  if (
    (answer === "Forbidden" && !lacks)
    || (answer === "NotCurrent" && who !== "Nobody")
    || (answer === "NotHere" && overSocket && who !== "Nobody" && !elsewhere)
  ) return "Overruled";
  if (misled) return "Misled";
  return "Fine";
}

// ─── Exact wire answer classifiers ───────────────────────────────────────────

function classifyStructuredError(error) {
  if (!error || typeof error !== "object") throw new Error("malformed structured error: " + JSON.stringify(error));
  if (error.code === "forbidden") {
    if (error.message === FORBIDDEN_MESSAGE && error.retry === "never") return "Forbidden";
    if (error.message === "The session does not belong to the specified project." && error.retry === "never") return "NotHere";
    if (ORCH_PROTECTED_MESSAGES.has(error.message) && error.retry === "never") return "Refused";
    throw new Error("unexpected forbidden error: " + JSON.stringify(error));
  }
  if (error.code === "agentUnavailable" || error.code === "unavailable") {
    if (error.code === "agentUnavailable" && error.message === HOST_FAIL_REASON && error.retry === "safe") return "HostFailed";
    if (
      (error.message === "The agent has ended. Reopen it with agents_wake." && error.retry === "never")
      || (error.message === "The agent's machine is currently offline." && error.retry === "safe")
    ) return "Refused";
    throw new Error("unexpected unavailable error: " + JSON.stringify(error));
  }
  if (["archived", "not_a_member", "session_in_other_project"].includes(error.code) && error.retry === "never") return "Refused";
  if (error.code === "invalid_argument" && typeof error.message === "string" && error.message.startsWith("expectedSession:")) {
    return "Refused";
  }
  throw new Error("unexpected tool error: " + JSON.stringify(error));
}

function classifyRoleChangeReply(error) {
  if (error === null) return "Accepted";
  if (error === NOT_CURRENT_WIRE) return "NotCurrent";
  if (error === NOT_HERE_WIRE) return "NotHere";
  if (error === FORBIDDEN_WIRE) return "Forbidden";
  let parsed;
  try {
    parsed = JSON.parse(error);
  } catch {
    throw new Error("unexpected plain-text role_change_result: " + JSON.stringify(error));
  }
  return classifyStructuredError(parsed);
}

function classifyMcpResult(rpcResponse) {
  if (rpcResponse.error) throw new Error("unexpected JSON-RPC error: " + JSON.stringify(rpcResponse.error));
  const { result } = rpcResponse;
  if (!result.isError) return "Accepted";
  return classifyStructuredError(result.structuredContent?.error);
}

// ─── One isolated Miniflare run ──────────────────────────────────────────────

async function begin() {
  const account = await nextAccount();
  const tool = (name, args, role = "mcp") => worker.tool(name, args, account, role);
  const onods = { Mac: new Onod("mac"), Linux: new Onod("linux") };
  await Promise.all(Object.values(onods).map(onod => worker.connect(onod, account)));

  const mineId = (await tool("projects_create", { name: "Mine", instructions: "", workerRoles: { build: "Build" } })).project.id;
  const otherId = (await tool("projects_create", { name: "Other", instructions: "" })).project.id;
  const projectIds = { Mine: mineId, Other: otherId };

  const open = async (name, host, projectId) => {
    const { agent: { id } } = await tool("agents_create", {
      idempotencyKey: "create-" + name,
      harness: "claude-code",
      workspace: `file://${onods[host].host}/w`,
      name,
      ...(projectId ? { projectId } : {}),
    });
    const session = id.slice(id.indexOf(":") + 1);
    const tab = onods[host].tab(session);
    tab.ready();
    return { id: session, agentId: id, host, tab };
  };

  const [boss, member, by, far, promptTarget] = await Promise.all([
    open("boss", "Mac", mineId),
    open("member", "Mac", mineId),
    open("by", "Mac", mineId),
    open("far", "Linux", otherId),
    // Standby live agent on Linux outside Mine/Other so Viewer/Token Prompt over /mcp is always valid.
    open("prompt-target", "Linux", null),
  ]);
  const agents = { Boss: boss, Member: member, By: by, Far: far };
  await Promise.all(Object.values(onods).map(onod => eventually(() => onod.unacknowledged.length === 0, "setup events acked")));

  await tool("projects_orchestrate", { projectId: mineId, session: agents.Boss.agentId }, "viewer");
  await tool("projects_role", { projectId: mineId, role: "build", session: agents.Member.agentId }, "viewer");

  // Hold host_commands until Spock explicitly steps host_answers(ok).
  onods.Mac.answers = false;
  onods.Linux.answers = false;

  const NEXT_TAB_NAME = `${agents.Member.id}-next`;
  const idToAgent = new Map(AGENTS.map(name => [agents[name].id, name]));
  const addressOf = name => agents[name].agentId;

  const tabNameOf = tab => {
    switch (tab) {
      case "BossTab": return agents.Boss.id;
      case "MemberTab": return agents.Member.id;
      case "NextTab": return NEXT_TAB_NAME;
      case "ByTab": return agents.By.id;
      case "FarTab": return agents.Far.id;
      default: throw new Error("unknown tab " + tab);
    }
  };

  const currentTabOf = name => {
    if (name === "Member" && resumed) return onods.Mac.tab(NEXT_TAB_NAME);
    return agents[name].tab;
  };

  let requests = 0;
  let prompts = 0;
  let resumed = false;
  let flight = null;
  let pendingDelete = null; // { request, session, agent, host, asker, replyPromise, requestId, settled }
  let answer = "Quiet";
  let verdict = "Fine";
  let cachedState = null;
  const seenHostCommands = new Set();
  const orphanPromises = [];

  /** Read the entire World and pending delete in one SQLite query against real DO storage. */
  async function readState() {
    const rows = await worker.everything(account);
    const projectsById = new Map();
    const sessionsById = new Map();
    const hostsById = new Map();
    let asked = null;
    for (const row of rows) {
      if (row.field === "projects") {
        const p = JSON.parse(row.value);
        projectsById.set(p.id, p);
      } else if (row.field === "sessions") {
        const s = JSON.parse(row.value);
        sessionsById.set(s.id, s);
      } else if (row.field === "hosts") {
        const h = JSON.parse(row.value);
        hostsById.set(h.id, h);
      } else if (row.field === "pendingHostCommands" && asked === null) {
        const entry = JSON.parse(row.value);
        if (!entry.confirmed && entry.command.name === "agents_delete") {
          asked = idToAgent.get(workerOfCommand(entry)) ?? null;
        }
      }
    }
    const mine = projectsById.get(mineId);
    const other = projectsById.get(otherId);

    const place = {};
    const life = {};
    for (const name of AGENTS) {
      const s = sessionsById.get(agents[name].id);
      const pid = s.assignment.projectId;
      place[name] = pid === mineId ? { In: "Mine" } : pid === otherId ? { In: "Other" } : pid === null ? "Nowhere" : "New";
      life[name] = s.ended !== null ? "Ended" : s.archived ? "Closing" : "Live";
    }
    const orch = mine.orchestrator === "vacant" ? null : idToAgent.get(mine.orchestrator.session);
    const build = mine.roleBindings?.build ? idToAgent.get(mine.roleBindings.build) : null;
    const lastOrch = mine.lastHolders?.orchestrator ? idToAgent.get(mine.lastHolders.orchestrator) : null;
    const lastBuild = mine.lastHolders?.build ? idToAgent.get(mine.lastHolders.build) : null;
    const world = {
      place,
      life,
      held: { Orch: orch ?? null, Build: build ?? null },
      last: { Orch: lastOrch ?? null, Build: lastBuild ?? null },
      archived: mine.archived === true,
      created: projectsById.size > 2,
      renamed: { Mine: mine.name !== "Mine", Other: other.name !== "Other" },
      resumed: (sessionsById.get(agents.Member.id).tabs?.length ?? 1) > 1,
      mac_online: hostsById.get("mac")?.online === true,
    };
    cachedState = { world, asked };
    return cachedState;
  }

  async function readWorld() {
    return (await readState()).world;
  }

  async function readAsked() {
    return (await readState()).asked;
  }

  /** Zero-sleep FIFO WebSocket flush via read-only ask_unresolved -> unresolved_list. */
  async function flushSocket(onod) {
    const req = `flush-${++requests}`;
    const closesBefore = onod.closes.length;
    onod.say({ type: "ask_unresolved", request: req, session: "__flush__" });
    const result = await eventually(() => {
      if (onod.closes.length > closesBefore) return { closed: onod.closes[closesBefore] };
      const reply = onod.heard.find(m => m.type === "unresolved_list" && m.request === req);
      return reply ? { flushed: true } : undefined;
    }, "socket flush or close");
    return result;
  }

  /** Zero-sleep HTTP flush via read-only GET /api/view. */
  async function flushHttp() {
    await worker.view(account);
    await worker.view(account);
  }

  function toToolCall(command) {
    if (command === "Shelve") return { name: "projects_update", arguments: { projectId: mineId, archived: true } };
    if (command === "Prompt") {
      return {
        name: "agents_prompt",
        arguments: { agentId: promptTarget.agentId, requestId: `prompt-${++prompts}`, text: "ping", delivery: "followUp" },
      };
    }
    const [[kind, payload]] = Object.entries(command);
    switch (kind) {
      case "Give": {
        const [role, to] = payload;
        if (role === "Orch") {
          return { name: "projects_orchestrate", arguments: { projectId: mineId, session: addressOf(to.Some) } };
        }
        return {
          name: "projects_role",
          arguments: { projectId: mineId, role: "build", session: to === "None" ? null : addressOf(to.Some) },
        };
      }
      case "GiveExpecting": {
        const [to, expected] = payload;
        return {
          name: "projects_role",
          arguments: {
            projectId: mineId,
            role: "build",
            session: addressOf(to),
            expectedSession: addressOf(expected),
          },
        };
      }
      case "Move": {
        const [dest, batch] = payload;
        return {
          name: "projects_move",
          arguments: {
            projectId: dest === "None" ? null : projectIds[dest.Some],
            sessions: batch.map(addressOf),
          },
        };
      }
      case "Create":
        return { name: "projects_create", arguments: { name: "New", sessions: payload.map(addressOf) } };
      case "Archive":
        return { name: "agents_delete", arguments: { agentId: addressOf(payload), mode: "archive" } };
      case "Rename":
        return { name: "projects_update", arguments: { projectId: projectIds[payload], name: `${payload}-renamed` } };
      default:
        throw new Error("unknown command " + JSON.stringify(command));
    }
  }

  function isAsked(world, askedNow, command) {
    if (typeof command === "object" && "Archive" in command) {
      const a = command.Archive;
      return world.life[a] === "Ended" || (world.life[a] === "Live" && askedNow === null);
    }
    if (typeof command === "object" && "Create" in command) return !world.created;
    return true;
  }

  /** Wait deterministically for an Archive host_command if emitted, or observe immediate/hung answer. */
  async function observeMcpArchive(before, from, command, rpcPromise) {
    const target = command.Archive;
    const targetOnod = onods[hostOf(target)];
    let settled = false;
    let rpcResponse = null;
    const tracked = rpcPromise.then(res => {
      settled = true;
      rpcResponse = res;
      return res;
    });
    await flushHttp();
    const newCmd = targetOnod.heard.find(
      m => m.type === "host_command" && m.command.name === "agents_delete" && !seenHostCommands.has(m.request),
    );
    if (newCmd) {
      seenHostCommands.add(newCmd.request);
      // A live delete emitted a host_command; check if DeleteAnswersEarly already answered.
      await flushHttp();
      if (settled) {
        return classifyMcpResult(rpcResponse);
      }
      pendingDelete = {
        request: newCmd.request,
        session: newCmd.session,
        agent: target,
        host: hostOf(target),
        asker: "OverWeb",
        replyPromise: tracked,
        requestId: null,
      };
      return "Waiting";
    }
    if (settled) return classifyMcpResult(rpcResponse);
    // Ended-session delete hung waiting for an earlier pending delete (M2 / ArchiveWaitsForAnother).
    orphanPromises.push(tracked.catch(() => {}));
    return "Waiting";
  }

  async function observeSocketArchive(before, host, onod, requestId, command, replaced) {
    const target = command.Archive;
    const targetOnod = onods[hostOf(target)];
    if (replaced) {
      // Flush new socket to verify neither old nor new socket got role_change_result.
      await flushSocket(onods[host]);
      const leaked = onods[host].heard.find(m => m.type === "role_change_result" && m.request === requestId);
      if (leaked) throw new Error("replaced socket leaked role_change_result: " + JSON.stringify(leaked));
      const newCmd = targetOnod.heard.find(
        m => m.type === "host_command" && m.command.name === "agents_delete" && !seenHostCommands.has(m.request),
      );
      if (newCmd) {
        seenHostCommands.add(newCmd.request);
        pendingDelete = {
          request: newCmd.request,
          session: newCmd.session,
          agent: target,
          host: hostOf(target),
          asker: "NoneWaits",
          replyPromise: null,
          requestId,
        };
      }
      return "Closed";
    }
    const flushed = await flushSocket(onod);
    if (flushed.closed !== undefined) throw new Error(`unexpected close ${flushed.closed} on archive`);
    const newCmd = targetOnod.heard.find(
      m => m.type === "host_command" && m.command.name === "agents_delete" && !seenHostCommands.has(m.request),
    );
    const reply = onod.heard.find(m => m.type === "role_change_result" && m.request === requestId);
    if (newCmd) {
      seenHostCommands.add(newCmd.request);
      if (reply) return classifyRoleChangeReply(reply.error);
      pendingDelete = {
        request: newCmd.request,
        session: newCmd.session,
        agent: target,
        host: hostOf(target),
        asker: { OverSocket: host },
        replyPromise: null,
        requestId,
      };
      return "Waiting";
    }
    if (reply) return classifyRoleChangeReply(reply.error);
    // Ended-session delete hung waiting for an earlier delete (M2 / ArchiveWaitsForAnother).
    return "Waiting";
  }

  const steps = {
    async calls(from, command) {
      if (model === "alone" || model === "move_from_other") return false;
      const isWeb = from === "Viewer" || (typeof from === "object" && "Token" in from);
      if (!isWeb) return false;
      if (waits && from !== "Viewer") return false;
      const { world: before, asked: askedNow } = cachedState ?? await readState();
      if (!isAsked(before, askedNow, command)) return false;
      const call = toToolCall(command);
      const role = from === "Viewer" ? "viewer" : "mcp";
      const claims = typeof from === "object" && from.Token?.claims === true;
      const params = claims ? { ...call, caller: "viewer" } : call;
      const headers = claims ? { "ono-principal": JSON.stringify({ account, role: "viewer" }) } : undefined;
      const rpcPromise = worker.rpc("tools/call", params, tokenOf(account, role), headers);
      const observed = typeof command === "object" && "Archive" in command
        ? await observeMcpArchive(before, from, command, rpcPromise)
        : classifyMcpResult(await rpcPromise);
      const after = await readWorld();
      answer = observed;
      verdict = judgeStep(before, after, speakerOf(before, from), from, command, observed);
      return true;
    },

    async sends(host, tab, project, command) {
      const allowedSpeakers = model === "yields" ? YIELDS_TAB_SPEAKERS
        : model === "yields_here_race" || model === "yields_authority_race" ? YIELDS_RACES_TAB_SPEAKERS
        : model === "alone" ? ALONE_TAB_SPEAKERS
        : model === "move_from_other" ? OTHER_TAB_SPEAKERS
        : ALL_TAB_SPEAKERS;
      if (!allowedSpeakers.has(`${host}:${tab}:${project}`)) return false;
      const { world: before, asked: askedNow } = cachedState ?? await readState();
      if (flight !== null || !isAsked(before, askedNow, command)) return false;
      if (host === "Mac" && !before.mac_online) return false;
      const onod = onods[host];
      const from = { Speaks: { host, tab, project } };
      const requestId = `rc-${++requests}`;
      const change = toToolCall(command);
      const closesBefore = onod.closes.length;
      onod.say({ type: "role_change", request: requestId, session: tabNameOf(tab), project: projectIds[project], change });

      // Prompt is unlisted on the wire -> closes with 4400 (unless UnlistedParses / UnlistedTool mutant).
      if (command === "Prompt") {
        const res = await flushSocket(onod);
        let observed;
        if (res.closed !== undefined) {
          if (res.closed !== 4400) throw new Error(`expected close 4400 for unlisted tool, got ${res.closed}`);
          const leaked = onod.heard.find(m => m.type === "role_change_result" && m.request === requestId);
          if (leaked) throw new Error("unlisted tool sent role_change_result before closing: " + JSON.stringify(leaked));
          if (pendingDelete && typeof pendingDelete.asker === "object" && pendingDelete.asker.OverSocket === host) {
            pendingDelete.asker = "NoneWaits";
          }
          if (host === "Mac") {
            await eventually(async () => !(await readWorld()).mac_online, "mac offline after 4400 close");
          } else {
            await worker.connect(onods.Linux, account);
          }
          observed = "Closed";
        } else {
          const reply = await eventually(
            () => onod.heard.find(m => m.type === "role_change_result" && m.request === requestId),
            "reply for parsed unlisted tool",
          );
          observed = classifyRoleChangeReply(reply.error);
        }
        const after = await readWorld();
        answer = observed;
        verdict = judgeStep(before, after, speakerOf(before, from), from, command, observed);
        return true;
      }

      if (waits) {
        // Either arrival !current() answered immediately, or #changeRole parked deterministically at #driveGate.
        const res = await flushSocket(onod);
        if (res.closed !== undefined) throw new Error(`unexpected close ${res.closed} in yields sends`);
        const immediate = onod.heard.find(m => m.type === "role_change_result" && m.request === requestId);
        if (immediate) {
          const observed = classifyRoleChangeReply(immediate.error);
          const after = await readWorld();
          answer = observed;
          verdict = judgeStep(before, after, speakerOf(before, from), from, command, observed);
          return true;
        }
        const statusRes = await worker.fetch(`/test/${account}/gate-status`);
        const { waiting } = await statusRes.json();
        if (!waiting) throw new Error("role_change neither answered nor parked at deterministic gate");
        flight = { host, tab, project, command, replaced: false, was_here: false, had_say: false, requestId };
        answer = "Quiet";
        return true;
      }

      // Non-yielding path: complete in one step.
      const observed = typeof command === "object" && "Archive" in command
        ? await observeSocketArchive(before, host, onod, requestId, command, false)
        : await (async () => {
            const reply = await eventually(
              () => onod.heard.find(m => m.type === "role_change_result" && m.request === requestId),
              `role_change_result for ${requestId}`,
            );
            if (onod.closes.length !== closesBefore) throw new Error("unexpected socket close");
            return classifyRoleChangeReply(reply.error);
          })();
      const after = await readWorld();
      answer = observed;
      verdict = judgeStep(before, after, speakerOf(before, from), from, command, observed);
      return true;
    },

    async goes_on() {
      if (flight === null) return false;
      const { world: before, asked: askedNow } = cachedState ?? await readState();
      if (!isAsked(before, askedNow, flight.command)) return false;
      const f = flight;
      flight = null;
      const onod = onods[f.host];
      const from = { Speaks: { host: f.host, tab: f.tab, project: f.project } };
      const who = f.replaced ? "Nobody" : speakerOf(before, from);

      const relRes = await worker.fetch(`/test/${account}/gate-release`, { method: "POST" });
      await relRes.json();

      let observed;
      if (typeof f.command === "object" && "Archive" in f.command) {
        observed = await observeSocketArchive(before, f.host, onod, f.requestId, f.command, f.replaced);
      } else if (f.replaced) {
        await flushSocket(onod);
        const leaked = onod.heard.find(m => m.type === "role_change_result" && m.request === f.requestId);
        if (leaked) throw new Error("replaced socket received role_change_result: " + JSON.stringify(leaked));
        observed = "Closed";
      } else {
        const reply = await eventually(
          () => onod.heard.find(m => m.type === "role_change_result" && m.request === f.requestId),
          `post-yield role_change_result for ${f.requestId}`,
        );
        observed = classifyRoleChangeReply(reply.error);
      }
      const after = await readWorld();
      answer = observed;
      verdict = judgeStep(before, after, who, from, f.command, observed);
      return true;
    },

    async resumes() {
      const { world: before } = cachedState ?? await readState();
      if (before.life.Member !== "Live" || before.resumed) return false;
      const res = await worker.fetch(`/test/${account}/resume`, {
        method: "POST",
        body: JSON.stringify({ workerId: agents.Member.id, nextTab: NEXT_TAB_NAME }),
      });
      if (res.status !== 200) throw new Error("driveResume failed: " + res.status);
      agents.Member.tab.ended = true;
      const nextTab = new Tab(onods.Mac, NEXT_TAB_NAME, agents.Member.tab.label);
      onods.Mac.tabs.set(NEXT_TAB_NAME, nextTab);
      resumed = true;
      answer = "Quiet";
      cachedState = null;
      return true;
    },

    async ends(agent) {
      const { world: before } = cachedState ?? await readState();
      if ((agent !== "Boss" && agent !== "Member") || before.life[agent] === "Ended" || !before.mac_online) return false;
      currentTabOf(agent).end();
      await eventually(() => onods.Mac.unacknowledged.length === 0, "ended event acknowledged");
      answer = "Quiet";
      cachedState = null;
      return true;
    },

    async host_answers(ok) {
      const { world: before, asked: askedNow } = cachedState ?? await readState();
      if (askedNow === null || !pendingDelete) return false;
      if (hostOf(askedNow) === "Mac" && !before.mac_online) return false;
      const pd = pendingDelete;
      pendingDelete = null;
      const targetOnod = onods[pd.host];
      targetOnod.say({
        type: "host_result",
        request: pd.request,
        session: pd.session,
        result: ok ? { type: "ok" } : { type: "failed", reason: HOST_FAIL_REASON },
      });
      if (ok && !currentTabOf(pd.agent).ended) {
        currentTabOf(pd.agent).end();
        await eventually(() => targetOnod.unacknowledged.length === 0, "delete end event acknowledged");
      }
      await eventually(async () => (await readAsked()) === null, "pending delete cleared");

      if (pd.asker === "NoneWaits") {
        answer = "Quiet";
        verdict = "Fine";
        return true;
      }
      let observed;
      if (pd.asker === "OverWeb") {
        observed = classifyMcpResult(await pd.replyPromise);
      } else {
        const callerOnod = onods[pd.asker.OverSocket];
        const reply = await eventually(
          () => callerOnod.heard.find(m => m.type === "role_change_result" && m.request === pd.requestId),
          `delete role_change_result for ${pd.requestId}`,
        );
        observed = classifyRoleChangeReply(reply.error);
      }
      answer = observed;
      verdict = ok === (observed === "Accepted") ? "Fine" : "Misled";
      return true;
    },

    async reconnects() {
      const { world: before } = cachedState ?? await readState();
      if (before.mac_online && flight === null) return false;
      const wasOnline = before.mac_online;
      const closesBefore = onods.Mac.closes.length;
      await worker.connect(onods.Mac, account);
      if (wasOnline) {
        await eventually(() => onods.Mac.closes.length > closesBefore, "replaced mac socket close 4409");
        const code = onods.Mac.closes[closesBefore];
        if (code !== 4409) throw new Error(`expected close 4409 on reconnect replace, got ${code}`);
      }
      await eventually(async () => (await readWorld()).mac_online, "mac online after reconnect");
      if (flight !== null && flight.host === "Mac") flight.replaced = true;
      if (pendingDelete && typeof pendingDelete.asker === "object" && pendingDelete.asker.OverSocket === "Mac") {
        pendingDelete.asker = "NoneWaits";
      }
      answer = "Quiet";
      cachedState = null;
      return true;
    },
  };

  async function snapshot() {
    const { world, asked } = cachedState ?? await readState();
    const opt = v => (v === null ? "None" : { Some: v });
    const mapEntries = (keys, obj, mapVal = v => v) => keys.map(k => [k, mapVal(obj[k])]);
    return {
      world: {
        place: mapEntries(AGENTS, world.place),
        life: mapEntries(AGENTS, world.life),
        held: mapEntries(ROLES, world.held, opt),
        last: mapEntries(ROLES, world.last, opt),
        archived: world.archived,
        created: world.created,
        renamed: mapEntries(PROJECT_NAMES, world.renamed),
        resumed: world.resumed,
        mac_online: world.mac_online,
      },
      flight: flight === null ? "None" : {
        Some: {
          host: flight.host,
          tab: flight.tab,
          project: flight.project,
          command: flight.command,
          replaced: flight.replaced,
          was_here: false,
          had_say: false,
        },
      },
      asked: opt(asked),
      asker: pendingDelete ? pendingDelete.asker : "NoneWaits",
      answer,
      verdict,
    };
  }

  return {
    async step(action, args) {
      if (!steps[action]) throw new Error("unknown action " + action);
      return await steps[action](...args);
    },
    snapshot,
    end() {
      if (pendingDelete?.replyPromise) pendingDelete.replyPromise.catch(() => {});
      for (const onod of Object.values(onods)) onod.disconnect();
    },
  };
}

let now = null;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const request = JSON.parse(line);
    if (request.op === "quit") break;
    let outcome;
    if (request.op === "reset") {
      now?.end();
      now = await begin();
    } else {
      outcome = (await now.step(request.action.split("::").pop(), request.args)) ? "took" : "refused";
    }
    console.log(JSON.stringify({ outcome, state: await now.snapshot() }));
  }
} finally {
  now?.end();
  await disposeAll();
}
