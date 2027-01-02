// RFD 0017 §§2, 9. The account's part of a write. The host has stored the
// entry and checked the caller. Only the digest and the references come here.
// These are internal operations, not a host protocol or an MCP schema.
import type { ContractError, Result, Session, State } from "./contract";
import { invalid, type Draft, type Refusal } from "#otp/draft";
import { holderOf, isDefined, isLead, readsAccountRoles, rolesOf, storedIn } from "#otp/holders";
import { workerOf } from "#otp/tabs";

import type { InboxAnswer, InboxTask, InboxQuery, InboxWrite as Write, InboxStatus } from "./generated/event";

type Address = { project: string; task: string; operation: string; digest: string };
export type Commit = Address & {
  write: Write;
  // Host comes from the connection. Tab, first and conversation are from
  // onod at call time. There is no caller-supplied stable session or name.
  host: string; tab: string; first: string; conversation: string;
};
export type Receipt = Address & { position: number };
export type Entry = Receipt & {
  write: Write;
  session: string; name: string; resumedFrom: string | null;
  first: string; conversation: string; role: string;
};
export type Hint = { project: string; role: string; digest: string };

type Status = InboxStatus;
type Question = { from: string; to: string };
export type Task = {
  offering: string; home: string; status: Status;
  head: string; offer: Entry; accepted: string | null;
  entries: ReadonlyMap<string, Entry>;
  questions: ReadonlyMap<string, Question>;
  deliveries: ReadonlyMap<string, string>;
};

export function waitsFor(task: Task): string | null {
  switch (task.status) {
    case "offered": case "accepted": return task.home;
    case "declined": case "returned": return task.offering;
    case "closed": return null;
  }
}

const moves = new Set<Write["kind"]>(["offer", "amend", "accept", "decline", "result"]);

class History implements Task {
  readonly offering: string;
  readonly home: string;
  status: Status = "offered";
  head: string;
  offer: Entry;
  accepted: string | null = null;
  readonly entries = new Map<string, Entry>();
  readonly questions = new Map<string, Question>();
  readonly deliveries = new Map<string, string>();

  constructor(first: Entry, home: string) {
    this.offering = first.role;
    this.home = home;
    this.offer = first;
    this.head = first.digest;
  }

  append(entry: Entry): void {
    const { write, digest } = entry;
    this.entries.set(digest, entry);
    if (moves.has(write.kind)) this.head = digest;
    if ("challenges" in write) {
      for (const id of write.challenges) this.questions.delete(id);
    }
    switch (write.kind) {
      case "offer": break;
      case "amend":
        this.offer = entry;
        if (this.status !== "accepted") {
          this.status = "offered";
          this.accepted = null;
        }
        break;
      case "accept":
        this.status = "accepted";
        this.accepted = this.offer.digest;
        break;
      case "decline": this.status = "declined"; break;
      case "result": this.status = "returned"; break;
      case "close":
        this.status = "closed";
        this.deliveries.clear();
        break;
      case "challenge": {
        const target = this.entries.get(write.target);
        if (target) this.questions.set(digest, { from: entry.role, to: target.role });
        break;
      }
      case "answer": break;
      case "deliver":
        if (write.previous !== undefined) this.deliveries.delete(write.previous);
        this.deliveries.set(digest, entry.session);
        break;
      case "decide":
        for (const { delivery } of write.deliveries) this.deliveries.delete(delivery);
        break;
    }
  }
}

// A row per operation, in commit order. No task-sized SQLite value, and
// there is no second copy of the head to keep in sync with the history.
export function tasks(state: State, project: string, only?: string): ReadonlyMap<string, Task> {
  const books = new Map<string, History>();
  for (const entry of state.inbox.values()) {
    if (entry.project !== project || (only !== undefined && entry.task !== only)) continue;
    if (entry.write.kind === "offer") books.set(entry.task, new History(entry, entry.write.home));
    books.get(entry.task)?.append(entry);
  }
  return books;
}

