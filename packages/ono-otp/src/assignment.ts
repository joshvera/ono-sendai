// What a session is told of its project (RFD 0001, "Project context"): the instructions for everybody, then those for the orchestrator
// or for workers, then the roles it holds or works as, once each by name (RFD 0018 and 0021).
// Put together here, so onod gets one text and need not know the difference.
import type { Assignment, Project, Role, State } from "./contract";
import { inOrder, ORCHESTRATOR, roleText } from "#otp/holders";

// Claude Code takes at most 10,000 characters of hook context. The rest is for the framing
// and the orchestrator's contract, which onod adds.
export const ASSIGNMENT_LIMIT = 8_000;

export const ROLE_NAME = /^[a-z][a-z0-9_-]{0,31}$/;
const RESERVED_ROLES = new Set([ORCHESTRATOR, "worker"]);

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

const roleIn = (roles: readonly string[]): Role => roles.includes(ORCHESTRATOR) ? "orchestrator" : "worker";

const customIn = (project: Pick<Project, "workerRoles">, roles: readonly string[], account?: State["roles"]) => inOrder(roles).filter(role => role !== ORCHESTRATOR)
  .map(role => ({ role, own: roleText(project, role, account) ?? "" }));

/** Without a text for the role, the shared one as it is. The orchestrator is not told what is for workers. */
export function instructionsFor(project: Texts, roles: readonly string[], account?: State["roles"]): string {
  const { instructions: shared } = project;
  const own = ownOf(project, roleIn(roles));
  const base = own.trim() ? join(shared.trim() && shared, roleIn(roles), own) : shared;
  return customIn(project, roles, account).filter(({ own }) => own.trim())
    .reduce((text, { role, own }) => joinCustom(text.trim() && text, role, own), base);
}

/** For a session with these roles, or as a plain worker with none. */
export function assignmentFor(project: Project | null, roles: readonly string[], account?: State["roles"]): Omit<Assignment, "revision"> {
  return project
    ? { role: roleIn(roles), projectId: project.id, projectName: project.name, instructions: instructionsFor(project, roles, account) }
    : { role: "worker", projectId: null, projectName: null, instructions: "" };
}

/** Only for rendering. Mail and permissions continue to use the held roles alone. */
export const rolesForText = (held: readonly string[], work?: string) =>
  work === undefined || held.includes(work) ? held : [...held, work];

/** Account roles have a separate allowance. Reserve each separator even with no project text,
 * so that adding project instructions later cannot make the role bundle too large. */
export function roleSize(project: Pick<Project, "workerRoles">, roles: readonly string[], account: State["roles"]): number {
  const contract = roles.includes(ORCHESTRATOR) ? 1_400 : 0;
  const text = customIn(project, roles, account).map(({ role, own }) => "\n\n" + joinCustom("", role, own)).join("");
  // The instructions are a single JSON string. Its outer quotes already count with the project.
  return contract + JSON.stringify(text).length - 2;
}

export const fitsWork = (project: Project, roles: readonly string[], account: State["roles"]) =>
  roleSize(project, roles, account) <= 3_000;

export function projectSize(project: Project, reader: Role): number {
  const own = ownOf(project, reader);
  const instructions = own ? join(project.instructions, reader, own) : project.instructions;
  return JSON.stringify({ name: project.name, instructions }).length;
}

/** Whether a session would read the same again. Without a text of its own, an orchestrator can be told the same as a worker. */
export const isToldAlready = (told: Assignment, next: Omit<Assignment, "revision">): boolean =>
  next.role === told.role && next.projectId === told.projectId && next.projectName === told.projectName && next.instructions === told.instructions;

/** onod sends both as JSON, so count what escaping adds. */
const fits = (name: string, instructions: string) => JSON.stringify({ name, instructions }).length <= ASSIGNMENT_LIMIT;

/**
 * Whether one session can be told all of these roles, or without any what a worker is told. Blank texts count too. Nobody is told
 * of them, but they are stored.
 */
export function fitsFor(project: Texts, roles: readonly string[]): boolean {
  const { name, instructions: shared } = project;
  const own = ownOf(project, roleIn(roles));
  const base = own ? join(shared, roleIn(roles), own) : shared;
  return fits(name, customIn(project, roles).filter(({ own }) => own).reduce((text, { role, own }) => joinCustom(text, role, own), base));
}

/** Those of `wants` that fit beside what a session has, the orchestrator's role first and then by name. */
export const whatFits = (project: Texts, has: readonly string[], wants: readonly string[]): readonly string[] =>
  inOrder(wants).reduce<readonly string[]>((kept, role) => fitsFor(project, [...has, ...kept, role]) ? [...kept, role] : kept, []);

export const fitsShared = ({ name, instructions }: Texts): boolean => fits(name, instructions);
