// Who holds a role of a project, and what is stored of that (RFD 0018, sections 2 and 3).
//
// A step that only asks who holds a role asks `holderOf` or `rolesOf`. For a suspended role they say nobody. A step that clears a role, or
// refuses because somebody has it, goes by what is stored: `storedFor` and `rolesStoredFor`. Otherwise a suspended role would stay with
// a session that has ended or moved.
import type { Project, Session, ShownProject, State } from "./contract";
import { ACCOUNT_ROLES } from "#otp/request";

/** The name of the orchestrator's role among the others. No custom role can be called that. */
export const ORCHESTRATOR = "orchestrator";

type People = Pick<State, "projects" | "sessions">;

const byName = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The orchestrator's first, then by name. In this order they are told, and kept if not all of them fit. */
export const inOrder = (roles: Iterable<string>): readonly string[] =>
  [...roles].sort((a, b) => Number(b === ORCHESTRATOR) - Number(a === ORCHESTRATOR) || byName(a, b));

// ─── What is stored ──────────────────────────────────────────────────────────

export type Roles = {
  /** Who was given it, also while it is suspended. */
  readonly held: ReadonlyMap<string, string>;
  /** Who had it when its session ended, for `ono restart` alone. Never of a role that is held. */
  readonly last: ReadonlyMap<string, string>;
};

// Existing teams keep their account rules while new account writes are disabled.
export const readsAccountRoles = (state: Pick<State, "roles">, project: Project): boolean =>
  state.roles !== undefined && (ACCOUNT_ROLES || project.team !== undefined);

export const isLead = (project: Project, role: string): boolean =>
  project.team !== undefined && Object.hasOwn(project.team.leads, role);

export function storedIn({ orchestrator, roleBindings, lastHolders, team }: Project): Roles {
  const bindings = new Map(Object.entries(roleBindings ?? {}));
  const last = new Map(Object.entries(lastHolders ?? {}));
  const holder = team ? bindings.get(team.orchestrator) : orchestrator === "vacant" ? undefined : orchestrator.session;
  const held = holder === undefined ? bindings : new Map([[ORCHESTRATOR, holder], ...bindings]);
  if (team) last.delete(ORCHESTRATOR);
  return { held, last };
}

/** Without an empty field, as in a project that never had a custom role. */
export function withRoles(project: Project, { held, last }: Roles): Project {
  const { roleBindings: _bindings, lastHolders: _last, ...rest } = project;
  const orchestrator = held.get(project.team?.orchestrator ?? ORCHESTRATOR);
  const previous = [...last].filter(([role]) => !project.team || role !== ORCHESTRATOR);
  const bindings = [...held].filter(([role]) => role !== ORCHESTRATOR);
  return {
    ...rest,
    orchestrator: orchestrator === undefined ? "vacant" : { session: orchestrator },
    vacancyReason: orchestrator === undefined ? project.vacancyReason : null,
    ...(bindings.length > 0 && { roleBindings: Object.fromEntries(bindings) }),
    ...(previous.length > 0 && { lastHolders: Object.fromEntries(previous) }),
  };
}

const drop = (from: ReadonlyMap<string, string>, isGone: (role: string, session: string) => boolean) =>
  new Map([...from].filter(([role, session]) => !isGone(role, session)));

/** Whoever has it now, the last holder is forgotten. */
export function given(project: Project, roles: readonly string[], session: string): Project {
  const { held, last } = storedIn(project);
  const names = roles.map(role => role === ORCHESTRATOR ? project.team?.orchestrator ?? role : role);
  return withRoles(project, {
    held: new Map([...held, ...names.map(role => [role, session] as const)]), last: drop(last, role => names.includes(role)),
  });
}

/** Nobody has it, and nobody gets it back. */
export function cleared(project: Project, role: string): Project {
  const { held, last } = storedIn(project);
  return withRoles(project, { held: drop(held, other => other === role), last: drop(last, other => other === role) });
}

/** The session has ended, so it is the last holder of all that it had. */
export function lost(project: Project, session: string): Project {
  const { held, last } = storedIn(project);
  return withRoles(project, {
    held: drop(held, (_role, holder) => holder === session),
    last: new Map([...last, ...[...held].filter(([, holder]) => holder === session)]),
  });
}

/** The session has left the project or is erased. */
export function stripped(project: Project, session: string): Project {
  const { held, last } = storedIn(project);
  const isIts = (_role: string, holder: string) => holder === session;
  if (![...held, ...last].some(([role, holder]) => isIts(role, holder))) return project;
  return withRoles(project, { held: drop(held, isIts), last: drop(last, isIts) });
}

/** They were lost with a session that never came to be, and this one had them before. */
export function givenBack(project: Project, roles: readonly string[], session: string): Project {
  const { held, last } = storedIn(project);
  return withRoles(project, { held, last: new Map([...last, ...roles.map(role => [role, session] as const)]) });
}

export const storedFor = (project: Project, role: string): string | null => storedIn(project).held.get(role) ?? null;

const rolesIn = (from: ReadonlyMap<string, string>, session: string) =>
  inOrder([...from].flatMap(([role, holder]) => holder === session ? [role] : []));

/** Also those that are suspended. */
export const rolesStoredFor = (project: Project | undefined, session: string): readonly string[] =>
  project ? rolesIn(storedIn(project).held, session) : [];

/** Those that a restart gives back. */
export const rolesLastOf = (project: Project | undefined, session: string): readonly string[] =>
  project ? rolesIn(storedIn(project).last, session) : [];

export const isDefined = ({ workerRoles }: Project, role: string): boolean =>
  role === ORCHESTRATOR || Object.hasOwn(workerRoles ?? {}, role);

/** Local definitions replace account text, even for somebody who only works as the role. */
export function roleText({ workerRoles }: Pick<Project, "workerRoles">, role: string, roles?: State["roles"]): string | undefined {
  if (workerRoles && Object.hasOwn(workerRoles, role)) return workerRoles[role];
  return roles?.get(role)?.text;
}

// ─── Who holds it ────────────────────────────────────────────────────────────

/** Why nobody holds a role of this project that this session was given, or null if it is not suspended. */
export function suspension(project: Project, session: Session | undefined): string | null {
  if (project.archived) return "the project is archived";
  return session && !session.ended && session.archived ? `session ${session.id} is being deleted` : null;
}

const canHold = (project: Project, session: Session | undefined): boolean =>
  session !== undefined && session.assignment.projectId === project.id && !session.ended && suspension(project, session) === null;

/** The session that holds this role, or null. The only one to say so. */
export function holderOf({ projects, sessions }: People, projectId: string | null, role: string): string | null {
  const project = projectId === null ? undefined : projects.get(projectId);
  const holder = project ? storedFor(project, role) : null;
  return project && holder !== null && canHold(project, sessions.get(holder)) ? holder : null;
}

/** The roles that this session holds. */
export function rolesOf({ projects }: People, session: Session): readonly string[] {
  const project = session.assignment.projectId === null ? undefined : projects.get(session.assignment.projectId);
  return project && canHold(project, session) ? rolesStoredFor(project, session.id) : [];
}

/** As clients see it: who holds each role, and nothing of suspended or last holders. A vacant custom role has no key. */
export function shown({ sessions }: Pick<State, "sessions">, project: Project): ShownProject {
  const held = drop(storedIn(project).held, (_role, holder) => !canHold(project, sessions.get(holder)));
  const { lastHolders: _last, ...rest } = withRoles(project, { held, last: new Map() });
  return rest;
}
