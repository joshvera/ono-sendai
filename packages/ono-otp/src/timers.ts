// Messages to a project's orchestrator or a named lead that are due later (RFD 0005, section 2). A timer belongs to the role: whoever
// holds it when the message can be delivered gets it.
import type { Commands, Project, ProjectSnapshot, State } from "./contract";
import { invalid, nameKey, notFound, without, type Draft, type Queued, type Refusal, type Sent } from "#otp/draft";
import { isLead } from "#otp/holders";
import { forget, place } from "#otp/mailbox";
import { inline } from "#otp/signals";

type Args<K extends keyof Commands> = Commands[K]["args"];
type Timer = State["timers"] extends ReadonlyMap<string, infer T> ? T : never;
type Listed = ProjectSnapshot["timers"][number];
type Known = Listed & { id: string };

const MINUTE = 60_000;
/** In a project, running or waiting. A vacant role would collect them without end. */
const LIMIT = 20;

function origin(lead?: string) {
  return lead === undefined ? {} : { lead };
}

function validLead(project: Project, lead?: string): boolean {
  return lead === undefined || (typeof lead === "string" && isLead(project, lead));
}

// The separator cannot occur in a role name.
const keyOf = (name: string, lead?: string) => (lead ?? "") + ":" + nameKey(name);

/** Count a message once, even if several readers may have it and it is also queued. */
function known(state: Pick<State, "timers" | "mailbox" | "inFlight" | "unresolved">, project: string): readonly Known[] {
  const messages = new Map<string, Known>();
  for (const { id, name, note, dueAt, lead, projectId } of state.timers.values()) {
    if (projectId === project) messages.set(id, { id, name, note, dueAt, ...origin(lead), state: "running" });
  }
  function include({ message: id, source, target }: Queued | Sent, status: "waiting" | "unconfirmed") {
    if (source.type !== "timer" || source.projectId !== project) return;
    const { name, note, dueAt } = source;
    const lead = "leadOf" in target && target.leadOf === project ? target.lead : undefined;
    messages.set(id, { id, name, note, dueAt, ...origin(lead), state: status });
  }
  for (const mail of state.mailbox) include(mail, "waiting");
  for (const { mail } of [...state.inFlight, ...state.unresolved]) include(mail, "unconfirmed");
  return [...messages.values()];
}

const RANK: Record<Listed["state"], number> = { running: 0, waiting: 1, unconfirmed: 2 };

/** One for each name. An old message that somebody may have does not hide the timer that was set since. */
export function timersOf(state: Parameters<typeof known>[0], project: string): readonly Listed[] {
  const byName = new Map<string, Known>();
  for (const timer of [...known(state, project)].sort((a, b) => RANK[a.state] - RANK[b.state])) {
    const key = keyOf(timer.name, timer.lead);
    if (!byName.has(key)) byName.set(key, timer);
  }
  return [...byName.values()].sort((a, b) => a.dueAt - b.dueAt)
    .map(({ id: _id, ...timer }) => timer);
}

/** Takes back what nobody can have seen. A message with an attempt stays, since its reader may have it. */
function withdraw(draft: Draft, project: string, name: string, lead?: string): boolean {
  const key = keyOf(name, lead);
  const gone = known(draft.next, project).filter(timer => timer.state !== "unconfirmed" && keyOf(timer.name, timer.lead) === key);
  for (const { id, state } of gone) {
    if (state === "running") draft.next.timers = without(draft.next.timers, id);
    else forget(draft, id);
  }
  return gone.length > 0;
}

/** It is in the first line of the message. */
function checkName(name: string): Refusal {
  if (!name) return invalid("name", "A timer needs a name.");
  if ([...name].length > 64) return invalid("name", "At most 64 characters.");
  return /[\p{Cc}\p{Zl}\p{Zp}]/u.test(name) ? invalid("name", "Expected one line without control characters.") : undefined;
}

export function set(draft: Draft, args: Args<"projects_timer_set">): Refusal {
  const { projectId, minutes, note, lead } = args;
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (project.archived) return { code: "archived" };
  if (!validLead(project, lead)) return invalid("lead", "Expected a lead of this project.");
  const name = args.name.trim();
  const refusal = checkName(name);
  if (refusal) return refusal;
  const replaced = withdraw(draft, projectId, name, lead);
  // A released attempt may have put the project over the limit. Refusal discards the draft.
  if (known(draft.next, projectId).filter(({ state }) => state !== "unconfirmed").length >= LIMIT) {
    return { code: "too_many_timers", limit: LIMIT };
  }
  const timer = { name, note, ...origin(lead), dueAt: draft.now + minutes * MINUTE };
  const id = draft.id("timer");
  draft.next.timers = new Map(draft.next.timers).set(id, { ...timer, id, projectId, setAt: draft.now });
  draft.response = { timer, replaced };
  return undefined;
}

export function cancel(draft: Draft, { projectId, name, lead }: Args<"projects_timer_cancel">): Refusal {
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (!validLead(project, lead)) return invalid("lead", "Expected a lead of this project.");
  const trimmed = name.trim();
  const isRemoved = withdraw(draft, projectId, trimmed, lead);
  // What is left under this name has an attempt.
  const isLeft = known(draft.next, projectId).some(timer => keyOf(timer.name, timer.lead) === keyOf(trimmed, lead));
  draft.response = { status: isLeft ? "unconfirmed" : isRemoved ? "cancelled" : "not_found" };
  return undefined;
}

/** Goes further than a cancel, as it promises nobody that a message was not read. What a person decides about stays. */
export function archive(draft: Draft, project: string): void {
  draft.next.timers = new Map([...draft.next.timers].filter(([, { projectId }]) => projectId !== project));
  // Another holder's send can outlive the mailbox copy while a decision is pending.
  for (const { message, source } of [...draft.next.mailbox, ...draft.next.inFlight.map(({ mail }) => mail)]) {
    if (source.type === "timer" && source.projectId === project) forget(draft, message);
  }
}

const ago = (minutes: number) => `${minutes} minute${minutes === 1 ? "" : "s"}`;

/** On an alarm. In one commit a timer goes and its message comes, also if the mailbox is full. */
export function fire(draft: Draft): void {
  const due = [...draft.next.timers.values()].filter(({ dueAt }) => dueAt <= draft.now).sort((a, b) => a.dueAt - b.dueAt);
  for (const timer of due) {
    draft.next.timers = without(draft.next.timers, timer.id);
    place(draft, {
      delivery: "followUp", message: timer.id, createdAt: draft.now,
      target: timer.lead === undefined ? { orchestratorOf: timer.projectId } : { leadOf: timer.projectId, lead: timer.lead },
      text: textOf(timer, draft.next.projects.get(timer.projectId)?.name ?? timer.projectId),
      source: { type: "timer", projectId: timer.projectId, name: timer.name, note: timer.note, dueAt: timer.dueAt },
    });
  }
}

/** With the date, since it can wait for days until somebody holds the role. */
function textOf({ name, note, setAt, dueAt, lead }: Timer, project: string): string {
  const role = lead === undefined ? "the orchestrator" : "lead " + lead;
  const at = new Date(dueAt).toISOString();
  return `[Timer: ${name}] Due ${at.slice(0, 10)} ${at.slice(11, 16)} UTC, set ${ago((dueAt - setAt) / MINUTE)} before, for ${role} of ${inline(project)}.\n${note}`;
}
