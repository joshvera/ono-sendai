import type { Lifecycle, MonitorOptions, Project, Run, Said, Session, Signal, Supervision } from "./contract";
import { preview } from "#otp/records";
import { ACCOUNT_ROLES, ROLE_ASSIGNMENTS } from "#otp/request";
import { assignmentFor, isToldAlready, rolesForText } from "#otp/assignment";
import { leadTarget, recipient, sameTarget, without, type Draft, type Mail, type Target } from "#otp/draft";
import { given, isLead, lost, ORCHESTRATOR, rolesOf, rolesStoredFor, storedFor, stripped } from "#otp/holders";
import { dropOwnMail, forget, place, promptOf, releaseMisdirected } from "#otp/mailbox";
import { finish } from "#otp/outcomes";
import { endRuns } from "#otp/runs";
import { aboutOf, format, isTrouble } from "#otp/signals";
import * as silence from "#otp/silence";
import * as stuck from "#otp/stuck";
import { forgetComposer } from "#otp/tabs";

// ─── The roles of a project (RFD 0018) ────────────────────────────────────────

export function setProject(draft: Draft, project: Project): void {
  const before = draft.next.projects.get(project.id);
  draft.next.projects = new Map(draft.next.projects).set(project.id, project);
  if (!project.team || !Object.keys(project.team.leads).some(role =>
    before?.roleBindings?.[role] !== project.roleBindings?.[role])) return;
  // A lead can change hands without a promotion, including on restart.
  releaseMisdirected(draft);
  for (const { target, source, message } of draft.next.mailbox) {
    if ("leadOf" in target && target.leadOf === project.id && source.type === "signal"
      && recipient(draft.next, target) === source.worker) {
      if (source.kind === "silent") silence.dropped(draft, source.worker, target);
      forget(draft, message);
    }
  }
}

/** Tells a session what it is to do now, unless that is what it was told last: it is not to read its own text again. */
export function tell(draft: Draft, id: string): void {
  const session = draft.next.sessions.get(id);
  if (!session || session.ended) return;
  const { assignment } = session;
  const project = assignment.projectId === null ? null : draft.next.projects.get(assignment.projectId) ?? null;
  const held = rolesOf(draft.next, session);
  // The team can have just been removed. Its former leads keep their ordinary role texts.
  const team = project && (project.team ?? draft.before.projects.get(project.id)?.team);
  const next = project && (team || (ACCOUNT_ROLES || ROLE_ASSIGNMENTS)) && draft.next.roles
    ? assignmentFor(project, rolesForText(held, session.worksAs), draft.next.roles, held)
    : assignmentFor(project, held);
  const before = draft.before.sessions.get(id);
  const changed = before && rolesOf(draft.before, before).join(",") !== rolesOf(draft.next, session).join(",");
  if (!isToldAlready(assignment, next) || (changed && (preview(draft.next, id) || preview(draft.before, id))))
    draft.assign(id, next);
}

/** It leaves the project, so it has none of its roles any more, also not as the last holder. */
export function strip(draft: Draft, projectId: string, session: string): void {
  const project = draft.next.projects.get(projectId);
  if (!project) return;
  const vacates = storedFor(project, ORCHESTRATOR) === session;
  setProject(draft, { ...stripped(project, session), ...(vacates && { vacancyReason: "moved" }) });
  if (vacates) releaseMisdirected(draft);
}

/** Fill the orchestrator's role or hand it over. The other roles of both sessions stay. Waiting mail follows the role, except mail about its new holder. */
export function promote(draft: Draft, project: string, session: string): void {
  const found = draft.next.projects.get(project);
  if (!found) return;
  const old = storedFor(found, ORCHESTRATOR);
  if (found.team) takesLead(draft, project, session);
  setProject(draft, given(found, [ORCHESTRATOR], session));
  tell(draft, session);
  if (old !== null) {
    // Also takes back what only the orchestrator is told.
    tell(draft, old);
    superviseByRole(draft, old, project);
  }
  beginsToRead(draft, project, session, old);
}

