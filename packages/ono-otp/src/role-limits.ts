// RFD 0021 §§3–5. Check the final bundle of each reader against that same reader before the edit.
import { projectSize, roleSize, rolesForText } from "#otp/assignment";
import type { Project, State } from "./contract";
import { roleText, rolesLastOf, rolesStoredFor, storedIn } from "#otp/holders";

const PROJECT = 6_000;
export const ROLE = 3_000;
const encoded = (text: string) => JSON.stringify(text).length;

type Reader = { label: string; names: readonly string[]; held?: readonly string[]; historical: boolean };

function readers(state: State, project: Project): Reader[] {
  const { held, last } = storedIn(project);
  const live = new Set(held.values());
  for (const s of state.sessions.values()) {
    if (s.assignment.projectId === project.id && !s.ended && s.worksAs !== undefined) live.add(s.id);
  }
  const result: Reader[] = [];
  for (const id of live) {
    const work = state.sessions.get(id)?.worksAs;
    result.push({ label: "session " + id, names: rolesForText(rolesStoredFor(project, id), work),
      held: rolesStoredFor(project, id), historical: false });
  }
  for (const id of new Set(last.values())) {
    result.push({ label: "last holder " + id, names: rolesLastOf(project, id), historical: true });
  }
  return result;
}

function excess(project: Project, reader: string, amount: number, limit: number): string {
  return project.name + " (" + project.id + "), " + reader + " exceeds " + limit + " by " + (amount - limit);
}

export function projectProblems(project: Project, old?: Project): string[] {
  const problems: string[] = [];
  const kinds = ["worker", "orchestrator"] as const;
  const readers = project.team ? [...kinds, "lead"] as const : kinds;
  const over = readers.filter(kind => projectSize(project, kind) > PROJECT);
  if (!over.length) return problems;
  if (!old?.archived || !project.archived) {
    return over.map(kind => excess(project, kind, projectSize(project, kind), PROJECT));
  }
  // While any project reader remains over, change only contributing fields and only downwards.
  const shorter = (before = "", after = "") => before === after || encoded(after) < encoded(before);
  if (!shorter(old.name, project.name) || !shorter(old.instructions, project.instructions)) {
    problems.push(project.name + " must shorten its shared fields");
  }
  for (const kind of kinds) {
    const field = kind === "worker" ? "workerInstructions" : "orchestratorInstructions";
    if (old[field] !== project[field] && (projectSize(old, kind) <= PROJECT || !shorter(old[field], project[field]))) {
      problems.push(project.name + " cannot change " + field + " in a partial repair");
    }
    if (projectSize(project, kind) > Math.max(PROJECT, projectSize(old, kind))) {
      problems.push(excess(project, kind, projectSize(project, kind), PROJECT));
    }
  }
  return problems;
}

type Mode = "activation" | "return" | "edit" | "account";

export function roleProblems(state: State, old: Project, project: Project, roles: State["roles"], mode: Mode): string[] {
  const problems: string[] = [];
  const implicated = new Set<string>();
  const changed = (name: string) => roleText(old, name, state.roles) !== roleText(project, name, roles);
  for (const reader of readers(state, project)) {
    const { names, historical, label } = reader;
    const was = roleSize(old, names, state.roles, reader.held);
    const size = roleSize(project, names, roles, reader.held);
    if (was > ROLE) for (const name of names) implicated.add(name);
    if (size <= ROLE || (mode === "return" && historical)) continue;
    if (mode === "edit" || mode === "account") {
      if (!names.some(changed)) continue;
      if (historical ? size <= was : mode === "edit" && project.archived && size < was) continue;
    }
    problems.push(excess(project, label, size, ROLE));
  }
  for (const [name, text] of Object.entries(project.workerRoles ?? {})) {
    const before = roleText(old, name);
    const size = roleSize(project, [name], roles);
    const shorter = before !== undefined && encoded(text) < encoded(before);
    if (mode === "account" || (mode === "edit" && before === text)) continue;
    if (mode === "edit" && (!old.archived || !project.archived || !shorter ||
        (roleSize(old, [name], state.roles) <= ROLE && !implicated.has(name)))) {
      problems.push(project.name + " can only shorten an offending archived role " + name);
    }
    if (size > ROLE && !(mode === "edit" && project.archived && shorter)) {
      problems.push(excess(project, "role " + name, size, ROLE));
    }
  }
  // A vacant lead must fit its list and contract too. Local texts were checked above.
  for (const name of Object.keys(project.team?.leads ?? {})) {
    if (mode === "account" && !changed(name)) continue;
    if (!roles?.has(name)) problems.push(project.name + " needs account role " + name);
    if (Object.hasOwn(project.workerRoles ?? {}, name) || (mode === "edit" && !changed(name))) continue;
    const size = roleSize(project, [name], roles);
    // Removing a legacy definition may uncover a shorter, still oversized
    // account text. Allow progress in the archive, never on return.
    if (mode === "edit" && old.archived && project.archived && size < roleSize(old, [name], state.roles)) continue;
    if (size > ROLE) problems.push(excess(project, "lead " + name, size, ROLE));
  }
  return problems;
}