export function needsRole(state: State, project: string, role: string): string[] {
  const names: string[] = [];
  for (const [name, book] of tasks(state, project)) {
    if (book.status === "closed") continue;
    if (book.offering === role || book.home === role ||
        [...book.questions.values()].some(q => q.from === role || q.to === role)) names.push(name);
  }
  return names;
}

function allowed(status: Status, kind: Write["kind"]): boolean {
  if (status === "closed") return false;
  switch (kind) {
    case "offer": return false;
    case "accept": return status === "offered" || status === "accepted";
    case "decline": return status === "offered" || status === "declined";
    case "result": return status === "accepted" || status === "returned";
    case "close": return status !== "accepted";
    default: return true;
  }
}

function roleFor(write: Write, book: Task | undefined): string | undefined {
  switch (write.kind) {
    case "offer": case "challenge": return write.as;
    case "close": case "amend": return book?.offering;
    case "answer": return book?.questions.get(write.challenges[0] ?? "")?.to;
    default: return book?.home;
  }
}

function distinct(names: readonly string[]): boolean {
  return new Set(names).size === names.length;
}

function references(book: Task, write: Write, role: string, session: string): Refusal {
  if (write.kind === "challenge") {
    const target = book.entries.get(write.target);
    if (!target || !moves.has(target.write.kind) || target.role === role)
      return invalid("target", "Challenge an offer, acceptance, decline or result of another role on this task.");
  }
  if ("challenges" in write) {
    if (!distinct(write.challenges)) return invalid("challenges", "Name each challenge once.");
    for (const id of write.challenges) {
      const question = book.questions.get(id);
      if (!question || (write.kind !== "close" && question.to !== role))
        return invalid("challenges", `Challenge ${id} is not open for this role.`);
    }
    if (write.kind === "close" && write.challenges.length !== book.questions.size)
      return invalid("challenges", `Name every open challenge: ${[...book.questions.keys()].join(", ")}.`);
  }
  if (write.kind === "deliver") {
    const offer = book.entries.get(write.offer);
    if (!offer || (offer.write.kind !== "offer" && offer.write.kind !== "amend"))
      return invalid("offer", "Name an offer of this task.");
    if (write.previous !== undefined && book.deliveries.get(write.previous) !== session)
      return invalid("previous", "Only this session's open delivery can be corrected.");
    const own = [...book.entries.values()].filter(e => e.write.kind === "deliver" && e.session === session);
    if (own.length >= 10) return invalid("task", "This session has delivered ten times for this task.");
  }
  if ("deliveries" in write) {
    const ids = write.kind === "decide" ? write.deliveries.map(d => d.delivery) : write.deliveries;
    if (!distinct(ids) || ids.some(id => !book.deliveries.has(id)))
      return invalid("deliveries", "Name open deliveries of this task, each once.");
    if (write.kind !== "decide" && ids.length !== book.deliveries.size)
      return invalid("deliveries", `Name every open delivery: ${[...book.deliveries.keys()].join(", ")}.`);
  }
}

function objection(book: Task, call: Commit, session: Session, role: string): Refusal {
  const { write } = call;
  if (!allowed(book.status, write.kind)) return invalid("task", `Cannot ${write.kind} a task that is ${book.status}.`);
  if ("head" in write && write.head !== book.head) return invalid("head", `The head is now ${book.head}.`);
  if (write.kind === "accept" || write.kind === "decline") {
    const { offer } = book;
    if (offer.session === session.id || offer.first === call.first || offer.conversation === call.conversation)
      return invalid("task", "This is your own offer. Another holder must take one of the roles, or withdraw the offer.");
  }
  if (write.kind === "result" && write.offer !== book.accepted)
    return invalid("offer", "Name the offer that is accepted now.");
  return references(book, write, role, session.id);
}

// In particular, one call cannot settle both kinds, even for a holder
// of both roles. Reject extra fields rather than persisting any text.
const fields: Record<Write["kind"], readonly string[]> = {
  offer: ["as", "home"], amend: ["head", "challenges"], accept: ["head", "challenges"],
  decline: ["head", "challenges"], result: ["head", "offer", "challenges", "deliveries"],
  close: ["head", "challenges", "deliveries"], challenge: ["as", "target"],
  answer: ["challenges"], decide: ["deliveries"], deliver: ["offer", "previous"],
};

