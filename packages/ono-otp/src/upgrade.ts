import type { Mail, Project, Session, State } from "./contract";
import { assignmentFor, isToldAlready, rolesForText, whatFits } from "#otp/assignment";
import { isDefined, rolesOf, storedIn, suspension, withRoles } from "#otp/holders";
import { sameTarget, type Target } from "#otp/draft";
import { canonical, distinct, includes, tracks } from "#otp/silence";
import { tasks } from "#otp/inbox";
import { currentDone, pendingResume, resumePlacement } from "#otp/parking";
import { forgetComposer, hasTab, rootOf } from "#otp/tabs";
import { unitsOf } from "#otp/units";

type Pending = State["inFlight"][number];
type Old = Omit<Pending, "mail"> & { mail: Mail | Pending["mail"] };
type Queued = State["mailbox"][number];
/** What can be stored. Before there were wakes, a signal was typed as it was, and left the mailbox for a person's decision. */
export type Stored = Omit<State, "inFlight" | "unresolved"> & { inFlight: readonly Old[]; unresolved: readonly Old[] };

const queuedOf = ({ mail }: Old): Queued | null => {
  const { source, seen: _seen, ...rest } = mail;
  return source.type === "signal" ? { ...rest, source, delivery: mail.delivery === "turn" ? "followUp" : mail.delivery } : null;
};

/** An attempt at a signal becomes a wake with that signal, under the ID and text that onod knows. */
function asWake(old: Old): Pending {
  const { mail } = old;
  const { source } = mail;
  if (source.type !== "signal") return { ...old, mail: { ...mail, source } };
  const queued = queuedOf(old);
  return { ...old, mail: {
    ...mail, target: { session: old.key.session },
    source: { type: "wake", events: queued ? unitsOf(queued).flatMap(({ events }) => events) : [], workers: [source.worker] },
  } };
}

const isOld = ({ mail }: Old) => mail.source.type === "signal";
const isCurrent = (state: Stored): state is State => ![...state.inFlight, ...state.unresolved].some(isOld);

function isStanding({ sessions }: Stored, { source }: Queued): boolean {
  return source.type !== "signal" || source.kind !== "blocked"
    || sessions.get(source.worker)?.blocks.get(source.record)?.eventId === source.eventId;
}

type RoleReferences = {
  holder: string | null;
  suspended: boolean;
  last: string | null;
  lead: boolean;
  workers: string[];
  tasks: string[];
};

/** References in one project, including archives. Start from uses, not definitions:
 * even a missing definition must show up for a rollback inventory (RFD 0021 §6). */
export function roleInventory(state: State, project: Project): ReadonlyMap<string, Readonly<RoleReferences>> {
  const references = new Map<string, RoleReferences>();
  function entry(role: string): RoleReferences {
    const existing = references.get(role);
    if (existing) return existing;
    const created = { holder: null, suspended: false, last: null, lead: false, workers: [], tasks: [] };
    references.set(role, created);
    return created;
  }
  const { held, last } = storedIn(project);
  for (const [role, id] of held) {
    const ref = entry(role);
    ref.holder = id;
    ref.suspended = suspension(project, state.sessions.get(id)) !== null;
  }
  for (const [role, id] of last) entry(role).last = id;
  for (const role of Object.keys(project.team?.leads ?? {})) entry(role).lead = true;
  for (const session of state.sessions.values()) {
    if (!session.ended && session.assignment.projectId === project.id && session.worksAs !== undefined)
      entry(session.worksAs).workers.push(session.id);
  }
  // Both parties of an open task and every outstanding question still need their addresses (inbox.needsRole).
  for (const [name, task] of tasks(state, project.id)) {
    if (task.status === "closed") continue;
    const roles = new Set([task.offering, task.home]);
    for (const { from, to } of task.questions.values()) roles.add(from).add(to);
    for (const role of roles) entry(role).tasks.push(name);
  }
  return references;
}

// ─── Roles (RFD 0018, section 3) ─────────────────────────────────────────────