/** The role's mail has a reader who is not to hear of itself: somebody was given the role, or has it again with its project. */
export function beginsToRead(draft: Draft, project: string, session: string, old: string | null): void {
  untell(draft, project, session, old);
  stuck.untell(draft, project, session);
  releaseMisdirected(draft);
  dropOwnMail(draft);
}

/**
 * A waiting report of the new holder's silence is dropped with its other mail. Nobody has read it, so it does not count:
 * whoever gets the role next hears of it, and so does the old holder if that one message was for both its supervisions.
 */
function untell(draft: Draft, project: string, worker: string, old: string | null): void {
  const reports = draft.next.mailbox.filter(({ source }) =>
    source.type === "signal" && source.kind === "silent" && source.worker === worker);
  const waits = (target: Target) => reports.some(mail => sameTarget(mail.target, target));
  const role = { orchestratorOf: project };
  if (!waits(role)) return;
  silence.dropped(draft, worker, role);
  const named = old === null || waits({ session: old }) ? null : { session: old };
  if (named) silence.dropped(draft, worker, named);
  draft.next.supervisions = new Map([...draft.next.supervisions].map(([id, supervision]) => {
    const { toldSilence: _told, ...rest } = supervision;
    const isUntold = supervision.worker === worker
      && (sameTarget(supervision.target, role) || (named !== null && sameTarget(supervision.target, named)));
    return [id, isUntold ? rest : supervision];
  }));
}

// ─── Supervision ─────────────────────────────────────────────────────────────

export function supervise(
  draft: Draft, worker: string, target: Target, options: MonitorOptions,
) {
  const old = [...draft.next.supervisions.values()]
    .find(other => other.worker === worker && sameTarget(other.target, target));
  const id = old?.id ?? draft.id("supervision");
  const supervision: Supervision = {
    ...options, id, worker, target, createdAt: old?.createdAt ?? draft.now, updatedAt: draft.now,
    ...(old?.toldSilence !== undefined && { toldSilence: old.toldSilence }),
  };
  draft.next.supervisions = new Map(draft.next.supervisions).set(id, supervision);
  return { supervision, created: !old };
}

const isSupervised = (draft: Draft, worker: string, target: Target) =>
  [...draft.next.supervisions.values()].some(other => other.worker === worker && sameTarget(other.target, target));

export function superviseByRole(draft: Draft, worker: string, project: string): void {
  // A fresh wake inherits the affiliation. A move or a former holder does not.
  const session = draft.next.sessions.get(worker);
  const previous = session?.resumedFrom && !draft.before.sessions.has(worker)
    ? draft.next.sessions.get(session.resumedFrom) : undefined;
  const lead = leadTarget(draft.next, previous);
  const target = lead?.leadOf === project ? lead : { orchestratorOf: project };
  if ("leadOf" in target) draft.session(worker, { belongs: { project, lead: target.lead } });
  if (!isSupervised(draft, worker, target)) supervise(draft, worker, target, {});
}

export function leavesLead(draft: Draft, session: string, project: string): void {
  const member = draft.next.sessions.get(session);
  if (member?.belongs?.project !== project) return;
  const { belongs: _belongs, ...rest } = member;
  draft.next.sessions = new Map(draft.next.sessions).set(session, rest);
}

export function takesLead(draft: Draft, project: string, session: string): void {
  leavesLead(draft, session, project);
  unsupervise(draft, ({ worker, target }) => worker === session &&
    ("orchestratorOf" in target ? target.orchestratorOf === project : "leadOf" in target && target.leadOf === project));
}

export function unsupervise(draft: Draft, matches: (supervision: Supervision) => boolean): void {
  draft.next.supervisions = new Map([...draft.next.supervisions].filter(([, other]) => !matches(other)));
}

