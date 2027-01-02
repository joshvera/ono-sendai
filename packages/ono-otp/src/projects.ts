import { needsTab } from "#otp/parking";
import type { Commands, Project, State } from "./contract";
import { ACCOUNT_ROLES } from "#otp/request";
import { projectProblems, ROLE, roleProblems } from "#otp/role-limits";
import { ASSIGNMENT_LIMIT, assignmentFor, fitsFor, fitsShared, isValidRoleName, roleSize, rolesForText } from "#otp/assignment";
import { invalid, nameKey, notFound, sameTarget, type Draft, type Refusal } from "#otp/draft";
import { cleared, given, holderOf, isDefined, isLead, ORCHESTRATOR, readsAccountRoles, rolesStoredFor, storedFor, storedIn, suspension } from "#otp/holders";
import { dormant, releaseMisdirected } from "#otp/mailbox";
import { replayReopens } from "#otp/host";
import { needsRole } from "#otp/inbox";
import { checkChange, checkProjectEdit, checkRemoval } from "#otp/role-changes";
import { beginsToRead, promote, setProject, strip, superviseByRole, takesLead, tell, unsupervise } from "#otp/roles";
import * as timers from "#otp/timers";
import { checkLead } from "#otp/teams";

type Args<K extends keyof Commands> = Commands[K]["args"];

function withTexts(project: Project, roles: Record<string, string>): Project {
  const { workerRoles: _old, ...rest } = project;
  return Object.keys(roles).length ? { ...rest, workerRoles: roles } : rest;
}

function checkRevision(draft: Draft, revision: number | undefined): Refusal {
  const current = draft.next.revision;
  return revision === undefined || revision === current ? undefined : { code: "revision_conflict", current };
}

function checkText(state: State, project: Project, old?: Project): Refusal {
  if (!project.name.trim()) return invalid("name", "A project needs a name.");
  const taken = [...state.projects.values()]
    .some(other => other.id !== project.id && nameKey(other.name) === nameKey(project.name));
  if (taken) return { code: "already_exists" };
  if (readsAccountRoles(state, project)) {
    const mode = old?.archived && !project.archived ? "return" : "edit";
    const problems = [...projectProblems(project, old), ...roleProblems(state, old ?? project, project, state.roles, mode)];
    return problems.length ? invalid("instructions", problems.join(". ")) : undefined;
  }
  if (!fitsShared(project)) {
    return invalid("instructions", `The name and instructions must fit in ${ASSIGNMENT_LIMIT} characters.`);
  }
  // Any member can get the role, so both have to fit now and not at the handover.
  for (const role of ["orchestrator", "worker"] as const) {
    if (fitsFor(project, role === "worker" ? [] : [role])) continue;
    return invalid(`${role}Instructions`,
      `The name, the shared instructions and those for the ${role} must fit in ${ASSIGNMENT_LIMIT} characters together.`);
  }
  // Every defined custom worker role must fit with the name, shared, and worker instructions.
  for (const role of Object.keys(project.workerRoles ?? {})) {
    if (fitsFor(project, [role])) continue;
    return invalid("workerRoles",
      `The name, shared instructions, worker instructions and those for role "${role}" must fit in ${ASSIGNMENT_LIMIT} characters together.`);
  }
  // Whoever has several is told all of them. A suspended role counts, since it comes back without another check.
  for (const session of new Set(storedIn(project).held.values())) {
    const roles = rolesStoredFor(project, session);
    if (roles.length < 2 || fitsFor(project, roles)) continue;
    const why = suspension(project, state.sessions.get(session));
    return invalid("workerRoles",
      `Session ${session} has the roles ${named(roles)}${why === null ? "" : ` (suspended while ${why})`}, and the name, the shared instructions and what it is told for them must fit in ${ASSIGNMENT_LIMIT} characters together. Take one of them away first, or shorten a text.`);
  }
  return undefined;
}

const named = (roles: readonly string[]) => roles.map(role => `"${role}"`).join(", ");

/** Before a session is given a role. What it has already counts, also the orchestrator's text in place of that for workers. */
function checkRoom(project: Project, role: string, session: string, lead?: string): Refusal {
  const has = rolesStoredFor(project, session);
  if (fitsFor(project, [...has, role, ...(lead === undefined ? [] : [lead])])) return undefined;
  return invalid("session",
    `Session ${session} has the role${has.length === 1 ? "" : "s"} ${named(has)}. With "${role}" as well, what it is told would not fit in ${ASSIGNMENT_LIMIT} characters. One of them has to go first, or a text has to become shorter.`);
}