function wellFormed(write: Write): boolean {
  if (!Object.hasOwn(fields, write.kind)) return false;
  const names = fields[write.kind];
  if (!Object.keys(write).every(k => k === "kind" || names.includes(k))) return false;
  if (!names.every(k => k === "previous" || Object.hasOwn(write, k))) return false;
  if (write.kind === "answer") return write.challenges.length > 0;
  if (write.kind === "decide") return write.deliveries.length > 0 && write.deliveries.every(d =>
    Object.keys(d).length === 2 && (d.verdict === "taken" || d.verdict === "sent_back"));
  return true;
}

function concerned(write: Write, book: Task | undefined, role: string): Set<string> {
  const roles = new Set<string>();
  if (write.kind === "offer") roles.add(write.home);
  if (book) {
    if (write.kind === "amend" || write.kind === "deliver") roles.add(book.home);
    if (write.kind === "decline" || write.kind === "result") roles.add(book.offering);
    if (write.kind === "challenge") {
      const target = book.entries.get(write.target);
      if (target) roles.add(target.role);
    }
    if ("challenges" in write) {
      for (const id of write.challenges) {
        const question = book.questions.get(id);
        if (question) roles.add(question.from);
      }
    }
  }
  roles.delete(role);
  return roles;
}

type Committed = Result<{ state: State; effects: []; response: { receipt: Receipt } }>;
const refuse = (error: ContractError): Committed => ({ ok: false, error });

function receipt(state: State, { project, task, operation, digest, position }: Receipt): Committed {
  return { ok: true, value: { state, effects: [], response: { receipt: { project, task, operation, digest, position } } } };
}

/** One atomic account transition. No dispatch, alarm or revision on a retry. */
export function commit(state: State, call: Commit): Committed {
  const { project, task, operation, digest, write, first, conversation } = call;
  const session = workerOf(state, call.tab);
  if (!session || session.host !== call.host || session.adoption === "pending") return refuse({ code: "forbidden" });
  if (session.ended) return refuse({ code: "session_ended", session: session.id });

  const key = JSON.stringify([project, task, operation]);
  const saved = state.inbox.get(key);
  if (saved) {
    if (saved.session !== session.id || saved.digest !== digest) return refuse({ code: "idempotencyConflict" });
    return receipt(state, saved);
  }

  const owner = state.projects.get(project);
  if (!owner || session.assignment.projectId !== project) return refuse({ code: "not_a_member" });
  if (owner.archived || session.archived) return refuse({ code: "archived" });
  if (!first || !conversation || !wellFormed(write)) return refuse(invalid("write", "Incomplete or mixed inbox request."));
  const book = tasks(state, project, task).get(task);
  const wanted = roleFor(write, book);
  const held = wanted !== undefined && holderOf(state, project, wanted) === session.id;
  if (write.kind !== "deliver" && !held) return refuse({ code: "forbidden" });
  // A delivery speaks for its session. Prefer home when held (no self
  // hint), otherwise record its first held role, or worker if unassigned.
  const role = held ? wanted : rolesOf(state, session)[0] ?? "worker";
  if (write.kind === "offer") {
    const addresses = readsAccountRoles(state, owner) ? storedIn(owner) : undefined;
    // A team can receive work before the first holder of a configured inbox.
    const configured = owner.team && (isDefined(owner, write.home) || (isLead(owner, write.home) && state.roles?.has(write.home)));
    const missing = addresses
      ? !configured && !addresses.held.has(write.home) && !addresses.last.has(write.home)
      : !isDefined(owner, write.home);
    if (missing || write.home === role)
      return refuse(invalid("home", "Offer to another named role of this project."));
    if (book) return refuse({ code: "already_exists" });
  } else {
    if (!book) return refuse(invalid("task", "There is no such task."));
    const error = objection(book, call, session, role);
    if (error) return refuse(error);
  }

  const entry: Entry = {
    project, task, operation, digest, write: structuredClone(write), position: (book?.entries.size ?? 0) + 1,
    session: session.id, name: session.name, resumedFrom: session.resumedFrom, first, conversation, role,
  };
  const inbox = new Map(state.inbox).set(key, entry);
  const inboxHints = new Map(state.inboxHints);
  for (const target of concerned(write, book, role)) {
    inboxHints.set(JSON.stringify([project, target]), { project, role: target, digest });
  }
  return receipt({ ...state, inbox, inboxHints }, entry);
}