type Heard = {
  eventId: string; kind: Signal; detail: string;
  /** Of a block. Null is the agent itself. */
  record: string | null;
  /** The turn, if that has just completed and nothing else is to be said. */
  plainTurn: string | null;
  /** Of a turn that failed. */
  run: Run | null;
  /** Whether it uses up a supervision that was for one completion. */
  counts: boolean;
  /** What the worker itself said of this turn. */
  report?: Said;
};

/** Stored roles count even while the project is archived. */
function projectLedBy(draft: Draft, session: Session | undefined): Project | undefined {
  const id = session?.assignment.projectId;
  const project = id ? draft.next.projects.get(id) : undefined;
  return project?.team && session && rolesStoredFor(project, session.id).some(role => isLead(project, role))
    ? project : undefined;
}

export function leadTrouble(project: string): Listener {
  return { derived: true, id: "lead-trouble." + project, target: { orchestratorOf: project } };
}

type Listener = Pick<Supervision, "id" | "target" | "delivery" | "once"> & { derived?: true };

/** A failure and its explanation have the same audience, including the current orchestrator of a lead. */
export function listeners(draft: Draft, worker: Session, heard: Pick<Heard, "kind" | "report">): Listener[] {
  const { kind } = heard;
  const project = projectLedBy(draft, worker);
  const interested: Listener[] = [...draft.next.supervisions.values()]
    .filter(({ worker: id, on }) => id === worker.id && (isTrouble(heard.report) || (on ?? [kind]).includes(kind)));
  // This follows the lead, even after unsupervise. It never becomes a subscription.
  if (project && (kind === "blocked" || kind === "failed") && storedFor(project, ORCHESTRATOR) !== worker.id) {
    interested.push(leadTrouble(project.id));
  }
  return interested;
}

/** Store one event's signal for everyone who asked for it. Nobody can ask not to hear of trouble. */
export function signal(draft: Draft, worker: Session, heard: Heard): void {
  const interested = listeners(draft, worker, heard);
  store(draft, worker, heard, interested);
}

/** Once per reader, for the role if there is a choice. */
export function store(draft: Draft, worker: Session, heard: Heard, interested: readonly Listener[]): void {
  const { eventId, kind, detail, record, plainTurn, run, counts, report } = heard;
  const about = aboutOf(worker);
  const readers = new Set<string>();
  const roleFirst = [...interested].sort((a, b) => Number("session" in a.target) - Number("session" in b.target));
  for (const { id, target, delivery, once, derived } of roleFirst) {
    // An old local default must not revive a muted subscription, even for a late failure explanation.
    if ("orchestratorOf" in target && !derived && target.orchestratorOf === worker.assignment.projectId
      && (leadTarget(draft.next, worker) || projectLedBy(draft, worker))) continue;
    if ("session" in target && target.session === worker.id) continue;
    if ("leadOf" in target) {
      const project = draft.next.projects.get(target.leadOf);
      if (!project || worker.assignment.projectId !== project.id || !isLead(project, target.lead)
        || storedFor(project, target.lead) === worker.id) continue;
    }
    const reader = recipient(draft.next, target);
    const base = { type: "signal" as const, worker: worker.id, eventId, about };
    const mail: Mail = {
      delivery: delivery ?? "followUp",
      message: `${eventId}.${id}`,
      target,
      text: format(kind, about, worker.id, detail),
      createdAt: draft.now,
      source: kind === "blocked" ? { ...base, kind, record } : kind === "silent" ? { ...base, kind } : { ...base, kind, supervision: id, lines: [{ eventId, detail, plainTurn, ...(report && { report }) }], ...(run && { run }) },
    };
    // One stored signal answers all of its reader's supervisions. One nobody got uses up none.
    if (!(reader !== null && readers.has(reader)) && !place(draft, mail, true)) continue;
    if (reader !== null) readers.add(reader);
    if (once && counts) draft.next.supervisions = without(draft.next.supervisions, id);
  }
}

// ─── The end of a session ────────────────────────────────────────────────────

