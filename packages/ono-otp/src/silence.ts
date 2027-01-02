// A worker that is in a turn and has given no event for long (RFD 0005, section 1), nor written to its transcript
// (RFD 0009). That is a fact about what was heard: a long job can look the same as a hang.
import type { HostReport, Session, State, Supervision } from "./contract";
import { leadTarget, recipient, sameTarget, type Draft, type Target } from "#otp/draft";
import { forget } from "#otp/mailbox";
import { SILENT_AFTER_MINUTES, tabStatus } from "#otp/queries";
import { isLead, ORCHESTRATOR, rolesStoredFor, storedFor, storedIn } from "#otp/holders";
import { leadTrouble, store } from "#otp/roles";
import { busy, silent } from "#otp/signals";

const MINUTE = 60_000;
/** After a reconnect, so that onod can send what it has logged. */
const LOG_WAIT = MINUTE;
/** An agent in a loop writes all the time. After this long without an event it is reported all the same. */
const LONGEST = 180 * MINUTE;

// ─── The clock ───────────────────────────────────────────────────────────────

/** Nobody has to hear of it any more. A worker that is being deleted is not reported, but its clock runs on: that can fail. */
export function withdraw(draft: Draft, worker: string): void {
  for (const { message, source } of draft.next.mailbox) {
    if (source.type === "signal" && source.kind === "silent" && source.worker === worker) forget(draft, message);
  }
}

/** What was said about the silence before is over, whatever comes now. */
function set(draft: Draft, worker: string, silence: NonNullable<Session["silence"]> | null): void {
  withdraw(draft, worker);
  draft.session(worker, { silence });
}

/**
 * The worker has just done something. If it is not in a turn, there is nothing to wait for. While a delete is on its way,
 * it may be: that can still fail.
 */
export function begin(draft: Draft, worker: string): void {
  const session = draft.next.sessions.get(worker);
  if (!session) return;
  const isInTurn = tabStatus({ ...session, archived: false }) === "working";
  set(draft, worker, isInTurn ? { since: draft.now, notBefore: draft.now } : null);
}

/** The same, if it was not known to be at rest. Whatever has shut its gate since then does not mean that it works. */
export function renew(draft: Draft, worker: string): void {
  if (draft.next.sessions.get(worker)?.silence !== null) begin(draft, worker);
}

/** Not the same as looking at the status: the next delivery shuts the gate, and a turn that is long over shows again. */
export function over(draft: Draft, worker: string): void {
  if (draft.next.sessions.get(worker)?.silence !== null) set(draft, worker, null);
}

/** A connection that breaks often must not hide a hang, so only the report waits. */
export function reconnect(draft: Draft, { id, silence }: Session): void {
  // From before there was one. If it is null, the turn that is still open here is over.
  if (silence === undefined) begin(draft, id);
  else if (silence) draft.session(id, { silence: { ...silence, notBefore: draft.now + LOG_WAIT } });
}

const lastSign = ({ since, written }: NonNullable<Session["silence"]>) => Math.max(since, written ?? since);

/**
 * Only puts the report off. The silence stays the same one, so whoever was told of it is not told again. onod says how
 * long ago it was, since the report can come late and its clock can be wrong.
 */
export function wrote(draft: Draft, { host, sessions }: Extract<HostReport, { type: "activity" }>): void {
  for (const { session: id, quietSeconds } of sessions) {
    const session = draft.next.sessions.get(id);
    if (session?.host !== host || !session.silence) continue;
    const written = draft.now - quietSeconds * 1000;
    if (written > lastSign(session.silence)) draft.session(id, { silence: { ...session.silence, written } });
  }
}

// ─── Who is to be told ───────────────────────────────────────────────────────

/** The address stays on the mail. Only the history uses the canonical name. */
export function canonical(state: State, target: Target): Target {
  if (!("orchestratorOf" in target)) return target;
  const team = state.projects.get(target.orchestratorOf)?.team;
  return team ? { leadOf: target.orchestratorOf, lead: team.orchestrator } : target;
}

export const includes = (targets: readonly Target[] | undefined, target: Target) =>
  targets?.some(other => sameTarget(other, target)) ?? false;

export function distinct(targets: readonly Target[]): Target[] {
  const result: Target[] = [];
  for (const target of targets) if (!includes(result, target)) result.push(target);
  return result;
}

