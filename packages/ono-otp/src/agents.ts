import { needsTab, reopen } from "#otp/parking";
import type {
  Command, Commands, HostCommand, MonitorOptions, Opening, Placement, Project, Requested, Session, Signal,
} from "./contract";
import { ROLE_ASSIGNMENTS } from "#otp/request";
import { assignmentFor, fitsWork, isValidRoleName, rolesForText } from "#otp/assignment";
import { holderOf, isLead, ORCHESTRATOR, rolesOf, rolesStoredFor, storedFor } from "#otp/holders";
import { labelOf } from "#otp/label";
import { submissionKey, invalid, notFound, recipient, type Draft, type Mail, type Refusal, type Sent, type Target } from "#otp/draft";
import { archiveEnded, erase, requestStop, settleDeletes, understands } from "#otp/host";
import { deliver, dormant, forget, isFull, place } from "#otp/mailbox";
import { rests } from "#otp/queries";
import { checkRemoval } from "#otp/role-changes";
import { end, supervise, superviseByRole, tell, unsupervise } from "#otp/roles";
import * as silence from "#otp/silence";
import { conversationOwner, ownerOf, placementFor, rootOf, tabFor, tabOf } from "#otp/tabs";

type Args<K extends keyof Commands> = Commands[K]["args"];

export const live = (draft: Draft, id: string): Session | Refusal => {
  const session = draft.next.sessions.get(id);
  if (!session) return notFound("session", id);
  return session.ended ? { code: "session_ended", session: id } : session;
};
export const isRefusal = (value: Session | Refusal): value is Refusal => value === undefined || "code" in value;

const hostOf = (workspace: string) => /^file:\/\/([^/]+)\//.exec(workspace)?.[1];

/** The effect names tabs. A repeat says the same, whatever has become of the worker's tabs. */
export function command(draft: Draft, worker: string, effect: HostCommand): void {
  draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(effect.request, {
    ...effect, ...(worker !== effect.session && { worker }), confirmed: false,
  });
  draft.send(worker, effect);
}

// ─── Opening ─────────────────────────────────────────────────────────────────

/** An explicit placement, then the project's default, then a group named after the project. */
export function placementOf(asked: Placement | null | undefined, project: Project | null): Placement | null {
  return asked ?? project?.placement ?? (project ? { group: project.name } : null);
}

type Plan = Pick<Session, "worksAs" | "harness" | "workspace" | "name" | "emoji" | "placement" | "resumedFrom" | "requested">;

/** Its harness may have run with other settings than ono's own, and the conversation is only there. */
const cannotResume = ({ adoption }: Session): Refusal => (adoption === null ? undefined
  : { code: "unsupported", reason: "A person started this agent, so ono does not know where its conversation is. Resume it by hand and adopt it again." });

function open(draft: Draft, plan: Plan, project: Project | null, opening: Opening): string | Refusal {
  if (plan.placement?.splitWith !== undefined) {
    const refusal = needsTab(ownerOf(draft.next, plan.placement.splitWith));
    if (refusal) return refusal;
  }
  const host = hostOf(plan.workspace);
  if (!host) return invalid("workspace", "Expected file://<host>/<path>.");
  const known = draft.next.hosts.get(host);
  if (!known) return notFound("host", host);
  if (!known.online) return { code: "unavailable", reason: `Host ${host} is offline.` };
  if (!understands(known, opening)) {
    const what = opening.name === "agents_wake" ? "pass a model or an effort on a wake" : "set an effort";
    return { code: "unsupported", reason: `The onod on ${host} is too old to ${what}. Update ono on that machine.` };
  }
  const id = draft.id("session");
  draft.next.sessions = new Map(draft.next.sessions).set(id, {
    ...(opening.name === "agents_create" && opening.args.prompt && { opening: true }),
    ...(plan.resumedFrom !== null && { resumeRoot: rootOf(draft.next, plan.resumedFrom) }),
    ...plan, id, host, createdAt: draft.now, sequence: 0, ready: false, activeTurn: null, awaitingSubagents: new Map(),
    blocks: new Map(), ended: null, archived: false, renamesTaken: 0, adoption: null,
    assignment: plan.worksAs === undefined
      ? { ...assignmentFor(project, []), revision: 0 }
      : { ...assignmentFor(project, [plan.worksAs], draft.next.roles), revision: 0 },
  });
  draft.next.revision += 1;
  draft.assign(id, {});
  command(draft, id, {
    type: "host_command", request: draft.id("request"), host, session: id, command: opening,
    harness: plan.harness, workspace: plan.workspace, placement: placementFor(draft.next, plan.placement),
    resumedFrom: plan.resumedFrom === null ? null : tabFor(draft.next, plan.resumedFrom),
    label: labelOf(plan), role: "worker",
  });
  return id;
}

