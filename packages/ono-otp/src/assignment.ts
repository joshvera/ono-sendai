// What a session is told of its project (RFD 0001, "Project context"): the instructions for everybody, then those for its own role,
// and for a worker holding a project-defined role, that role's instructions last.
// Put together here, so onod gets one text and need not know the difference.
import type { Assignment, Project, Role } from "./contract";

// Claude Code takes at most 10,000 characters of hook context. The rest is for the framing
// and the orchestrator's contract, which onod adds.
export const ASSIGNMENT_LIMIT = 8_000;

export const ROLE_NAME = /^[a-z][a-z0-9_-]{0,31}$/;
const RESERVED_ROLES = new Set(["orchestrator", "worker"]);

export function isValidRoleName(name: string): boolean {
  return ROLE_NAME.test(name) && !RESERVED_ROLES.has(name);
}

const HEADING = {
  orchestrator: "For this project's orchestrator only:",
  worker: "For this project's workers only:",
} as const satisfies Record<Role, string>;

const customHeading = (role: string) => `For the ${role} role only:`;

type Texts = Pick<Project, "name" | "instructions" | "orchestratorInstructions" | "workerInstructions" | "workerRoles">;

const ownOf = ({ orchestratorInstructions, workerInstructions }: Texts, role: Role) =>
  (role === "orchestrator" ? orchestratorInstructions : workerInstructions) ?? "";

const join = (shared: string, role: Role, own: string) => `${shared && `${shared}\n\n`}${HEADING[role]}\n${own}`;

const joinCustom = (base: string, role: string, own: string) => `${base && `${base}\n\n`}${customHeading(role)}\n${own}`;

export function customRoleOf(project: Pick<Project, "roleBindings"> | null | undefined, sessionId: string): string | null {
  const bindings = project?.roleBindings;
  if (!bindings) return null;
  for (const [role, holder] of Object.entries(bindings)) {
    if (holder === sessionId) return role;
  }
  return null;
}

/** Without a text for the role, the shared one as it is. Custom role text is appended only for workers. */
export function instructionsFor(project: Texts, role: Role, customRole?: string | null): string {
  const { instructions: shared } = project;
  const own = ownOf(project, role);
  const base = own.trim() ? join(shared.trim() && shared, role, own) : shared;
  if (role !== "worker" || !customRole) return base;
  const custom = project.workerRoles?.[customRole] ?? "";
  return custom.trim() ? joinCustom(base.trim() && base, customRole, custom) : base;
}

export function assignmentFor(project: Project | null, role: Role, customRole?: string | null): Omit<Assignment, "revision"> {
  return project
    ? { role, projectId: project.id, projectName: project.name, instructions: instructionsFor(project, role, role === "worker" ? customRole : null) }
    : { role, projectId: null, projectName: null, instructions: "" };
}

/** onod sends both as JSON, so count what escaping adds. */
const fits = (name: string, instructions: string) => JSON.stringify({ name, instructions }).length <= ASSIGNMENT_LIMIT;

/** Blank texts count too. Nobody is told of them, but they are stored. */
export function fitsFor(project: Texts, role: Role): boolean {
  const { name, instructions: shared } = project;
  const own = ownOf(project, role);
  return fits(name, own ? join(shared, role, own) : shared);
}

/** Checks shared + workerInstructions + custom role heading + custom role text (blank texts count too). */
export function fitsForCustomRole(project: Texts, customRole: string): boolean {
  const { name, instructions: shared } = project;
  const own = ownOf(project, "worker");
  const base = own ? join(shared, "worker", own) : shared;
  const custom = project.workerRoles?.[customRole] ?? "";
  return fits(name, custom ? joinCustom(base, customRole, custom) : base);
}

export const fitsShared = ({ name, instructions }: Texts): boolean => fits(name, instructions);