/** Leave plain projects on their existing supervision clocks. Once a team
 * participates, that silence keeps its history across moves and removal. */
export function tracks(state: State, session: Session, marks: readonly Target[]): boolean {
  const { projectId } = session.assignment;
  return session.silence?.told !== undefined || session.silence?.readRoles !== undefined
    || (projectId !== null && state.projects.get(projectId)?.team !== undefined)
    || marks.some(mark => "leadOf" in mark);
}

/** A receipt only settles mail that still belongs to this reader. A role and a
 * subscription by name can share one message. Suspended role mail still waits. */
export function read(draft: Draft, worker: string, target: Target, session: string): void {
  const { next } = draft;
  const watched = next.sessions.get(worker);
  const marks = [canonical(next, target)];
  if (!watched?.silence) return;
  const { silence } = watched;
  if (includes(silence.told, { session })) marks.push({ session });
  const id = next.sessions.get(session)?.assignment.projectId;
  const project = id ? next.projects.get(id) : undefined;
  if (project) {
    for (const role of rolesStoredFor(project, session)) {
      if (role !== ORCHESTRATOR && !isLead(project, role)) continue;
      const held = role === ORCHESTRATOR ? { orchestratorOf: project.id } : { leadOf: project.id, lead: role };
      const mark = canonical(next, held);
      if (!next.mailbox.some(({ source, target }) => source.type === "signal" && source.kind === "silent"
        && source.worker === worker && sameTarget(canonical(next, target), mark) && recipient(next, target) !== session)) {
        marks.push(mark);
      }
    }
  }
  // A named reader can still hold a team role after the worker moves away.
  // Decide whether this silence involves a team at the time of the receipt.
  if (!tracks(next, watched, marks)) return;
  draft.session(worker, { silence: { ...silence,
    told: distinct([...silence.told ?? [], ...marks]), readRoles: distinct([...silence.readRoles ?? [], ...marks]),
  } });
}

/** When mail about the new holder goes away, only an unread mark goes with it.
 * An inherited copy can overlap a confirmed read by the same logical role. */
export function dropped(draft: Draft, worker: string, target: Target): void {
  const silence = draft.next.sessions.get(worker)?.silence;
  if (!silence?.told) return;
  const role = canonical(draft.next, target);
  if (includes(silence.readRoles, role)) return;
  if (draft.next.mailbox.some(({ source, target: other }) => source.type === "signal" && source.worker === worker
    && source.kind === "silent" && !sameTarget(other, target) && sameTarget(canonical(draft.next, other), role))) return;
  const told = silence.told.filter(mark => !sameTarget(mark, role));
  draft.session(worker, { silence: { ...silence, told } });
}

/** A named asker's pending report follows its fallback role when the asker ends.
 * This says nothing about whether the role had already read a different copy. */
export function inherited(draft: Draft, worker: string, target: Target): void {
  const watched = draft.next.sessions.get(worker);
  const mark = canonical(draft.next, target);
  if (!watched?.silence || !tracks(draft.next, watched, [mark])) return;
  const { silence } = watched;
  const told = distinct([...silence.told ?? [], mark]);
  draft.session(worker, { silence: { ...silence, told } });
}

/** Ending a named subscription never transfers its read credit to the role. */
export function ended(draft: Draft, session: string): void {
  const keep = (mark: Target) => !("session" in mark && mark.session === session);
  for (const [worker, { silence }] of draft.next.sessions) {
    if (!silence?.told?.some(mark => !keep(mark))) continue;
    draft.session(worker, { silence: { ...silence,
      told: silence.told.filter(keep), readRoles: (silence.readRoles ?? []).filter(keep),
    } });
  }
}

type Audience = Pick<Supervision, "id" | "worker" | "target" | "on" | "delivery" | "once" | "toldSilence">
  & { derived?: true };

