import { World } from "./world.ts";

const some = value => value === null ? "None" : { Some: value };
const opt = value => value === "None" || value === null ? undefined : value.Some;
const CUSTOM_ROLES = { Director: "director", Critic: "critic" };
const CUSTOM_KEYS = Object.keys(CUSTOM_ROLES);
const PLACES = ["Here", "Other"];

const sharedText = v => v === 0 ? "" : `Shared ${v}.`;
const workersText = v => v === 0 ? "" : `ForWorkers ${v}.`;
const roleText = (r, v) => v === 0 ? null : `Role ${CUSTOM_ROLES[r]} ${v}.`;
const readNum = (instructions, tag) => Number(new RegExp(`\\b${tag} (\\d+)\\.`).exec(instructions ?? "")?.[1] ?? 0);
const readCustom = instructions => CUSTOM_KEYS.map(r => {
  const slug = CUSTOM_ROLES[r];
  const match = new RegExp(`For the ${slug} role only:\\nRole ${slug} (\\d+)\\.`).exec(instructions);
  return [r, match ? Number(match[1]) : 0];
});

/**
 * Drive harness for specs/custom-worker-roles.spock against the real ono-otp transition engine.
 * Keeps distinct session IDs for `Current(w)` (`ids[w]`) and `Old(w)` (`oldIds[w]`), so that the last holder of a
 * role never aliases its live successor after `agents_wake`.
 */
