import type { ProjectSnapshot, Session } from "ono-otp/contract";
import { ACCOUNT_ROLES } from "ono-otp/request";
import { teamPlan } from "ono-otp/queries";
import { readBack, STATUSES } from "#src/account";
import type { Account } from "#src/account";
import { invalid, ToolFailure } from "#src/errors";
import { array, boolean, describe, dict, either, id, integer, nullable, object, oneOf, string } from "#src/schema";
import { define } from "#src/tool";
import { wireProject, wireRef } from "#src/wire";

const MAX_SESSIONS = 4096;
const USAGE_BATCH = 8;

type Selector = string | { hostId: string; sessionId: string };

const selector = either(
  describe(string({ min: 1, max: 256 }), "Session/agent handle as '<host>:<sessionId>' or '<hostId>/<sessionId>'."),
  object({ hostId: id, sessionId: id }),
  "must be a '<host>:<sessionId>' string or a { hostId, sessionId } object",
);
export const projectId = describe(id, "Project ID (from projects_list or projects_get).");
const revision = describe(
  integer(0), "Optional directory revision for strict optimistic concurrency. When omitted, the latest revision is used.",
);
const name = string({ min: 1, max: 80, notBlank: true });
const icon = describe(oneOf(["folder", "orbit", "bolt", "cube", "layers", "cloud"]), "Project icon identifier.");
const text = string({ max: 32_768 });
const instructions = describe(text, "Instructions that every session of the project is given.");
const forRole = (who: string) => describe(text,
  `Instructions that only ${who} given, after the shared ones. Any agent can read them with projects_get, so put no secrets here. An empty string removes them. The name, the shared instructions and those for one role must fit in 8000 characters together.`);
const orchestratorInstructions = forRole("the session with the orchestrator role is");
const workerInstructions = forRole("the project's workers are");
export const roleName = describe(string({ min: 1, max: 32, pattern: "^[a-z][a-z0-9_-]{0,31}$" }),
  "Custom worker role slug (lowercase letters, digits, '-' or '_', cannot be 'orchestrator' or 'worker').");
const workerRoles = describe(dict(nullable(text)),
  "Patch of project-defined worker role instructions keyed by slug. A string sets/updates the role; null or empty string deletes it (refused while a session has it, also if the role is only suspended). Each role must fit in 8000 characters together with name, shared, and worker instructions, and so must all roles that one session has.");
const silentAfterMinutes = describe(nullable(integer(5, 1440)),
  "After how many minutes without an event or a write to its transcript a worker in a turn is reported to its supervisors as silent, or null for never (default: 30). Unless it is null, one that goes on writing is reported after 3 hours, or after this limit if it is longer.");

function parseSelector(raw: Selector, path: string): { host: string; id: string } {
  if (typeof raw !== "string") return { host: raw.hostId, id: raw.sessionId };
  const match = /^([^:/]+)[:/](.+)$/.exec(raw.trim());
  if (!match?.[1] || !match[2]) throw invalid(path, 'must be "<host>:<sessionId>" or "<hostId>/<sessionId>"');
  return { host: match[1], id: match[2] };
}

async function resolve(account: Account, selectors: readonly Selector[], path: string): Promise<Session[]> {
  if (selectors.length === 0) return [];
  const wanted = selectors.map((raw, index) => parseSelector(raw, `${path}[${index}]`));
  const known = new Map((await account.sessions({ status: STATUSES })).map((session) => [session.id, session]));
  const found = new Map<string, Session>();
  for (const { host, id: sessionId } of wanted) {
    const session = known.get(sessionId);
    if (session?.host !== host) {
      const hosts = await account.hosts();
      throw hosts.some((one) => one.id === host)
        ? new ToolFailure({ type: "unknownAgent", id: `${host}:${sessionId}` })
        : new ToolFailure({ type: "contract", error: { code: "not_found", resource: "host", id: host } });
    }
    if (found.has(sessionId)) throw invalid(path, `has a duplicate session "${host}:${sessionId}"`);
    found.set(sessionId, session);
  }
  return [...found.values()];
}

function snapshot({ project, members, revision }: ProjectSnapshot) {
  return { revision, project: wireProject(project, members) };
}

function withTimers(found: ProjectSnapshot) {
  const { project, revision } = snapshot(found);
  const team = teamPlan(found.project.team);
  return { revision, project: { ...project, ...(team && { team }) }, teamDigest: found.teamDigest, timers: found.timers };
}

