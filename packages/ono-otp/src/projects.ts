import type { Commands, Project, State } from "./contract";
import { ASSIGNMENT_LIMIT, assignmentFor, customRoleOf, fitsFor, fitsForCustomRole, fitsShared, isValidRoleName } from "#otp/assignment";
import { invalid, nameKey, notFound, sameTarget, type Draft, type Refusal } from "#otp/draft";
import { releaseMisdirected } from "#otp/mailbox";
import { isOrchestrator, promote, superviseByRole, unsupervise, vacate } from "#otp/roles";
import * as timers from "#otp/timers";

type Args<K extends keyof Commands> = Commands[K]["args"];

function setProject(draft: Draft, project: Project): void {
  draft.next.projects = new Map(draft.next.projects).set(project.id, project);
}

function withBindings(project: Project, bindings: Record<string, string>): Project {
  const { roleBindings: _old, ...rest } = project;
  return Object.keys(bindings).length ? { ...rest, roleBindings: bindings } : rest;
}

function withRoles(project: Project, roles: Record<string, string>): Project {
  const { workerRoles: _old, ...rest } = project;
  return Object.keys(roles).length ? { ...rest, workerRoles: roles } : rest;
}

function checkRevision(draft: Draft, revision: number | undefined): Refusal {
  const current = draft.next.revision;
  return revision === undefined || revision === current ? undefined : { code: "revision_conflict", current };
}

function checkText(state: State, project: Project): Refusal {
  if (!project.name.trim()) return invalid("name", "A project needs a name.");
  const taken = [...state.projects.values()]
    .some(other => other.id !== project.id && nameKey(other.name) === nameKey(project.name));
  if (taken) return { code: "already_exists" };
  if (!fitsShared(project)) {
    return invalid("instructions", `The name and instructions must fit in ${ASSIGNMENT_LIMIT} characters.`);
  }
  // Any member can get the role, so both have to fit now and not at the handover.
  for (const role of ["orchestrator", "worker"] as const) {
    if (fitsFor(project, role)) continue;
    return invalid(`${role}Instructions`,
      `The name, the shared instructions and those for the ${role} must fit in ${ASSIGNMENT_LIMIT} characters together.`);
  }
  // Every defined custom worker role must fit with the name, shared, and worker instructions.
  for (const role of Object.keys(project.workerRoles ?? {})) {
    if (fitsForCustomRole(project, role)) continue;
    return invalid("workerRoles",
      `The name, shared instructions, worker instructions and those for role "${role}" must fit in ${ASSIGNMENT_LIMIT} characters together.`);
  }
  return undefined;
}

function applyRolePatch(
  project: Project,
  patch: Readonly<Record<string, string | null>> | undefined,
): Project | Exclude<Refusal, undefined> {
  if (patch === undefined) return project;
  const roles: Record<string, string> = { ...(project.workerRoles ?? {}) };
  const bindings = project.roleBindings ?? {};
  for (const [role, value] of Object.entries(patch)) {
    if (!isValidRoleName(role)) {
      return invalid("workerRoles",
        `Role "${role}" must match /^[a-z][a-z0-9_-]{0,31}$/ and cannot be "orchestrator" or "worker".`);
    }
    if (value === null || value === "") {
      const holder = bindings[role];
      if (holder !== undefined) {
        return invalid("workerRoles",
          `Role "${role}" is bound to session ${holder}. Unassign it with projects_role before deleting.`);
      }
      delete roles[role];
    } else {
      roles[role] = value;
    }
  }
  return withRoles(project, roles);
}

export function create(draft: Draft, args: Args<"projects_create">): Refusal {
  const { revision, sessions = [], workerRoles: rolePatch, ...fields } = args;
  const revRefusal = checkRevision(draft, revision);
  if (revRefusal) return revRefusal;
  const base: Project = {
    id: draft.id("project"), instructions: "", placement: null, harness: null, archived: false,
    pinned: false, icon: "", orchestrator: "vacant", vacancyReason: null, ...fields,
  };
  const patched = applyRolePatch(base, rolePatch);
  if ("code" in patched) return patched;
  const refusal = checkText(draft.next, patched);
  if (refusal) return refusal;
  setProject(draft, patched);
  return refile(draft, sessions, patched.id);
}