function checkWork(draft: Draft, project: Project | null | undefined, role: string | null, held: readonly string[]): Refusal {
  if (!ROLE_ASSIGNMENTS) return invalid("role", "Role assignment is disabled.");
  if (!project) return invalid("role", "The agent needs a project.");
  if (project.archived) return { code: "archived" };
  if (project.team) return invalid("role", "Team role assignment is disabled.");
  if (role === null) return undefined;
  if (!isValidRoleName(role) || !draft.next.roles?.has(role)) return invalid("role", "Expected an account role.");
  if (!fitsWork(project, rolesForText(held, role), draft.next.roles)) {
    return invalid("role", "These roles together exceed the 3000 character limit.");
  }
}

export function create(draft: Draft, opening: Extract<Command, { name: "agents_create" }>): Refusal {
  const { args } = opening;
  const previous = draft.next.creations.get(args.idempotencyKey);
  if (previous) {
    if (previous.digest !== args.digest) return { code: "idempotencyConflict" };
    const session = draft.next.sessions.get(previous.session);
    if (!session) return notFound("session", previous.session);
    draft.response = { session, created: false };
    return undefined;
  }
  const project = args.projectId === undefined ? null : draft.next.projects.get(args.projectId);
  if (project === undefined) return notFound("project", args.projectId ?? "");
  if (project?.archived) return { code: "archived" };
  const { role, ...hostArgs } = args;
  if (role !== undefined) {
    const denied = checkWork(draft, project, role, []);
    if (denied) return denied;
  }
  // `ono ls` shows the names of tabs, also of older ones.
  const resumed = args.sessionId === undefined ? undefined : ownerOf(draft.next, args.sessionId);
  const refusal = resumed && cannotResume(resumed);
  if (refusal) return refusal;
  if (args.sessionId !== undefined && conversationOwner(draft.next, resumed?.id ?? args.sessionId)) {
    return invalid("sessionId", "That conversation has a worker that has not ended. Use agents_wake.");
  }
  const harness = args.harness ?? resumed?.harness ?? project?.harness;
  if (!harness) return invalid("harness", "Neither the request nor the project names a harness.");
  const workspace = args.workspace ?? resumed?.workspace;
  if (!workspace) return invalid("workspace", "Expected file://<host>/<path>.");
  const requested: Requested = { model: args.model ?? null, effort: args.effort ?? null };
  if (typeof args.supervisor === "string") {
    const supervisor = live(draft, args.supervisor);
    if (isRefusal(supervisor)) return supervisor;
    const needs = needsTab(supervisor);
    if (needs) return needs;
  }
  const id = open(draft, {
    ...(role !== undefined && { worksAs: role }),
    harness, workspace, name: args.name ?? "", emoji: args.emoji ?? "",
    placement: placementOf(args.placement, project), resumedFrom: resumed?.id ?? args.sessionId ?? null, requested,
  }, project, { name: opening.name, args: hostArgs });
  if (typeof id !== "string") return id;
  draft.next.creations = new Map(draft.next.creations).set(args.idempotencyKey, { session: id, digest: args.digest });
  const session = draft.next.sessions.get(id);
  if (session) draft.response = { session, created: true };
  // Registered with the session, so no event can come before its supervisor.
  const target: Target | null = typeof args.supervisor === "string" ? { session: args.supervisor }
    : args.supervisor === undefined && project ? { orchestratorOf: project.id } : null;
  if (target) supervise(draft, id, target, monitor(args.superviseOn, args.superviseOnce, args.superviseDelivery));
  return undefined;
}

/** A new session on the same conversation. It keeps the project and never the role. */
export function wake(draft: Draft, opening: Extract<Command, { name: "agents_wake" }>): Refusal {
  const { agentId } = opening.args;
  const old = draft.next.sessions.get(agentId);
  if (!old) return notFound("session", agentId);
  const refusal = cannotResume(old);
  if (refusal) return refusal;
  if (old.compute === "parking") return { code: "unavailable", reason: "This worker is being parked. Try again in a few seconds." };
  if (old.compute === "parked") {
    if (!draft.online(agentId)) return { code: "host_offline", session: agentId };
    return reopen(draft, old);
  }
  if (!old.ended || conversationOwner(draft.next, agentId)) return undefined;
  const project = old.assignment.projectId === null ? null
    : draft.next.projects.get(old.assignment.projectId) ?? null;
  const { harness, workspace, name, emoji, placement, requested } = old;
  const id = open(draft, { harness, workspace, name, emoji, placement, resumedFrom: agentId, requested }, project,
    { name: opening.name, args: { agentId, ...requested } });
  if (typeof id !== "string") return id;
  if (project) superviseByRole(draft, id, project.id);
  return undefined;
}

