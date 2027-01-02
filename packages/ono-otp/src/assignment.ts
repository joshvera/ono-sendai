// What a session is told of its project (RFD 0001, "Project context"): the instructions for everybody, then those for the orchestrator
// or for workers (neither for a named lead), the team list for leads, then each applicable role text once.
// Put together here, so onod gets one text and need not know the difference.
import type { Assignment, Project, Role, State, Team } from "./contract";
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
} as const satisfies Record<Exclude<Role, "lead">, string>;

const customHeading = (role: string) => `For the ${role} role only:`;

type Texts = Pick<Project, "name" | "instructions" | "orchestratorInstructions" | "workerInstructions" | "workerRoles" | "team">;

const ownOf = ({ orchestratorInstructions, workerInstructions }: Texts, role: Role) =>
  role === "lead" ? "" : (role === "orchestrator" ? orchestratorInstructions : workerInstructions) ?? "";

const join = (shared: string, role: keyof typeof HEADING, own: string) => `${shared && `${shared}\n\n`}${HEADING[role]}\n${own}`;

const joinCustom = (base: string, role: string, own: string) => `${base && `${base}\n\n`}${customHeading(role)}\n${own}`;

// A job contributes text, never the reader's authority. Only an address can make a lead.
function leadOf(team: Team | undefined, held: readonly string[]) {
  if (!team) return undefined;
  if (held.includes(ORCHESTRATOR)) return team.orchestrator;
  return held.find(name => Object.hasOwn(team.leads, name));
}

function readerOf(team: Team | undefined, held: readonly string[]): Role {
  const lead = leadOf(team, held);
  if (held.includes(ORCHESTRATOR) || (lead && lead === team?.orchestrator)) return "orchestrator";
  return lead ? "lead" : "worker";
}

// Step 1 teams have no spawned roles. Render from the stored plan, never the current vacancies.
function teamList(team: Team | undefined, held: readonly string[]): string {
  const lead = leadOf(team, held);
  if (!team || !lead) return "";
  const others = inOrder(Object.keys(team.leads).filter(name => name !== lead));
  return "Your lead role: " + lead + ". Other leads: " + (others.join(", ") || "none") + ".\n"
    + "Name role or lead with each start. Delete an agent when nothing can come back to it. "
    + "For an executor, wait until its commit has landed.";
}

const customIn = (project: Pick<Project, "workerRoles">, roles: readonly string[], account?: State["roles"]) => inOrder(roles).filter(role => role !== ORCHESTRATOR)
  .map(role => ({ role, own: roleText(project, role, account) ?? "" }));

/** The held addresses choose the reader, even when the job adds another text. */
export function instructionsFor(project: Texts, roles: readonly string[], account?: State["roles"], held = roles): string {
  const { instructions: shared } = project;
  const reader = readerOf(project.team, held);
  const own = ownOf(project, reader);
  const instructions = reader !== "lead" && own.trim() ? join(shared.trim() && shared, reader, own) : shared;
  const list = teamList(project.team, held);
  const base = list ? (instructions.trim() ? instructions + "\n\n" : "") + list : instructions;
  return customIn(project, roles, account).filter(({ own }) => own.trim())
    .reduce((text, { role, own }) => joinCustom(text.trim() && text, role, own), base);
}

/** For a session with these roles, or as a plain worker with none. */
export function assignmentFor(project: Project | null, roles: readonly string[], account?: State["roles"], held = roles): Omit<Assignment, "revision"> {
  return project
    ? { role: readerOf(project.team, held), projectId: project.id, projectName: project.name, instructions: instructionsFor(project, roles, account, held) }
    : { role: "worker", projectId: null, projectName: null, instructions: "" };
}

/** Only for rendering. Mail and permissions continue to use the held roles alone. */
export const rolesForText = (held: readonly string[], work?: string) =>
  work === undefined || held.includes(work) ? held : [...held, work];

/** Account roles have a separate allowance. Reserve each separator even with no project text,
 * so that adding project instructions later cannot make the role bundle too large. */
export function roleSize(project: Pick<Project, "workerRoles" | "team">, roles: readonly string[], account: State["roles"], held = roles): number {
  const list = teamList(project.team, held);
  const contract = list || held.includes(ORCHESTRATOR) ? 1_400 : 0;
  const text = (list ? "\n\n" + list : "") + customIn(project, roles, account)
    .map(({ role, own }) => "\n\n" + joinCustom("", role, own)).join("");
  // The instructions are a single JSON string. Its outer quotes already count with the project.
  return contract + JSON.stringify(text).length - 2;
}

export const fitsWork = (project: Project, roles: readonly string[], account: State["roles"]) =>
  roleSize(project, roles, account) <= 3_000;

export function projectSize(project: Project, reader: Role): number {
  const own = ownOf(project, reader);
  const instructions = reader !== "lead" && own ? join(project.instructions, reader, own) : project.instructions;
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
  const reader = roles.includes(ORCHESTRATOR) ? "orchestrator" : "worker";
  const own = ownOf(project, reader);
  const base = own ? join(shared, reader, own) : shared;
  return fits(name, customIn(project, roles).filter(({ own }) => own).reduce((text, { role, own }) => joinCustom(text, role, own), base));
}

/** Those of `wants` that fit beside what a session has, the orchestrator's role first and then by name. */
export const whatFits = (project: Texts, has: readonly string[], wants: readonly string[]): readonly string[] =>
  inOrder(wants).reduce<readonly string[]>((kept, role) => fitsFor(project, [...has, ...kept, role]) ? [...kept, role] : kept, []);

export const fitsShared = ({ name, instructions }: Texts): boolean => fits(name, instructions);