/** Combine the two subscriptions only for teams. A once-only block never expires on a completion. */
function inherit(draft: Draft, worker: string, role: Target, options: MonitorOptions): void {
  const current = [...draft.next.supervisions.values()].find(link => link.worker === worker && sameTarget(link.target, role));
  if (!current) {
    supervise(draft, worker, role, options);
    return;
  }
  if ("orchestratorOf" in role && !draft.next.projects.get(role.orchestratorOf)?.team) return;
  const on = current.on && options.on && [...new Set([...current.on, ...options.on])];
  const once = current.once && options.once
    && (current.on?.includes("completed") ?? true) === (options.on?.includes("completed") ?? true);
  supervise(draft, worker, role, {
    ...(on && { on }), ...(once && { once }), ...(current.delivery && { delivery: current.delivery }),
  });
}

/** Its signals are stored before this. Final: nothing opens the session again. */
export function end(draft: Draft, id: string, ended: Extract<Lifecycle, { type: "ended" }>): void {
  const session = draft.next.sessions.get(id);
  if (!session) return;
  finish(draft, id, null, "unknown");
  endRuns(draft, id);
  draft.next.unplaced = new Map([...draft.next.unplaced].filter(([, o]) => o.key.session !== id));
  draft.next.origins = new Map([...draft.next.origins].filter(([, o]) => o.key.session !== id));
  const project = session.assignment.projectId;
  draft.session(id, {
    ended, ready: false, activeTurn: null, awaitingSubagents: new Map(), blocks: new Map(),
  });
  forgetComposer(draft, id);

  silence.ended(draft, id);
  unsupervise(draft, other => other.worker === id);
  const home = (worker: string) => leadTarget(draft.next, draft.next.sessions.get(worker))
    ?? (project ? { orchestratorOf: project } : null);
  // The role has not been told of a silence that this session was told of.
  for (const { id: supervision, target, worker, toldSilence: _told, ...options } of draft.next.supervisions.values()) {
    if (!("session" in target) || target.session !== id) continue;
    const role = home(worker);
    const held = projectLedBy(draft, draft.next.sessions.get(worker));
    if (!role && !held) continue;
    draft.next.supervisions = without(draft.next.supervisions, supervision);
    if (role && !held) inherit(draft, worker, role, options);
  }

  const found = project === null ? undefined : draft.next.projects.get(project);
  // Also a role that is suspended, or it would stay with a session that never comes back.
  const roles = rolesStoredFor(found, id);
  if (found && roles.length > 0) {
    setProject(draft, { ...lost(found, id), ...(roles.includes(ORCHESTRATOR) && { vacancyReason: ended.reason }) });
    draft.next.revision += 1;
  }
  releaseMisdirected(draft);

  // Prompts for this session alone have nobody else to go to. One with an attempt may have been read.
  const attempted = new Map(draft.next.inFlight.filter(({ key }) => key.session === id)
    .map(({ key }) => [key.message, key]));
  const own = [
    ...draft.next.mailbox,
    ...draft.next.inFlight.flatMap(({ mail }) => promptOf(mail) ?? []).filter(({ delivery }) => delivery === "turn"),
  ].filter(({ target }) => "session" in target && target.session === id);
  for (const mail of own) {
    const key = attempted.get(mail.message);
    forget(draft, mail.message);
    draft.submission(mail, key
      ? { status: "unconfirmed", key } : { status: "cancelled" });
    const target = mail.source.type === "signal" ? home(mail.source.worker) : null;
    if (mail.source.type === "signal" && mail.source.kind === "silent") {
      // As with the supervision above, a lead already reports its own trouble.
      // Only the named copy goes away, even if the role has since changed hands.
      const worker = mail.source.worker;
      if (projectLedBy(draft, draft.next.sessions.get(worker))) continue;
      if (target && recipient(draft.next, target) !== worker) silence.inherited(draft, worker, target);
    }
    place(draft, target ? { ...mail, target } : mail);
  }
  // onod answers nothing more for these attempts. The role's mail waits for its next holder.
  draft.next.inFlight = draft.next.inFlight.filter(({ key }) => key.session !== id);
}