export function update(draft: Draft, args: Args<"projects_update">): Refusal {
  const { revision, projectId, workerRoles: rolePatch, ...fields } = args;
  const old = draft.next.projects.get(projectId);
  if (!old) return notFound("project", projectId);
  const revRefusal = checkRevision(draft, revision);
  if (revRefusal) return revRefusal;
  const patched = applyRolePatch({ ...old, ...fields }, rolePatch);
  if ("code" in patched) return patched;
  const refusal = checkText(draft.next, patched);
  if (refusal) return refusal;
  setProject(draft, patched);
  draft.next.revision += 1;
  if (patched.archived) timers.archive(draft, projectId);
  for (const { id, assignment } of draft.next.sessions.values()) {
    if (assignment.projectId !== projectId) continue;
    const customRole = assignment.role === "worker" ? customRoleOf(patched, id) : null;
    const next = assignmentFor(patched, assignment.role, customRole);
    // A text for another role does not concern it, and it is not to read its own again.
    if (next.projectName === assignment.projectName && next.instructions === assignment.instructions) continue;
    draft.assign(id, next);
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
  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    const vacates = old !== null && isOrchestrator(draft, id);
    if (old !== null) {
      const oldProject = draft.next.projects.get(old);
      const customRole = customRoleOf(oldProject, id);
      if (oldProject && customRole !== null) {
        const nextBindings = { ...(oldProject.roleBindings ?? {}) };
        delete nextBindings[customRole];
        setProject(draft, withBindings(oldProject, nextBindings));
      }
    }
    draft.assign(id, assignmentFor(project, "worker"));
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      if (vacates) vacate(draft, old, "moved");
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;
}

export function orchestrate(draft: Draft, args: Args<"projects_orchestrate">): Refusal {
  const refusal = checkRevision(draft, args.revision);
  if (refusal) return refusal;
  const { projectId, session: id, mode } = args;
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (project.archived) return { code: "archived" };
  const session = draft.next.sessions.get(id);
  if (!session) return notFound("session", id);
  // A session being deleted is archived ahead of its end.
  if (session.ended || session.archived) return { code: "session_ended", session: id };
  const holder = project.orchestrator === "vacant" ? null : project.orchestrator.session;
  if (holder === id) return undefined;
  if (mode === "assign" && holder !== null) return { code: "orchestrator_protected", session: holder };
  const member = session.assignment.projectId;
  if (member !== projectId) {
    if (mode === "promote") return { code: "not_a_member" };
    if (member !== null) return { code: "session_in_other_project" };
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
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (project.archived) return { code: "archived" };
  if (!isValidRoleName(role)) {
    return invalid("role",
      `Role "${role}" must match /^[a-z][a-z0-9_-]{0,31}$/ and cannot be "orchestrator" or "worker".`);
  }
  if (!(role in (project.workerRoles ?? {}))) {
    return invalid("role", `Project "${project.name}" has no custom worker role "${role}".`);
  }
  const current = project.roleBindings?.[role] ?? null;
  if (expectedSession !== undefined && current !== expectedSession) {
    return invalid("expectedSession",
      `Role "${role}" is bound to ${current ?? "no session"}, not ${expectedSession ?? "no session"}.`);
  }
  // Unassign.
  if (targetId === null) {
    if (current === null) return undefined;
    const nextBindings = { ...(project.roleBindings ?? {}) };
    delete nextBindings[role];
    const updated = withBindings(project, nextBindings);
    setProject(draft, updated);
    const prev = draft.next.sessions.get(current);
    if (prev && !prev.ended && prev.assignment.projectId === projectId && prev.assignment.role === "worker") {
      draft.assign(current, assignmentFor(updated, "worker", null));
    }
    draft.next.revision += 1;
    return undefined;
  }
  // Assign / atomic transfer.
  const session = draft.next.sessions.get(targetId);
  if (!session) return notFound("session", targetId);
  if (session.ended || session.archived) return { code: "session_ended", session: targetId };
  if (session.assignment.projectId !== projectId) return { code: "not_a_member" };
  if (isOrchestrator(draft, targetId)) return { code: "orchestrator_protected", session: targetId };
  const existing = customRoleOf(project, targetId);
  if (existing === role) return undefined;
  if (existing !== null) {
    return invalid("session", `Session ${targetId} already holds role "${existing}". Unassign or transfer it first.`);
  }
  const nextBindings = { ...(project.roleBindings ?? {}), [role]: targetId };
  const updated = withBindings(project, nextBindings);
  setProject(draft, updated);
  draft.assign(targetId, assignmentFor(updated, "worker", role));
  if (current !== null && current !== targetId) {
    const prev = draft.next.sessions.get(current);
    if (prev && !prev.ended && prev.assignment.projectId === projectId && prev.assignment.role === "worker") {
      draft.assign(current, assignmentFor(updated, "worker", null));
    }
  }
  draft.next.revision += 1;
  return undefined;
}