function readProject(account: Account, projectId: string) {
  return readBack(async () => snapshot(await account.query("projects_get", { projectId })));
}

const accountTools = [
  define({
    name: "roles_list", family: "projects", effect: "read",
    description: "Read account roles, their digests, local overrides, inbox holders and workers.",
    input: object({}),
    async run(account) { return account.query("roles_list", undefined); },
  }),
  define({
    name: "roles_set", family: "projects", effect: "write",
    description: "Set instructions shared across all projects, including public projects. Omit project details. Omit digest only to create.",
    input: object({ role: roleName, text }, { digest: string({ min: 1 }) }),
    async run(account, args) { return { role: await account.command("roles_set", args) }; },
  }),
  define({
    name: "roles_remove", family: "projects", effect: "destroy",
    description: "Remove an unused account role with its current digest from roles_list.",
    input: object({ role: roleName, digest: string({ min: 1 }) }),
    async run(account, args) { return account.command("roles_remove", args); },
  }),
];

export const projectTools = [
  ...(ACCOUNT_ROLES ? accountTools : []),
  define({
    name: "projects_list",
    description: "List all projects on this account with their instructions (shared, orchestrator-only and worker-only), orchestrator and member sessions (<host>:<sessionId>).",
    family: "projects",
    effect: "read",
    input: object({}, { includeArchived: describe(boolean, "Include archived projects (default: true).") }),
    async run(account, { includeArchived = true }) {
      const { projects, revision } = await account.query("projects_list", { includeArchived });
      return { revision, projects: projects.map(({ project, members }) => wireProject(project, members)) };
    },
  }),
  define({
    name: "projects_get",
    description: "Fetch one project by projectId or case-insensitive name, including its current member sessions, orchestrator, timers and the teamDigest for projects_team_set. A timer is running, waiting (due, and not delivered yet) or unconfirmed (somebody may have it). A role is vacant once its session has ended, and while that is being deleted or the project is archived.",
    family: "projects",
    effect: "read",
    input: object({}, { projectId, name: describe(name, "Case-insensitive project name.") }),
    async run(account, args) {
      if (args.projectId === undefined) {
        if (args.name === undefined) throw invalid("projectId", "or name is required");
        return withTimers(await account.query("projects_get", { name: args.name.trim() }));
      }
      const found = await account.query("projects_get", { projectId: args.projectId });
      // With both given, both must match.
      if (args.name !== undefined && fold(args.name) !== fold(found.project.name)) {
        throw new ToolFailure({ type: "contract", error: { code: "not_found", resource: "project", id: args.projectId } });
      }
      return withTimers(found);
    },
  }),
  define({
    name: "projects_create",
    description: "Create a new project on this account with optional instructions (shared, orchestrator-only and worker-only), icon, pin state, and initial member sessions.",
    family: "projects",
    effect: "write",
    input: object({ name }, {
      icon, instructions, orchestratorInstructions, workerInstructions, workerRoles, pinned: boolean, revision, silentAfterMinutes,
      sessions: describe(array(selector, 0, MAX_SESSIONS), "Optional initial sessions to file into the new project."),
    }),
    async run(account, { sessions = [], ...fields }) {
      const members = await resolve(account, sessions, "sessions");
      const project = await account.command("projects_create", {
        icon: "folder", instructions: "", pinned: false, ...fields, sessions: members.map((session) => session.id),
      });
      return readProject(account, project.id);
    },
  }),
  define({
    name: "projects_update",
    description: "Update a project's name, icon, instructions (shared, orchestrator-only and worker-only), pinned state, archived state, or how long a worker can be silent. Archiving removes its timers and suspends its roles: whoever had them has them again when the project is back, and the orchestrator's mail waits until then.",
    family: "projects",
    effect: "write",
    input: object({ projectId }, {
      name, icon, instructions, orchestratorInstructions, workerInstructions, workerRoles, pinned: boolean, archived: boolean, revision, silentAfterMinutes,
    }),
    async run(account, args) {
      const { projectId: _project, revision: _revision, ...changes } = args;
      if (Object.keys(changes).length === 0) throw invalid("", "must include at least one field to update");
      const project = await account.command("projects_update", args);
      return readProject(account, project.id);
    },
  }),
  define({
    name: "projects_team_set",
    description: "Remove a project's team with team: null and the teamDigest from projects_get. A stale digest requires a new plan. Removal requires the viewer or the project orchestrator through change_role. Team creation and changes are disabled.",
    family: "projects",
    effect: "write",
    input: object({
      projectId,
      digest: describe(string({ min: 1 }), "The unchanged teamDigest from projects_get."),
      team: nullable(object({ orchestrator: roleName, leads: array(roleName) })),
    }),
    async run(account, args) {
      await account.command("projects_team_set", args);
      return readBack(async () => withTimers(await account.query("projects_get", { projectId: args.projectId })));
    },
  }),
  define({
    name: "projects_move",
    description:
      "Add or move one or more sessions (<host>:<sessionId> or <hostId>/<sessionId>) into a project, or pass projectId: null to remove them from any project.",
    family: "projects",
    effect: "write",
    input: object({
      projectId: describe(nullable(projectId), "Destination project ID, or null to unfile sessions back to standalone."),
      sessions: array(selector, 1, MAX_SESSIONS),
    }, { revision }),
    async run(account, args) {
      const members = await resolve(account, args.sessions, "sessions");
      await account.command("projects_move", { ...args, sessions: members.map((session) => session.id) });
      const target = args.projectId;
      const result = target === null ? { project: null } : await readProject(account, target);
      return { ...result, moved: members.map(wireRef) };
    },
  }),
  define({
    name: "projects_orchestrate",
    description:
      "Assign a project's initial orchestrator (mode='assign') or hand off the role to an existing member session without moving either session (mode='promote'). When mode is omitted, assigns if vacant or promotes if an orchestrator already exists. Both sessions keep their custom worker roles. Refused if either could not be told of all its roles in 8000 characters: hand over custom roles first.",
    family: "projects",
    effect: "write",
    input: object({ projectId, session: selector }, {
      mode: describe(oneOf(["assign", "promote"]), "Optional explicit operation mode."), revision,
    }),
    async run(account, args) {
      const { host, id: sessionId } = parseSelector(args.session, "session");
      const session = await account.session(`${host}:${sessionId}`);
      const project = await account.command("projects_orchestrate", { ...args, session: session.id });
      return readProject(account, project.id);
    },
  }),
  define({
    name: "projects_role",
    description:
      "Assign, atomically transfer, or unassign (session: null) a project-defined worker role by stable session identity. Pass optional expectedSession for compare-and-swap transfers or unassigns. A session can have several roles, and the orchestrator can have them too, if what it is told fits in 8000 characters. Unassigning a vacant role keeps a restart from giving it back.",
    family: "projects",
    effect: "write",
    input: object({ projectId, role: roleName, session: nullable(selector) }, {
      expectedSession: describe(nullable(selector), "Optional expected current holder (<host>:<sessionId>, or null for a vacant role, also if its last holder has ended) for compare-and-swap safety."),
      revision,
    }),
    async run(account, args) {
      const session = args.session === null ? null : (await account.session(
        `${parseSelector(args.session, "session").host}:${parseSelector(args.session, "session").id}`,
      )).id;
      const expectedSession = args.expectedSession === undefined ? undefined
        : args.expectedSession === null ? null
        : (await account.session(
          `${parseSelector(args.expectedSession, "expectedSession").host}:${parseSelector(args.expectedSession, "expectedSession").id}`,
        )).id;
      const project = await account.command("projects_role", {
        projectId: args.projectId, role: args.role, session,
        ...(expectedSession === undefined ? {} : { expectedSession }),
        ...(args.revision === undefined ? {} : { revision: args.revision }),
      });
      return readProject(account, project.id);
    },
  }),
  define({
    name: "projects_usage",
    description: "Read token usage for a project's member sessions without changing any session.",
    family: "projects",
    effect: "read",
    input: object({ projectId }, {
      sessions: describe(
        array(selector, 1, USAGE_BATCH), "Optional subset of up to 8 member sessions to meter. Omit to meter all members of the project.",
      ),
    }),
    async run(account, args) {
      const chosen = await resolve(account, args.sessions ?? [], "sessions");
      const usage = await account.query("projects_usage", {
        projectId: args.projectId, ...(args.sessions ? { sessions: chosen.map((session) => session.id) } : {}),
      });
      const rows = await Promise.all(usage.map(async ({ session, tokens }) => ({
        ...wireRef(chosen.find((one) => one.id === session) ?? await account.query("agents_get", { agentId: session })),
        usage: { totalTokens: tokens },
      })));
      const totalTokens = usage.reduce((sum, { tokens }) => sum + tokens, 0);
      return { projectId: args.projectId, rows, totals: { sessions: rows.length, totalTokens } };
    },
  }),
];

function fold(text: string): string {
  return text.trim().normalize("NFC").toLowerCase();
}