export function update(draft: Draft, { agentId, role, ...fields }: Args<"agents_update">): Refusal {
  const session = draft.next.sessions.get(agentId);
  if (!session) return notFound("session", agentId);
  if (role !== undefined) {
    if (session.ended) return { code: "session_ended", session: agentId };
    if (session.archived) return { code: "archived" };
    const needs = needsTab(session);
    if (needs) return needs;
    const project = draft.next.projects.get(session.assignment.projectId ?? "");
    const denied = checkWork(draft, project, role, rolesStoredFor(project, agentId));
    if (denied) return denied;
    draft.session(agentId, { worksAs: role ?? undefined });
    tell(draft, agentId);
  }
  if (fields.name === undefined && fields.emoji === undefined) return undefined;
  draft.session(agentId, fields);
  // The tab of an agent that has ended keeps the label it had.
  if (!session.ended) draft.name(agentId);
  return undefined;
}

export function configure(draft: Draft, request: Extract<Command, { name: "agents_configure" }>): Refusal {
  const session = live(draft, request.args.agentId);
  if (isRefusal(session)) return session;
  const needs = needsTab(session);
  if (needs) return needs;
  if (!draft.online(session.id)) return { code: "host_offline", session: session.id };
  command(draft, session.id, {
    type: "host_command", request: draft.id("request"), host: session.host, session: tabOf(session), command: request,
  });
  return undefined;
}

export function remove(draft: Draft, request: Extract<Command, { name: "agents_delete" }>): Refusal {
  const { agentId, mode, projectId } = request.args;
  const session = draft.next.sessions.get(agentId);
  if (!session) return notFound("session", agentId);
  if (projectId !== undefined && session.assignment.projectId !== projectId) {
    return { code: "forbidden" };
  }
  // Also while its role is suspended with the project: it has it again when that comes back.
  const project = draft.next.projects.get(session.assignment.projectId ?? "");
  if (project && rolesStoredFor(project, agentId).some(role => isLead(project, role))) {
    return invalid("agentId", "Hand over this session's lead role before deleting it.");
  }
  if (project && storedFor(project, ORCHESTRATOR) === agentId) {
    return { code: "orchestrator_protected", session: agentId, ...(project.archived && { suspended: true as const }) };
  }
  // Archiving an ended session leaves its last roles intact. Erasing it forgets them.
  if (project && (!session.ended || mode === "erase")) {
    const denied = checkRemoval(draft, project, agentId);
    if (denied) return denied;
  }
  if (session.compute === "parked") {
    draft.session(agentId, { archived: true, compute: undefined });
    end(draft, agentId, { type: "ended", reason: "normal", stranded: false, evidence: null });
    if (mode === "erase") erase(draft, agentId);
    return undefined;
  }
  if (session.ended) {
    if (mode === "erase") {
      erase(draft, agentId);
      settleDeletes(draft, agentId);
    } else archiveEnded(draft, session, request);
    return undefined;
  }
  if (session.adoption !== null) {
    return { code: "unsupported", reason: "A person started this agent in a tab of their own, which ono does not close. Delete the agent once it has ended." };
  }
  if (!draft.online(agentId)) return { code: "host_offline", session: agentId };
  // It ends when onod says so. Its last signals still arrive.
  draft.session(agentId, { archived: true });
  // Its roles are suspended until it has ended, or the delete has failed.
  tell(draft, agentId);
  silence.withdraw(draft, agentId);
  command(draft, agentId, {
    type: "host_command", request: draft.id("request"), host: session.host, session: tabOf(session), command: request,
  });
  return undefined;
}

// ─── Prompting and stopping ──────────────────────────────────────────────────

