import type { Caller, ContractError, Effect, HostFeature, Project, Session, SettleAction, State, SubmissionStatus, CommandResponse, Unresolved } from "./contract";
import { holderOf, isLead, ORCHESTRATOR, storedFor } from "#otp/holders";
import { labelOf } from "#otp/label";

export type Pending = State["inFlight"][number];
export type Sent = Pending["mail"];
export type Queued = State["mailbox"][number];
export type Mail = State["retained"][number]["mail"];
export type Target = Mail["target"];
// A refused input changes nothing. transition discards the draft.
export type Refusal = ContractError | undefined;

type Mutable<T> = { -readonly [K in keyof T]: T[K] };

export const DAY = 86_400_000;

export const notFound = (
  resource: Extract<ContractError, { code: "not_found" }>["resource"], id: string,
): ContractError => ({ code: "not_found", resource, id });

export const invalid = (field: string, reason: string): ContractError =>
  ({ code: "invalid_argument", field, reason });

/** Names that differ only in case or Unicode form are the same. */
export const nameKey = (name: string) => name.normalize("NFC").toLowerCase();

export const submissionKey = (agentId: string, requestId: string) =>
  `prompt.${JSON.stringify([agentId, requestId])}`;

export const sameKey = (a: Unresolved, b: Unresolved) =>
  a.message === b.message && a.session === b.session && a.attempt === b.attempt;

export const sameTarget = (a: Target, b: Target) =>
  "session" in a ? "session" in b && a.session === b.session
    : "orchestratorOf" in a ? "orchestratorOf" in b && a.orchestratorOf === b.orchestratorOf
    : "leadOf" in b && a.leadOf === b.leadOf && a.lead === b.lead;

export const without = <K, V>(map: ReadonlyMap<K, V>, key: K): ReadonlyMap<K, V> => {
  const next = new Map(map);
  next.delete(key);
  return next;
};

/** Membership survives a vacancy, but never follows a name to another project. */
export function leadTarget(state: Pick<State, "projects">, session: Session | undefined) {
  const member = session?.belongs;
  if (!member || member.project !== session.assignment.projectId) return null;
  const project = state.projects.get(member.project);
  return project && isLead(project, member.lead) ? { leadOf: member.project, lead: member.lead } : null;
}

/** The live session a target means now, or null while nobody can take its mail. */
export function recipient(state: Pick<State, "projects" | "sessions">, target: Target): string | null {
  if ("orchestratorOf" in target) return holderOf(state, target.orchestratorOf, ORCHESTRATOR);
  if ("leadOf" in target) {
    const project = state.projects.get(target.leadOf);
    return project && isLead(project, target.lead) ? holderOf(state, target.leadOf, target.lead) : null;
  }
  const session = state.sessions.get(target.session);
  return session && !session.ended ? session.id : null;
}

/**
 * Whose an attempt is that is out already. While the project is archived it stays with the session that has the role again with
 * the project. If it went back to the mailbox, that session could get the same prompt twice, which only a person may decide.
 */
export function addressee(state: Pick<State, "projects" | "sessions">, target: Target): string | null {
  if ("session" in target) return recipient(state, target);
  const role = "leadOf" in target ? target.lead : ORCHESTRATOR;
  const project = state.projects.get("leadOf" in target ? target.leadOf : target.orchestratorOf);
  if (!project?.archived) return recipient(state, target);
  if ("leadOf" in target && (!project.team || !Object.hasOwn(project.team.leads, role))) return null;
  const session = storedFor(project, role);
  return session === null ? null : recipient(state, { session });
}

/** One transition's copy of the state. Collections are replaced, never changed in place. */
export class Draft {
  readonly next: Mutable<State>;
  response?: CommandResponse;
  readonly effects: Effect[] = [];
  /** Sessions whose attempts without a final answer are asked about again. */
  readonly retries = new Set<string>();
  /** A wake-up that the state alone does not imply. */
  wakeAt: number | null = null;
  readonly before: State;
  readonly caller: Caller;
  readonly now: number;
  readonly mailboxLimit: number;
  private readonly inputId: string;
  private ids = 0;

  constructor(before: State, context: { now: number; inputId: string; mailboxLimit: number }, caller: Caller = "mcp") {
    this.before = before;
    this.caller = caller;
    this.next = { ...before };
    this.now = context.now;
    this.inputId = context.inputId;
    this.mailboxLimit = context.mailboxLimit;
  }