/** Before the orchestrator's role is handed over: its former holder is told what is for workers, which can be longer. */
function checkFormer(project: Project): Refusal {
  const former = storedFor(project, ORCHESTRATOR);
  if (former === null) return undefined;
  const left = rolesStoredFor(project, former).filter(role => role !== ORCHESTRATOR && role !== project.team?.orchestrator);
  if (fitsFor(project, left)) return undefined;
  return invalid("session",
    `Session ${former} would become a worker with the role${left.length === 1 ? "" : "s"} ${named(left)}, and what it is told would not fit in ${ASSIGNMENT_LIMIT} characters. One of them has to go first, or a text has to become shorter. If that session does not answer any more, end it.`);
}

function applyRolePatch(
  state: State,
  project: Project,
  patch: Readonly<Record<string, string | null>> | undefined,
): Project | Exclude<Refusal, undefined> {
  if (patch === undefined) return project;
  const roles: Record<string, string> = { ...(project.workerRoles ?? {}) };
  let next = project;
  for (const [role, value] of Object.entries(patch)) {
    if (!isValidRoleName(role)) {
      return invalid("workerRoles",
        `Role "${role}" must match /^[a-z][a-z0-9_-]{0,31}$/ and cannot be "orchestrator" or "worker".`);
    }
    if (value === null || value === "") {
      if (readsAccountRoles(state, project) && state.roles?.has(role)) {
        delete roles[role];
        continue;
      }
      if (isLead(project, role)) return invalid("workerRoles", 'Role "' + role + '" is a lead of this team.');
      const tasks = needsRole(state, project.id, role);
      if (tasks.length > 0) return invalid("workerRoles", `Role "${role}" is needed by open tasks: ${tasks.join(", ")}.`);
      const holder = storedFor(project, role);
      if (holder !== null) {
        const why = suspension(project, state.sessions.get(holder));
        return invalid("workerRoles", why === null
          ? `Role "${role}" is bound to session ${holder}. Unassign it with projects_role before deleting.`
          : `Role "${role}" is only suspended while ${why}, and session ${holder} has it again after that. ${project.archived ? "Restore the project, and u" : "U"}nassign it with projects_role before deleting.`);
      }
      delete roles[role];
      next = cleared(next, role);
    } else {
      roles[role] = value;
    }
  }
  return withTexts(next, roles);
}

export function create(draft: Draft, args: Args<"projects_create">): Refusal {
  const { revision, sessions = [], workerRoles: rolePatch, ...fields } = args;
  if ("team" in fields) return invalid("team", "Use projects_team_set to set a team.");
  if ("parkWhenDone" in fields || "parkAfterMinutes" in fields) return invalid("parkWhenDone", "Parking is not available yet.");
  const revRefusal = checkRevision(draft, revision);
  if (revRefusal) return revRefusal;
  const base: Project = {
    id: draft.id("project"), instructions: "", placement: null, harness: null, archived: false,
    pinned: false, icon: "", orchestrator: "vacant", vacancyReason: null, ...fields,
  };
  if (ACCOUNT_ROLES && draft.next.roles && rolePatch) return invalid("workerRoles", "Use account roles.");
  const patched = applyRolePatch(draft.next, base, rolePatch);
  if ("code" in patched) return patched;
  const refusal = checkText(draft.next, patched);
  if (refusal) return refusal;
  setProject(draft, patched);
  return refile(draft, sessions, patched.id);
}