/**
 * An older ono-worker does not know of last holders, and keeps what is stored of them as it was. It leaves a custom role with a session that has
 * ended, and can leave one with a session that has moved, or more roles with one session than it can be told of. Nobody can be refused
 * here, so each session keeps what fits, in the order in which it is told.
 */
function rolesPutRight(state: State, project: Project): Project {
  const { held, last } = storedIn(project);
  const isMember = (session: Session | undefined) => session?.assignment.projectId === project.id;
  const hasEnded = (id: string) => {
    const session = state.sessions.get(id);
    return isMember(session) && session?.ended !== null;
  };
  const wanted = new Map<string, string[]>();
  for (const [role, id] of held) {
    const session = state.sessions.get(id);
    if (isMember(session) && session?.ended === null && isDefined(project, role)) wanted.set(id, [...wanted.get(id) ?? [], role]);
  }
  const kept = new Map([...wanted].flatMap(([id, roles]) => whatFits(project, [], roles).map(role => [role, id] as const)));
  const lastNow = new Map([...last].filter(([role]) => !held.has(role)));
  for (const [role, id] of held) if (hasEnded(id)) lastNow.set(role, id);
  const back = new Map([...lastNow].filter(([role, id]) => isDefined(project, role) && hasEnded(id)));
  const isSame = kept.size === held.size && back.size === last.size && [...back].every(([role, id]) => last.get(role) === id);
  return isSame ? project : withRoles(project, { held: kept, last: back });
}

/** What it is to do, put together anew. An older one told an orchestrator nothing of its custom roles, or somebody of a suspended one. */
function toldAnew(state: State, session: Session): Session {
  if (session.ended) return session;
  const { assignment } = session;
  const project = assignment.projectId === null ? null : state.projects.get(assignment.projectId) ?? null;
  // A previous Worker could persist a worker assignment for a busy lead.
  // Dormant teams keep their snapshot until an explicit return.
  if (state.roles && (!project?.team || project.archived)) return session;
  const held = rolesOf(state, session);
  const next = state.roles
    ? assignmentFor(project, rolesForText(held, session.worksAs), state.roles, held)
    : assignmentFor(project, held);
  return isToldAlready(assignment, next) ? session : { ...session, assignment: { ...next, revision: assignment.revision + 1 } };
}

/** The same map if nothing in it is another one. */
function each<T>(from: ReadonlyMap<string, T>, change: (value: T) => T): ReadonlyMap<string, T> {
  const next = new Map([...from].map(([id, value]) => [id, change(value)] as const));
  return [...next].every(([id, value]) => from.get(id) === value) ? from : next;
}

function withRolesPutRight(state: State): State {
  // Never reconstruct account bindings with the legacy local-only limit.
  if (state.roles && ![...state.projects.values()].some(project => project.team && !project.archived)) return state;
  const projects = state.roles ? state.projects : each(state.projects, project => rolesPutRight(state, project));
  const settled = projects === state.projects ? state : { ...state, projects };
  const sessions = each(state.sessions, session => toldAnew(settled, session));
  return settled === state && sessions === state.sessions ? state : { ...settled, sessions, revision: state.revision + 1 };
}

// ─── Workers and tabs (RFD 0014) ────────────────────────────────────────────

function withTabs(state: State): State {
  const sessions = each(state.sessions, session => {
    let next = session;
    if (session.resumedFrom !== null && session.resumeRoot === undefined) {
      next = { ...next, resumeRoot: rootOf(state, session.id) };
    }
    if (session.done && !currentDone(session)) next = { ...next, done: undefined, parkAt: undefined };
    if (session.placement?.splitWith !== undefined && (session.tabs?.length ?? 0) > 1) {
      // Older rows kept the original split. An unanswered open may still fail. After a lost reply the command
      // still has the exact group. If the command is gone, only the current group is known.
      const opening = pendingResume(state, session);
      if (!opening || (session.compute !== "resuming" && session.sequence > 0)) {
        next = { ...next, placement: opening && "placement" in opening ? opening.placement : resumePlacement(state, session) };
      }
    }
    return next;
  });
  const composers = new Set([
    ...state.failedClears.keys(), ...state.clearSeqs.keys(), ...state.refusals.keys(),
    ...state.pendingClears.map(key => key.session),
    ...state.uncleared.map(({ key }) => key.session), ...state.stops.map(({ stop }) => stop.session),
  ]);
  const gone = [...composers].filter(id => {
    const session = sessions.get(id);
    return session && !hasTab(session);
  });
  // A refused open could leave the tab's question queued beside the failure notice.
  const mailbox = state.mailbox.filter(mail => isStanding(state, mail));
  if (!gone.length && sessions === state.sessions && mailbox.length === state.mailbox.length) return state;
  const next = { ...state, sessions, mailbox };
  for (const id of gone) forgetComposer({ next }, id);
  return next;
}