/** Scheduling and reporting must agree, including on a suspended holder and on stale subscriptions. */
function* audience(state: State): Iterable<Audience> {
  const leads = new Set<string>();
  for (const project of state.projects.values()) {
    if (!project.team) continue;
    const { held } = storedIn(project);
    for (const role of Object.keys(project.team.leads)) {
      const worker = held.get(role);
      if (!worker || state.sessions.get(worker)?.assignment.projectId !== project.id) continue;
      leads.add(worker);
      if (held.get(ORCHESTRATOR) !== worker) yield { worker, ...leadTrouble(project.id) };
    }
  }
  for (const link of state.supervisions.values()) {
    const { worker, target } = link;
    const session = state.sessions.get(worker);
    if ("orchestratorOf" in target && target.orchestratorOf === session?.assignment.projectId
      && (leads.has(worker) || leadTarget(state, session))) continue;
    if ("leadOf" in target) {
      const project = state.projects.get(target.leadOf);
      if (!project || session?.assignment.projectId !== project.id || !isLead(project, target.lead)
        || storedFor(project, target.lead) === worker) continue;
    }
    yield link;
  }
}

export function* deadlines(state: State): Iterable<number> {
  for (const listener of audience(state)) {
    const due = dueAt(state, listener);
    if (due !== null) yield due;
  }
}

/** In milliseconds, or null for never. */
function limitOf(state: State, { assignment: { projectId } }: Session): number | null {
  const own = projectId === null ? undefined : state.projects.get(projectId)?.silentAfterMinutes;
  const limit = own === undefined ? SILENT_AFTER_MINUTES : own;
  return limit === null ? null : limit * MINUTE;
}

/**
 * When this supervision is to hear of its worker's silence, or null. An orchestrator does not supervise itself, and that
 * must not ask for an alarm either: nothing would be done, and it would come again at once.
 */
function dueAt(state: State, listener: Audience): number | null {
  const { worker, target, on } = listener;
  const session = state.sessions.get(worker);
  if (!session?.silence || (on && !on.includes("silent"))) return null;
  const { since, notBefore } = session.silence;
  const toldSilence = includes(session.silence.told, canonical(state, target)) ? since : listener.toldSilence;
  if (toldSilence === since || tabStatus(session) !== "working") return null;
  if (state.hosts.get(session.host)?.online !== true || recipient(state, target) === worker) return null;
  const limit = limitOf(state, session);
  if (limit === null) return null;
  return Math.max(Math.min(lastSign(session.silence) + limit, since + Math.max(limit, LONGEST)), notBefore);
}

/** On an alarm. Every supervision that is due counts as told, also one whose reader has the message already. */
export function report(draft: Draft): void {
  const due = [...audience(draft.next)].filter(supervision => {
    const at = dueAt(draft.next, supervision);
    return at !== null && at <= draft.now;
  });
  for (const id of new Set(due.map(({ worker }) => worker))) {
    const worker = draft.next.sessions.get(id);
    if (!worker?.silence || worker.activeTurn === null) continue;
    const { since } = worker.silence;
    const mine = due.filter(supervision => supervision.worker === id);
    const request = draft.next.origins.get(JSON.stringify([id, worker.activeTurn]))?.requestId;
    const minutesFrom = (at: number) => Math.floor((draft.now - at) / MINUTE);
    const last = lastSign(worker.silence);
    // From 3 hours on the limit is reached first, and one write at the start would make a hang look busy.
    const limit = limitOf(draft.next, worker) ?? 0;
    const quiet = limit < LONGEST ? limit : SILENT_AFTER_MINUTES * MINUTE;
    const isQuiet = draft.now >= last + quiet;
    const detail = isQuiet ? silent(worker.activeTurn, id, minutesFrom(last), request)
      : busy(worker.activeTurn, id, minutesFrom(since), request);
    // A vacant or archived role has no session for store to coalesce by.
    const marks: Target[] = [];
    const addresses = mine.filter(({ target }) => {
      const mark = canonical(draft.next, target);
      if (includes(marks, mark)) return false;
      marks.push(mark);
      return true;
    });
    store(draft, worker, {
      kind: "silent", eventId: `${id}.silent.${since}`, detail,
      record: null, plainTurn: null, run: null, counts: false,
    }, addresses);
    if (tracks(draft.next, worker, marks)) {
      const told = distinct([...worker.silence.told ?? [], ...marks]);
      draft.session(id, { silence: { ...worker.silence, told, readRoles: worker.silence.readRoles ?? [] } });
    }
    draft.next.supervisions = new Map([...draft.next.supervisions].map(([key, supervision]) =>
      [key, mine.includes(supervision) ? { ...supervision, toldSilence: since } : supervision]));
  }
}
