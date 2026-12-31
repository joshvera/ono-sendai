// RFD 0016 §9. One account row per task. A record, even its list of
// starts, stays on the host. The inbox check belongs inside this transition.
import type { InboxAnswer, InboxQuery, RecordHead, Session, State, Transition } from "./contract";
import { holderOf, rolesOf } from "#otp/holders";
import { tasks, visible, waitsFor } from "#otp/inbox";
import { workerOf } from "#otp/tabs";

type Address = { host: string; tab: string; project: string };
export type RecordCommit = Address & Extract<InboxQuery, { kind: "record" }>;
export type SavedHead = { project: string; head: RecordHead };

function member(state: State, { host, tab, project }: Address): Session | undefined {
  const who = workerOf(state, tab);
  const own = state.projects.get(project);
  if (!who || who.host !== host || who.ended || who.archived || who.adoption === "pending"
    || !own || own.archived || who.assignment.projectId !== project) return;
  return who;
}

const key = (project: string, task: string) => JSON.stringify([project, task]);

export function heads(state: State, address: Address, task: string | null): InboxAnswer {
  const who = member(state, address);
  if (!who) return { kind: "refused", reason: "This tab is no longer in this project." };
  const heads: RecordHead[] = [];
  if (task !== null) {
    const saved = state.recordHeads.get(key(address.project, task));
    if (saved) heads.push(saved.head);
  } else {
    for (const saved of state.recordHeads.values()) {
      if (saved.project === address.project) heads.push(saved.head);
    }
  }
  return { kind: "heads", session: who.id, heads };
}

export function publish(state: State, call: RecordCommit): ReturnType<Transition> {
  const { project, head, previous, offer, ordinary } = call;
  const { task, request, owner } = head;
  const where = key(project, task);
  const reply = (recordAnswer: InboxAnswer, next = state): ReturnType<Transition> =>
    ({ ok: true, value: { state: next, effects: [], response: { recordAnswer } } });
  const refuse = (reason: string) => reply({ kind: "refused", reason: reason + " Refused for now. An earlier copy may still commit." });
  const who = member(state, call);
  if (!who || who.id !== call.session) return refuse("This tab changed sessions or projects.");
  const old = state.recordHeads.get(where)?.head;
  const written: InboxAnswer = { kind: "recorded", request };
  if (old?.operation === head.operation) {
    if (old.request !== request) return refuse("Operation already used.");
    return reply(written);
  }
  if ((old?.record ?? null) !== previous || (old?.revision ?? 0) + 1 !== head.revision)
    return reply({ kind: "changed" });
  if (old && old.owner !== owner) return refuse("The record owner cannot change.");
  if (holderOf(state, project, owner) !== who.id) return refuse("You do not hold the record owner's role.");
  if (ordinary) {
    const book = tasks(state, project, task).get(task);
    if (book && (book.status === "closed" || !book.accepted || book.accepted !== offer))
      return refuse(book.status === "closed" ? "Task closed." : "Currently accepted offer: " + (book.accepted ?? "none") + ".");
    if (!book && offer !== null) return refuse("No inbox task or accepted offer.");
  }
  const recordHeads = new Map(state.recordHeads).set(where, { project, head });
  return reply(written, { ...state, recordHeads });
}

// Only task IDs, never private content. The account cannot adjudicate
// completion. A record here may already be over according to the project.
export function preview(state: State, id: string): string {
  const session = state.sessions.get(id);
  const project = session?.assignment.projectId;
  if (!project || !session) return "";
  const features = state.hosts.get(session.host)?.features;
  if (!features?.includes("inbox") || !features.includes("records")) return "";
  const roles = rolesOf(state, session);
  if (!roles.length) return "";
  const names = new Set<string>();
  let due = 0;
  let records = 0;
  for (const [task, book] of tasks(state, project)) {
    if (book.status === "closed" || !roles.some(role => visible(book, role))) continue;
    const waiting = waitsFor(book);
    if (waiting && roles.includes(waiting)) due += 1;
    for (const question of book.questions.values()) if (roles.includes(question.to)) due += 1;
    names.add(task);
  }
  for (const saved of state.recordHeads.values()) {
    if (saved.project !== project || !roles.includes(saved.head.owner)) continue;
    names.add(saved.head.task);
    records += 1;
  }
  if (!names.size) return "";
  const list = (values: readonly string[]) => values.slice(0, 6).join(", ") + (values.length > 6 ? ", …" : "");
  return `Waiting in the inbox: ${due}. Tasks with a record: ${records}. Check ${list([...names])}. `
    + `Read ono_handoff.inbox for each role (${list(roles)}) and ono_handoff.pending before acting.\n`;
}