export function update(draft: Draft, args: Args<"projects_update">): Refusal {
  const { revision, projectId, workerRoles: rolePatch, ...fields } = args;
  if ("team" in fields) return invalid("team", "Use projects_team_set to set a team.");
  const old = draft.next.projects.get(projectId);
  if (!old) return notFound("project", projectId);
  if ("parkWhenDone" in fields || "parkAfterMinutes" in fields) return invalid("parkWhenDone", "Parking is not available yet.");
  const revRefusal = checkRevision(draft, revision);
  if (revRefusal) return revRefusal;
  const shared = readsAccountRoles(draft.next, old);
  if (shared && (old.archived || rolePatch)) {
    const denied = checkProjectEdit(draft, projectId);
    if (denied) return denied;
    if (old.archived && fields.archived === false && (rolePatch || Object.keys(fields).length > 1)) {
      return invalid("archived", "Finish repairs before explicitly returning the project.");
    }
  }
  if (!old.archived && fields.archived) {
    const denied = checkRemoval(draft, old);
    if (denied) return denied;
    // A reconnect can be the first time the host sees a parked worker's reopen.
    // Its pending command names the stable worker separately from the new tab.
    if (shared) {
      for (const { worker, command, confirmed } of draft.next.pendingHostCommands.values()) {
        if (confirmed || command.name !== "agents_wake" || worker === undefined) continue;
        if (draft.next.sessions.get(worker)?.assignment.projectId === projectId) {
          return { code: "unavailable", reason: "Wait for the host to finish reopening the worker before archiving this project." };
        }
      }
    }
  }
  const patched = applyRolePatch(draft.next, { ...old, ...fields }, rolePatch);
  if ("code" in patched) return patched;
  // A patch can also restore the project. A suspended holder has no say in that same step.
  if (rolePatch) {
    for (const role of storedIn(old).last.keys()) {
      if (isDefined(patched, role) || (shared && draft.next.roles?.has(role))) continue;
      const denied = checkChange(draft, old.id, role, null);
      if (denied) return denied;
    }
  }
  const refusal = checkText(draft.next, patched, old);
  if (refusal) return refusal;
  setProject(draft, patched);
  draft.next.revision += 1;
  if (shared && old.archived && patched.archived) return undefined;
  if (patched.archived) timers.archive(draft, projectId);
  for (const { id, assignment } of draft.next.sessions.values()) {
    if (assignment.projectId === projectId) tell(draft, id);
  }
  // Reconnect may have skipped a direct attempt while dormant. Retry its original key even on a busy tab.
  if (shared && old.archived) {
    replayReopens(draft, projectId);
    for (const { key } of draft.next.inFlight) {
      if (draft.next.sessions.get(key.session)?.assignment.projectId === projectId) draft.retries.add(key.session);
    }
  }
  const holder = old.archived ? holderOf(draft.next, projectId, ORCHESTRATOR) : null;
  if (holder !== null) {
    // Its mail has waited, also what was about itself while nobody held the role.
    beginsToRead(draft, projectId, holder, null);
    draft.retries.add(holder);
  }
  return undefined;
}

export function move(draft: Draft, args: Args<"projects_move">): Refusal {
  return checkRevision(draft, args.revision) ?? refile(draft, args.sessions, args.projectId);
}

/** Changes who the sessions work for. Their tabs stay where they are. */
function refile(draft: Draft, sessions: readonly string[], projectId: string | null): Refusal {
  const project = projectId === null ? null : draft.next.projects.get(projectId);
  if (project === undefined) return notFound("project", projectId ?? "");
  if (project?.archived) return { code: "archived" };
  // No move may strip an address out of a dormant project, even in a multi-session move.
  if (sessions.some(id => dormant(draft.before, id))) return { code: "archived" };
  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const needs = needsTab(session);
    if (needs) return needs;
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    if (old !== null) {
      const source = draft.before.projects.get(old);
      if (!source) return notFound("project", old);
      const denied = checkRemoval(draft, source, id);
      if (denied) return denied;
    }
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    draft.assign(id, assignmentFor(project, []));
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      strip(draft, old, id);
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;
}

function checkGrant(draft: Draft, project: Project, id: string, role: string): Refusal {
  const name = role === ORCHESTRATOR ? project.team?.orchestrator ?? role : role;
  const denied = checkLead(project, name, id);
  if (denied) return denied;
  const held = [...rolesStoredFor(project, id), name];
  const names = rolesForText(held, draft.next.sessions.get(id)?.worksAs);
  const size = roleSize(project, names, draft.next.roles, held);
  if (size > ROLE) return invalid("role", "Session " + id + " exceeds " + ROLE + " characters by " + (size - ROLE) + ".");
}