export function customWorkerRoles() {
  const w = new World();
  w.online();
  const places = { Here: w.project("here"), Other: w.project("other") };
  // Fix for_orchestrator = 1 so orchestrator isolation is always verified.
  w.command({ name: "projects_update", args: { projectId: places.Here, orchestratorInstructions: "ForOrchestrator 1." } });
  const ids = { First: w.open(places.Here), Second: w.open(places.Here) };
  const oldIds = { First: null, Second: null };
  const names = Object.keys(ids);
  const has = new Map(Object.values(ids).map(id => [id, w.state.sessions.get(id).assignment]));
  const lastPlace = new Map(names.map(name => [name, "Here"]));
  const erased = new Set();
  let fresh = [], sent = new Map(), opened = new Map(), ends = 0;

  const session = name => w.state.sessions.get(ids[name]);
  const isOpen = name => !erased.has(name) && session(name)?.ended === null;
  const isUp = () => w.state.hosts.get("h").online;
  const placeOf = projectId => PLACES.find(p => places[p] === projectId) ?? "Other";
  const holderOf = h => "Current" in h ? ids[h.Current] : oldIds[h.Old];
  const labelOfId = id => {
    for (const name of names) {
      if (ids[name] === id) return { Current: name };
      if (oldIds[name] !== null && oldIds[name] === id) return { Old: name };
    }
    return null;
  };
  const project = () => w.state.projects.get(places.Here);
  const nameOf = id => names.find(name => ids[name] === id) ?? "Nobody known";
  const orchName = () => {
    const { orchestrator } = project();
    return orchestrator === "vacant" ? null : nameOf(orchestrator.session);
  };
  const readAssignment = a => {
    if (a.projectId !== places.Here) {
      return { in_here: false, is_orch: false, shared: 0, for_orch: 0, for_workers: 0, custom: CUSTOM_KEYS.map(r => [r, 0]) };
    }
    return {
      in_here: true,
      is_orch: a.role === "orchestrator",
      shared: readNum(a.instructions, "Shared"),
      for_orch: readNum(a.instructions, "ForOrchestrator"),
      for_workers: readNum(a.instructions, "ForWorkers"),
      custom: readCustom(a.instructions),
    };
  };
  const bindingOf = r => {
    const id = project().roleBindings?.[CUSTOM_ROLES[r]];
    return id === undefined ? null : nameOf(id);
  };
  const lastOf = role => {
    const id = project().lastHolders?.[role];
    return id === undefined ? null : labelOfId(id);
  };
  const isLastOfAny = id => Object.values(project().lastHolders ?? {}).includes(id);
  /** onod has what this session was told last, and not only its revision. */
  const isBehind = name => JSON.stringify(has.get(ids[name])) !== JSON.stringify(session(name).assignment);

  const run = input => {
    const before = new Map([...w.state.sessions].map(([id, { assignment }]) => [id, assignment.revision]));
    if (!w.send(input)) return false;
    sent = new Map();
    opened = new Map();
    for (const effect of w.effects) {
      if (effect.type === "assign") {
        has.set(effect.session, effect.assignment);
        sent.set(effect.session, [...sent.get(effect.session) ?? [], effect.assignment]);
      }
      if (effect.type === "host_command" && effect.command.name === "agents_wake") {
        opened.set(effect.session, has.get(effect.session) ?? null);
      }
    }
    // Track woken successors without aliasing ended IDs that are the last holder of something.
    for (const name of names) {
      const next = [...w.state.sessions.values()].find(({ resumedFrom }) => resumedFrom === ids[name]);
      if (next) {
        if (isLastOfAny(ids[name])) oldIds[name] = ids[name];
        ids[name] = next.id;
      }
      if (oldIds[name] !== null && !isLastOfAny(oldIds[name])) oldIds[name] = null;
      if (!erased.has(name) && session(name)) lastPlace.set(name, placeOf(session(name).assignment.projectId));
    }
    fresh = names.filter(name => isOpen(name) && session(name).assignment.revision !== before.get(ids[name]));
    for (const { request, session: id } of w.state.pendingHostCommands.values()) {
      if (isUp()) w.must({ type: "host_result", request, session: id, result: { type: "ok" } });
    }
    return true;
  };
  const cmd = (name, args) => run({ type: "command", command: { name, args } });

  const steps = {
    edit_shared(s, fw, oversized) {
      const pad = oversized ? "x".repeat(8_001) : "";
      const hasAnyRole = CUSTOM_KEYS.some(r => project().workerRoles?.[CUSTOM_ROLES[r]] !== undefined);
      if (oversized && (!hasAnyRole || (s === 0 && fw === 0))) return false;
      return cmd("projects_update", {
        projectId: places.Here,
        instructions: fw === 0 ? `${sharedText(s)}${pad}` : sharedText(s),
        workerInstructions: fw === 0 ? "" : `${workersText(fw)}${pad}`,
      });
    },
    edit_role(r, t, oversized) {
      if (r === "Critic" && t === 2) return false;
      if (oversized && t === 0) return false;
      const val = t === 0 ? null : `${roleText(r, t)}${oversized ? "x".repeat(8_001) : ""}`;
      return cmd("projects_update", {
        projectId: places.Here,
        workerRoles: { [CUSTOM_ROLES[r]]: val },
      });
    },
    edit_both(s, fw, r, t, oversized) {
      if (r === "Critic" && t === 2) return false;
      if (oversized && (t === 0 || (s === 0 && fw === 0))) return false;
      const val = t === 0 ? null : `${roleText(r, t)}${oversized ? "x".repeat(8_001) : ""}`;
      return cmd("projects_update", {
        projectId: places.Here,
        instructions: sharedText(s),
        workerInstructions: fw === 0 ? "" : workersText(fw),
        workerRoles: { [CUSTOM_ROLES[r]]: val },
      });
    },
    assign_role(r, name, expectedOpt) {
      if (erased.has(name) || !(CUSTOM_ROLES[r] in (project().workerRoles ?? {}))) return false;
      const exp = opt(expectedOpt);
      const args = { projectId: places.Here, role: CUSTOM_ROLES[r], session: ids[name] };
      if (exp !== undefined) {
        const expHolder = opt(exp);
        const expId = expHolder === undefined ? null : holderOf(expHolder);
        if (expHolder !== undefined && expId === null) return false;
        args.expectedSession = expId;
      }
      return cmd("projects_role", args);
    },
    unassign_role(r, expectedOpt) {
      if (bindingOf(r) === null && lastOf(CUSTOM_ROLES[r]) === null) return false;
      const exp = opt(expectedOpt);
      const args = { projectId: places.Here, role: CUSTOM_ROLES[r], session: null };
      if (exp !== undefined) {
        const expHolder = opt(exp);
        const expId = expHolder === undefined ? null : holderOf(expHolder);
        if (expHolder !== undefined && expId === null) return false;
        args.expectedSession = expId;
      }
      return cmd("projects_role", args);
    },
    promote(name) {
      if (!isOpen(name) || placeOf(session(name).assignment.projectId) !== "Here" || orchName() === name) return false;
      return cmd("projects_orchestrate", { projectId: places.Here, session: ids[name] });
    },
    move_to(h, to) {
      const id = holderOf(h);
      if (id === null) return false;
      if ("Old" in h && to !== "Other") return false;
      if ("Current" in h && (erased.has(h.Current) || placeOf(w.state.sessions.get(id).assignment.projectId) === to)) return false;
      return cmd("projects_move", { sessions: [id], projectId: places[to] });
    },
    rename(name) {
      if (!isOpen(name)) return false;
      return cmd("agents_update", { agentId: ids[name], name: `Renamed ${name}` });
    },
    end(name) {
      if (!isOpen(name) || !isUp()) return false;
      const ok = run({ type: "event", event: w.event(ids[name], `end${++ends}`, { type: "ended", reason: "normal", stranded: false, evidence: null }) });
      if (ok) has.delete(ids[name]);
      return ok;
    },
    erase(h) {
      const id = holderOf(h);
      if (id === null) return false;
      const target = w.state.sessions.get(id);
      if (!target || target.ended === null || !isLastOfAny(id)) return false;
      const ok = cmd("agents_delete", { agentId: id, mode: "erase" });
      if (ok) {
        if ("Old" in h) oldIds[h.Old] = null;
        else erased.add(h.Current);
      }
      return ok;
    },
    wake(name) {
      if (isOpen(name) || erased.has(name) || !isUp() || oldIds[name] !== null) return false;
      return cmd("agents_wake", { agentId: ids[name] });
    },
    restart(h) {
      if (!isUp()) return false;
      if ("Current" in h && (erased.has(h.Current) || oldIds[h.Current] !== null)) return false;
      const id = holderOf(h);
      if (id === null) return false;
      const target = w.state.sessions.get(id);
      if (!target || target.ended === null) return false;
      if ("Old" in h && !isOpen(h.Old)) return false;
      return run({ type: "restart", session: id });
    },
    host_goes() {
      if (!isUp()) return false;
      return run({ type: "connection", host: { id: "h", online: false } });
    },
    host_comes_back() {
      if (isUp()) return false;
      return run({ type: "connection", host: { id: "h", online: true } });
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(`unknown action ${action}`);
      return steps[action](...args);
    },
    snapshot() {
      const p = project();
      const option = value => some(value ? readAssignment(value) : null);
      const roleTextMap = CUSTOM_KEYS.map(r => {
        const val = p.workerRoles?.[CUSTOM_ROLES[r]];
        return [r, val ? readNum(val, `Role ${CUSTOM_ROLES[r]}`) : 0];
      });
      return {
        shared: readNum(p.instructions, "Shared"),
        for_workers: readNum(p.workerInstructions, "ForWorkers"),
        role_text: roleTextMap,
        orchestrator: some(orchName()),
        binding: CUSTOM_KEYS.map(r => [r, some(bindingOf(r))]),
        last_orchestrator: some(lastOf("orchestrator")),
        last: CUSTOM_KEYS.map(r => [r, some(lastOf(CUSTOM_ROLES[r]))]),
        has_old: names.filter(name => oldIds[name] !== null),
        place: names.map(name => [name, lastPlace.get(name)]),
        open: names.filter(isOpen),
        erased: names.filter(name => erased.has(name)),
        told: names.map(name => [name, readAssignment(isOpen(name) ? session(name).assignment : { projectId: null })]),
        behind: names.filter(name => isOpen(name) && isBehind(name)),
        up: isUp(),
        fresh,
        sent: names.map(name => [name, (sent.get(ids[name]) ?? []).map(readAssignment)]),
        opened: names.map(name => [name, option(opened.get(ids[name]))]),
      };
    },
  };
}
