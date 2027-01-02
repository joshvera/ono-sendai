// RFD 0021 §6. Only First → Today needs these diagnostics. They describe one read,
// never permission to cut over. Second → First keeps the same bindings and work.
import type { Project, State } from "./contract";
import { fitsFor } from "#otp/assignment";
import { isDefined, ORCHESTRATOR, rolesStoredFor, storedIn } from "#otp/holders";
import { workerOfCommand } from "#otp/tabs";
import { roleInventory } from "#otp/upgrade";

// Today's projects_update checks both readers, each local role even if vacant,
// then each actual bundle (including suspended holders). Last holders need
// definitions but are not told their historical bundle.
function overLimit(project: Project) {
  const readers: { holder: string | null; roles: readonly string[] }[] = [
    { holder: null, roles: [] }, { holder: null, roles: [ORCHESTRATOR] },
  ];
  for (const role of Object.keys(project.workerRoles ?? {})) readers.push({ holder: null, roles: [role] });
  for (const holder of new Set(storedIn(project).held.values())) {
    const roles = rolesStoredFor(project, holder);
    if (roles.length > 1) readers.push({ holder, roles });
  }
  return readers.filter(({ roles }) => !fitsFor(project, roles));
}

function projectIssues(state: State, project: Project) {
  const missingLocal = [];
  const workOnly = [];
  for (const [role, { holder, suspended, last, tasks, workers }] of roleInventory(state, project)) {
    if ((holder !== null || last !== null || tasks.length > 0) && !isDefined(project, role)) {
      missingLocal.push({ role, holder, suspended, last, tasks });
    }
    // Today forgets this work even with a local text. It confers no inbox rights.
    for (const session of workers) {
      if (session !== holder) workOnly.push({ role, session });
    }
  }
  return { projectId: project.id, archived: project.archived, team: project.team !== undefined,
    missingLocal, workOnly, overLimit: overLimit(project) };
}

function pendingResumes(state: State) {
  const linked = [];
  for (const pending of state.pendingHostCommands.values()) {
    const { request, session, command, host } = pending;
    if (pending.confirmed || (command.name !== "agents_create" && command.name !== "agents_wake")) continue;
    // Mirror hostResult → neverThere. A new tab for a parked worker takes
    // another path. Current projects and roles cannot prove a resume settled.
    if (workerOfCommand(pending) !== session) continue;
    const predecessor = state.sessions.get(session)?.resumedFrom;
    if (predecessor != null) linked.push({ request, host, session, predecessor });
  }
  return linked;
}

export function todayRoleIssues(state: State) {
  const account: "absent" | "empty" | "populated" = state.roles === undefined ? "absent" : state.roles.size ? "populated" : "empty";
  return {
    account,
    projects: [...state.projects.values()].map(project => projectIssues(state, project)),
    pendingResumes: pendingResumes(state),
  };
}