export function orchestrate(draft: Draft, args: Args<"projects_orchestrate">): Refusal {
  const refusal = checkRevision(draft, args.revision);
  if (refusal) return refusal;
  const { projectId, session: id, mode } = args;
  const denied = checkChange(draft, projectId, ORCHESTRATOR, id);
  if (denied) return denied;
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (project.archived) return { code: "archived" };
  const session = draft.next.sessions.get(id);
  if (!session) return notFound("session", id);
  const needs = needsTab(session);
  if (needs) return needs;
  // A session being deleted is archived ahead of its end.
  if (session.ended || session.archived) return { code: "session_ended", session: id };
  const holder = holderOf(draft.next, projectId, ORCHESTRATOR);
  if (holder === id) return undefined;
  if (mode === "assign" && holder !== null) return { code: "orchestrator_protected", session: holder };
  const member = session.assignment.projectId;
  if (member !== projectId && mode === "promote") return { code: "not_a_member" };
  if (member !== projectId && member !== null) return { code: "session_in_other_project" };
  const lead = project.team?.orchestrator;
  const tooLong = readsAccountRoles(draft.next, project)
    ? checkGrant(draft, project, id, ORCHESTRATOR)
    : (lead === undefined ? undefined : checkLead(project, lead, id))
    ?? checkRoom(project, ORCHESTRATOR, id, lead) ?? checkFormer(project);
  if (tooLong) return tooLong;
  if (member !== projectId) {
    const refused = refile(draft, [id], projectId);
    if (refused) return refused;
  } else draft.next.revision += 1;
  promote(draft, projectId, id);
  return undefined;
}

/** Assign, atomically transfer, or unassign a project-defined worker role by stable session ID. */
export function assignRole(draft: Draft, args: Args<"projects_role">): Refusal {
  const refusal = checkRevision(draft, args.revision);
  if (refusal) return refusal;
  const { projectId, role, session: targetId, expectedSession } = args;
  const denied = checkChange(draft, projectId, role, targetId);
  if (denied) return denied;
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (project.archived) return { code: "archived" };
  if (!isValidRoleName(role)) {
    return invalid("role",
      `Role "${role}" must match /^[a-z][a-z0-9_-]{0,31}$/ and cannot be "orchestrator" or "worker".`);
  }
  // A stored team may fill a lead or release an existing address. Granting
  // another ordinary account role still requires the write gate.
  const stored = storedFor(project, role);
  const releasing = targetId === null && (stored !== null || storedIn(project).last.has(role));
  const allowed = ACCOUNT_ROLES || isLead(project, role) || (project.team && releasing);
  if (!isDefined(project, role) && !(allowed && draft.next.roles?.has(role))) {
    return invalid("role", `Project "${project.name}" has no custom worker role "${role}".`);
  }
  const current = holderOf(draft.next, projectId, role);
  if (expectedSession !== undefined && current !== expectedSession) {
    const suspended = stored === null ? null : suspension(project, draft.next.sessions.get(stored));
    const why = suspended !== null ? ` It is suspended while ${suspended}.`
      : expectedSession !== null && storedIn(project).last.get(role) === expectedSession ? " That session had it last, and has ended." : "";
    return invalid("expectedSession",
      `Role "${role}" is bound to ${current ?? "no session"}, not ${expectedSession ?? "no session"}.${why}`);
  }
  const runsProject = project.team?.orchestrator === role;
  let next: Project;
  if (targetId === null) {
    if (runsProject) return invalid("session", "The orchestrator's lead can be handed over, but cannot be unassigned.");
    // Also of a vacant role: then nobody is to get it back.
    next = cleared(project, role);
    if (stored === null && !storedIn(project).last.has(role)) return undefined;
  } else {
    const session = draft.next.sessions.get(targetId);
    if (!session) return notFound("session", targetId);
    if (session.ended || session.archived) return { code: "session_ended", session: targetId };
    if (session.assignment.projectId !== projectId) return { code: "not_a_member" };
    if (current === targetId) return undefined;
    const tooLong = readsAccountRoles(draft.next, project)
      ? checkGrant(draft, project, targetId, role)
      : checkLead(project, role, targetId)
      ?? (runsProject ? checkRoom(project, ORCHESTRATOR, targetId, role) ?? checkFormer(project) : checkRoom(project, role, targetId));
    if (tooLong) return tooLong;
    if (runsProject) {
      promote(draft, projectId, targetId);
      draft.next.revision += 1;
      return undefined;
    }
    if (isLead(project, role)) takesLead(draft, projectId, targetId);
    next = given(project, [role], targetId);
  }
  setProject(draft, next);
  if (targetId !== null) tell(draft, targetId);
  if (stored !== null) {
    if (isLead(project, role)) superviseByRole(draft, stored, projectId);
    tell(draft, stored);
  }
  draft.next.revision += 1;
  return undefined;
}