/** An older writer recorded only the silence on each supervision. Pending mail
 * also proves notification, even when its subscription has since gone away. */
function withSilenceHistory(state: State): State {
  const pending = new Map<string, Target[]>();
  const notified = new Map<string, Target[]>();
  function add(index: Map<string, Target[]>, worker: string, target: Target) {
    const marks = index.get(worker) ?? [];
    marks.push(canonical(state, target));
    index.set(worker, marks);
  }
  for (const { source, target } of state.mailbox) {
    if (source.type !== "signal" || source.kind !== "silent") continue;
    const { worker, eventId } = source;
    const silence = state.sessions.get(worker)?.silence;
    if (silence && eventId === worker + ".silent." + silence.since) add(pending, worker, target);
  }
  for (const { worker, target, toldSilence } of state.supervisions.values()) {
    if (toldSilence !== undefined && toldSilence === state.sessions.get(worker)?.silence?.since)
      add(notified, worker, target);
  }
  const sessions = each(state.sessions, session => {
    const { id, silence } = session;
    if (!silence) return session;
    const waiting = pending.get(id) ?? [];
    const previous = silence.told ?? [];
    const told = distinct([...previous, ...notified.get(id) ?? [], ...waiting]);
    if ((!told.length && !silence.readRoles?.length) || !tracks(state, session, told)) return session;
    // A pending inherited role copy can coexist with a prior read. A named
    // subscription may share the role's message, so never infer a new read
    // just because a current writer stored no separate copy for the name.
    const readRoles = told.filter(mark => {
      if (includes(silence.readRoles, mark)) return !("session" in mark && includes(waiting, mark));
      if (silence.readRoles && includes(previous, mark)) return false;
      return !includes(waiting, mark);
    });
    const same = (a: readonly Target[], b: readonly Target[] | undefined) =>
      b !== undefined && a.length === b.length && a.every((target, i) => b[i] && sameTarget(target, b[i]));
    return same(told, silence.told) && same(readRoles, silence.readRoles)
      ? session : { ...session, silence: { ...silence, told, readRoles } };
  });
  return sessions === state.sessions ? state : { ...state, sessions };
}

/** The same object if there is nothing to do. */
export const upgrade = (state: Stored): State => withSilenceHistory(withTabs(withRolesPutRight(withWakes(state))));

function withWakes(state: Stored): State {
  if (isCurrent(state)) return state;
  const undecided = state.unresolved.filter(isOld);
  // A block that is over is not told any more, but the person's answer still frees the tab.
  const back = undecided.flatMap(old => queuedOf(old) ?? []).filter(mail => isStanding(state, mail));
  const place = (mailbox: readonly Queued[], mail: Queued) => {
    const later = mailbox.findIndex(other => other.delivery !== "interrupt" && other.createdAt > mail.createdAt);
    return later < 0 ? [...mailbox, mail] : [...mailbox.slice(0, later), mail, ...mailbox.slice(later)];
  };
  const unresolved = state.unresolved.map(asWake);
  return {
    ...state, inFlight: state.inFlight.map(asWake), unresolved, mailbox: back.reduce(place, state.mailbox),
    past: [...state.past, ...undecided.map(asWake).flatMap(({ key: { message, session }, mail: { source } }) =>
      source.type === "wake" ? [{ message, session, events: source.events, again: source.events, taken: false }] : [])],
  };
}