// Reads use the same snapshot for membership, order and outstanding work.
type Reading = Extract<InboxQuery, { kind: "list" | "entry" | "task" }>;

export function visible(book: Task, role: string): boolean {
  if (book.status === "closed") {
    return book.home === role || [...book.entries.values()].some(e => e.role === role);
  }
  if (waitsFor(book) === role || book.offering === role) return true;
  if (book.home === role && book.deliveries.size > 0) return true;
  // Include what this role asked, even after it was answered.
  return [...book.questions.values()].some(q => q.to === role)
    || [...book.entries.values()].some(e => e.write.kind === "challenge" && e.role === role);
}

function view(task: string, book: Task, only?: string): InboxTask {
  const { home, offering, status, head, accepted } = book;
  return {
    task, home, offering, status, head, accepted, waiting_for: waitsFor(book), offer: book.offer.digest,
    questions: [...book.questions].map(([digest, q]) => ({ digest, ...q })),
    deliveries: [...book.deliveries.keys()],
    entries: [...book.entries.values()].filter(e => only === undefined || e.digest === only)
      .map(({ digest, position, operation, session, name, resumedFrom, role, write }) =>
        ({ digest, position, operation, session, name, resumed_from: resumedFrom, role, write })),
  };
}

export function read(state: State, host: string, tab: string, project: string, query: Reading): InboxAnswer {
  const session = workerOf(state, tab);
  if (!session || session.host !== host || session.ended || session.archived || session.adoption === "pending"
      || session.assignment.projectId !== project || !state.projects.has(project)) {
    return { kind: "refused", reason: "This tab is no longer in this project." };
  }
  const books = tasks(state, project, query.kind === "task" ? query.task : undefined);
  const found: InboxTask[] = [];
  if (query.kind === "list") {
    for (const [name, book] of books) {
      if (book.status !== "closed" && visible(book, query.role)) found.push(view(name, book));
    }
    // Creation order and even the task's head say nothing about when it closed.
    const closed = [...state.inbox.values()].filter(e => e.project === project && e.write.kind === "close");
    let left = 10;
    for (const e of closed.reverse()) {
      const book = books.get(e.task);
      if (book && visible(book, query.role)) {
        found.push(view(e.task, book));
        if (--left === 0) break;
      }
    }
  } else {
    for (const [name, book] of books) {
      if (query.kind === "task") found.push(view(name, book));
      else if (book.entries.has(query.digest)) found.push(view(name, book, query.digest));
    }
  }
  return { kind: "snapshot", tasks: found };
}

/**
 * Give each available reader one nudge, after ordinary mail. No reservation
 * and no in-flight letter: even a lost send can't block that reader. The
 * regular late-attempt paths confirm a taken paste or release an abandoned
 * one without asking a person. A later read never consults these notes.
 */
export function hint(draft: Draft): void {
  if (!draft.next.inboxHints.size) return;
  const sent = new Set<string>();
  const notes = new Map(draft.next.inboxHints);
  for (const [key, note] of notes) {
    const id = holderOf(draft.next, note.project, note.role);
    if (!id || !draft.online(id) || !draft.knows(id, "inbox")) continue;
    if (draft.next.sessions.get(id)?.compute || !draft.next.sessions.get(id)?.ready || draft.next.inFlight.some(p => p.key.session === id)) continue;
    notes.delete(key);
    if (sent.has(id)) continue;
    sent.add(id);
    draft.send(id, { type: "deliver", delivery: {
      message: draft.id("wake"), session: id, attempt: draft.id("attempt"),
      text: "Your inbox changed. Read ono_handoff.inbox for each role you hold.",
    } });
  }
  if (sent.size) draft.next.inboxHints = notes;
}