  /** Same input ID, same IDs, so replaying an input after a crash allocates nothing new. */
  id(kind: "session" | "project" | "supervision" | "attempt" | "request" | "wake" | "timer" | "stuck"): string {
    return `${this.inputId}.${kind}.${this.ids++}`;
  }

  session(id: string, patch: Partial<Session>): void {
    const old = this.next.sessions.get(id);
    if (!old) return;
    if (patch.archived !== undefined && old.archived !== patch.archived) {
      this.next.revision = this.before.revision + 1;
    }
    const updated = { ...old, ...patch };
    // A move ends membership, including stale marks and lead links that would become live on return.
    if (updated.assignment.projectId !== old.assignment.projectId) {
      delete updated.belongs;
      this.next.supervisions = new Map([...this.next.supervisions].filter(([, link]) =>
        link.worker !== id || !("leadOf" in link.target)));
    }
    // Clearing an optional field must leave it absent, as it will be after a reload from JSON.
    for (const [field, value] of Object.entries(patch)) {
      if (value === undefined) Reflect.deleteProperty(updated, field);
    }
    this.next.sessions = new Map(this.next.sessions).set(id, updated);
  }

  project(id: string, patch: Partial<Project>): void {
    const old = this.next.projects.get(id);
    if (old) this.next.projects = new Map(this.next.projects).set(id, { ...old, ...patch });
  }

  submission(mail: Mail | Sent, status: SubmissionStatus): void {
    if (mail.source.type !== "prompt") return;
    const { agentId, requestId, digest } = mail.source;
    const delivery = this.next.submissions.get(mail.message)?.delivery ?? mail.delivery;
    this.next.submissions = new Map(this.next.submissions).set(mail.message, {
      id: requestId, quiet: mail.source.quiet ?? false, agentId, requestId, digest, delivery, createdAt: mail.createdAt, updatedAt: this.now, ...status,
    });
  }

  online(session: string): boolean {
    const host = this.next.sessions.get(session)?.host;
    return host !== undefined && this.next.hosts.get(host)?.online === true;
  }

  /** Whether the onod of this session has said that it knows this. */
  knows(session: string, feature: HostFeature): boolean {
    const host = this.next.sessions.get(session)?.host;
    return host !== undefined && this.next.hosts.get(host)?.features?.includes(feature) === true;
  }

  /** The reader is durable. Only this delivery depends on the current host. */
  assignmentEffect(id: string, assignment: Session["assignment"]): Effect {
    const fallback = assignment.role === "lead" && !this.knows(id, "leads");
    return { type: "assign", session: id, assignment: fallback ? { ...assignment, role: "worker" } : assignment };
  }

  /** Dropped while the host is offline. Reconnecting sends everything still pending. */
  send(session: string, effect: Effect): void {
    if (this.online(session)) this.effects.push(effect);
  }

  /** Repeated until onod has answered. */
  settle(key: Unresolved, action: SettleAction): void {
    const settle = { ...key, action };
    this.next.pendingSettles = [...this.next.pendingSettles.filter(other => !sameKey(other, key)), settle];
    this.send(key.session, { type: "settle", settle });
  }

  /** Tells onod what its tab is to be called. An older onod would not know what to do with it. */
  name(id: string): void {
    const session = this.next.sessions.get(id);
    if (!session || session.compute === "parked" || this.next.hosts.get(session.host)?.features?.includes("names") !== true) return;
    this.send(id, { type: "name", session: id, label: labelOf(session), taken: session.renamesTaken });
  }

  /**
   * The revision rises with every step that changes it, and the new assignment goes out before any prompt. If a step changes it twice, only the
   * last one is sent, in the place of the first: onod can open the tab, or the connection break, before a second one comes.
   */
  assign(id: string, patch: Partial<Omit<Session["assignment"], "revision">>): void {
    const session = this.next.sessions.get(id);
    if (!session) return;
    const revision = (this.before.sessions.get(id)?.assignment.revision ?? 0) + 1;
    const assignment = { ...session.assignment, ...patch, revision };
    this.session(id, { assignment });
    if (session.ended || session.compute === "parked") return;
    const effect = this.assignmentEffect(id, assignment);
    const earlier = this.effects.findIndex(sent => sent.type === "assign" && sent.session === id);
    if (earlier < 0) this.send(id, effect);
    else this.effects[earlier] = effect;
  }
}