export function prompt(draft: Draft, args: Args<"agents_prompt">): Refusal {
  const { agentId, requestId, text, delivery = "followUp" } = args;
  const message = submissionKey(agentId, requestId);
  const previous = draft.next.submissions.get(message);
  if (previous) {
    if (previous.digest !== args.digest) return { code: "idempotencyConflict" };
    return undefined;
  }
  const session = live(draft, agentId);
  if (isRefusal(session)) return session;
  const project = session.assignment.projectId;
  let target: Target = { session: agentId };
  if (project && delivery !== "turn") {
    const owner = draft.next.projects.get(project);
    if (owner?.team) {
      // Even the orchestrator's prompts stay with the named lead it holds.
      const lead = rolesOf(draft.next, session).find(role => isLead(owner, role));
      if (lead !== undefined) target = { leadOf: project, lead };
    } else if (holderOf(draft.next, project, ORCHESTRATOR) === agentId) {
      target = { orchestratorOf: project };
    }
  }
  const mail: Mail & Sent = {
    delivery, message, target, text, createdAt: draft.now,
    source: { type: "prompt", quiet: args.quiet ?? false, agentId, requestId, digest: args.digest },
  };
  if (delivery === "turn") {
    if (dormant(draft.next, agentId)) return { code: "archived" };
    if (session.compute) {
      const why = session.compute === "parking" ? "being parked" : session.compute === "parked" ? "parked" : "being reopened";
      return { code: "unavailable", reason: `This worker is ${why}.` };
    }
    if (!draft.online(agentId)) return { code: "host_offline", session: agentId };
    draft.submission(mail, { status: "queued" });
    deliver(draft, mail, agentId);
    return undefined;
  }
  if (isFull(draft, target)) return { code: "mailbox_full", target };
  if (delivery === "interrupt" && session.activeTurn !== null && !session.ready && !dormant(draft.next, agentId)) {
    requestStop(draft, { session: agentId, turn: session.activeTurn });
  }
  place(draft, mail);
  return undefined;
}

export function cancel(draft: Draft, { agentId, submissionId }: Args<"agents_cancel">): Refusal {
  if (submissionId === undefined) {
    const session = live(draft, agentId);
    if (isRefusal(session)) return session;
    return session.activeTurn === null ? undefined : stop(draft, agentId, session.activeTurn);
  }
  const message = submissionKey(agentId, submissionId);
  const submission = draft.next.submissions.get(message);
  if (!submission) return notFound("submission", submissionId);
  if (submission.status === "queued") {
    const mail = draft.next.mailbox.find(item => item.message === message);
    // An attempt without a final answer may be in the composer. Taking it back would be a guess.
    if (!mail || draft.next.inFlight.some(({ key }) => key.message === mail.message)) return undefined;
    forget(draft, mail.message);
    draft.submission(mail, { status: "cancelled" });
    return undefined;
  }
  // Without a link nothing is pressed: the turn that is open now may be another one.
  if (submission.status !== "delivered" || submission.turn === null) return undefined;
  if (submission.outcome !== null) return undefined;
  return stop(draft, submission.key.session, submission.turn);
}

function stop(draft: Draft, session: string, turn: string): Refusal {
  if (recipient(draft.next, { session }) === null) return undefined;
  const isOver = draft.next.stops.some(({ stop: other, result }) =>
    other.session === session && other.turn === turn && result === "already_over");
  if (isOver) return undefined;
  if (!draft.online(session)) return { code: "host_offline", session };
  if (rests(draft.next, { session, turn })) return undefined;
  requestStop(draft, { session, turn });
  return undefined;
}

// ─── Supervision ─────────────────────────────────────────────────────────────

export function monitor(
  on: readonly Signal[] | undefined, once: boolean | undefined, delivery: "followUp" | "steer" | undefined,
): MonitorOptions {
  return { ...(on?.length ? { on } : {}), ...(once ? { once } : {}), ...(delivery ? { delivery } : {}) };
}

export function watch(draft: Draft, args: Args<"agents_supervise">): Refusal {
  const { supervisor, worker, on, once, delivery } = args;
  if (supervisor === worker) return invalid("supervisor", "An agent cannot supervise itself.");
  for (const id of [supervisor, worker]) {
    const session = live(draft, id);
    if (isRefusal(session)) return session;
  }
  const needs = needsTab(draft.next.sessions.get(supervisor));
  if (needs) return needs;
  draft.response = supervise(draft, worker, { session: supervisor }, monitor(on, once, delivery));
  return undefined;
}

export function unwatch(draft: Draft, { supervisionId, supervisor, worker }: Args<"agents_unsupervise">): Refusal {
  if (supervisionId === undefined && supervisor === undefined && worker === undefined) {
    return invalid("supervisionId", "Name a supervision, a supervisor or a worker.");
  }
  if (supervisionId !== undefined && !draft.next.supervisions.has(supervisionId)) {
    return notFound("supervision", supervisionId);
  }
  const { next } = draft;
  const count = next.supervisions.size;
  unsupervise(draft, supervision => (supervisionId ?? supervision.id) === supervision.id
    && (worker ?? supervision.worker) === supervision.worker
    && (supervisor === undefined || recipient(next, supervision.target) === supervisor));
  draft.response = { removed: next.supervisions.size < count };
  return undefined;
}
