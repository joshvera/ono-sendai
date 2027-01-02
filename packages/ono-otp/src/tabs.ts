// The tabs of a worker, one after the other (RFD 0014, section 1). onod has a session for each, and knows nothing of workers.
// In ono-otp everything is keyed by the worker, so names are translated where a host speaks and where it is spoken to.
//
// The worker's ID is also the name of its first tab. So a name does not say which of the two it is: that depends on who says it.
import type { ContractError, Effect, HostCommand, Input, Placement, Session, State } from "./contract";
import { fitsShared } from "#otp/assignment";
import { preview } from "#otp/records";
import { without, type Draft } from "#otp/draft";

type Sessions = Pick<State, "sessions">;
type Named = { session: string };
type Keyed = { key: Named };

/** Oldest first. */
export const tabsOf = ({ id, tabs }: Pick<Session, "id" | "tabs">): readonly string[] => tabs ?? [id];

/** The current one, also of a worker that has ended. */
export const tabOf = ({ id, tabs }: Pick<Session, "id" | "tabs">): string => tabs?.at(-1) ?? id;

/** The worker that has or had this tab. */
export const ownerOf = ({ sessions }: Sessions, tab: string): Session | undefined =>
  sessions.get(tab) ?? [...sessions.values()].find(({ tabs }) => tabs?.includes(tab));

/** Follow old rows too. A predecessor there can be named by a tab, or have been erased. */
export function rootOf(state: Sessions, id: string): string {
  let current = state.sessions.get(id);
  const seen = new Set<string>();
  while (current && current.resumedFrom !== null && !seen.has(current.id)) {
    if (current.resumeRoot !== undefined) return current.resumeRoot;
    seen.add(current.id);
    const parent = ownerOf(state, current.resumedFrom);
    if (!parent) return current.resumedFrom;
    current = parent;
  }
  return current?.id ?? id;
}

/** A worker owns the conversation even between tabs. Branches from an earlier worker share that ownership check. */
export function conversationOwner(state: Sessions, id: string, except?: string): Session | undefined {
  const root = rootOf(state, id);
  for (const worker of state.sessions.values()) {
    if (worker.ended || worker.id === except) continue;
    if (worker.resumedFrom === id || rootOf(state, worker.id) === root) return worker;
  }
}

/** The worker whose current tab this is. An older one is nobody's. */
export function workerOf(state: Sessions, tab: string): Session | undefined {
  const owner = ownerOf(state, tab);
  return owner && tabOf(owner) === tab ? owner : undefined;
}

/** What a host is told instead of a worker's ID. A name that no worker has is onod's own. */
export function tabFor({ sessions }: Sessions, worker: string): string {
  const session = sessions.get(worker);
  return session ? tabOf(session) : worker;
}

export const placementFor = (state: Sessions, placement: Placement | null): Placement | null =>
  placement?.splitWith === undefined ? placement : { splitWith: tabFor(state, placement.splitWith) };

/** Whose command it is, also if its tab is off the list by now. */
export const workerOfCommand = ({ worker, session }: Pick<HostCommand, "session"> & { worker?: string }): string => worker ?? session;

// ─── What a host says ────────────────────────────────────────────────────────

// The inbox transition resolves its current tab together with the host.
type Ordinary = Exclude<Input, { type: "inbox" | "record" }>;

/**
 * The input about the worker, or null if it is about an older tab. Only what nobody but a host says is translated. Commands
 * and a person's decisions name the worker, whoever they come from, and an answer to a command is found by its request.
 */
export function fromHost(state: State, input: Ordinary): Ordinary | null {
  const about = (tab: string): string | null => {
    const owner = ownerOf(state, tab);
    if (!owner) return tab;
    return tabOf(owner) === tab ? owner.id : null;
  };
  const named = <T extends Named>(value: T): T | null => {
    const session = about(value.session);
    return session === null ? null : { ...value, session };
  };
  const keyed = <T extends Keyed>(value: T): T | null => {
    const key = named(value.key);
    return key && { ...value, key };
  };
  const all = <T>(items: readonly T[], translate: (item: T) => T | null): T[] => items.flatMap(item => translate(item) ?? []);
  switch (input.type) {
    case "command":
    case "connection":
    case "settle":
    case "clear":
    case "restart":
    case "alarm":
    case "host_result": return input;
    case "event": {
      const event = named(input.event);
      return event && { ...input, event };
    }
    case "stop_result": {
      const stop = named(input.stop);
      return stop && { ...input, stop };
    }
    case "received":
    case "composer_refusal":
    case "renamed": return named(input);
    case "reply":
    case "unresolved":
    case "settled":
    case "cleared":
    case "clear_failed":
    case "taken":
    case "confirmed":
    case "turn_linked":
    case "tab_hold": return keyed(input);
    case "composer_refusals": return { ...input, sessions: all(input.sessions, about) };
    case "tab_holds": return { ...input, holds: all(input.holds, keyed) };
    case "found": return { ...input, agents: all(input.agents, named) };
    case "activity": return { ...input, sessions: all(input.sessions, named) };
  }
}

/** What an older tab says changes nothing, but onod repeats it or keeps it until it has this. It names the tab as onod did. */
export function answerToOlder(input: Input): readonly Effect[] {
  switch (input.type) {
    case "event": return [{ type: "ack_event", session: input.event.session, id: input.event.id }];
    case "unresolved": return [{ type: "ack_unresolved", key: input.key }];
    case "taken": return [{ type: "confirm", key: input.key }];
    case "reply": return input.result.type === "delivered" ? [{ type: "confirm", key: input.key }] : [];
    // The tab keeps the name that it got, and the worker keeps its own.
    case "renamed": return [{ type: "name", session: input.session, label: input.label, taken: input.count }];
    default: return [];
  }
}

/** Why the input was refused, with the tab that the host named and not its worker. */
export const refusalTo = (input: Input, error: ContractError): ContractError =>
  input.type === "event" && error.code === "sequence_gap" ? { ...error, session: input.event.session } : error;

// ─── What a host is told ─────────────────────────────────────────────────────

/** The effect with the current tab in place of the worker. A worker can be erased by now. */
export function toHost({ before, next }: Pick<Draft, "before" | "next">, effect: Effect): Effect {
  const session = (worker: string) => tabFor(next.sessions.has(worker) ? next : before, worker);
  const named = <T extends Named>(value: T): T => ({ ...value, session: session(value.session) });
  // This is about what the host has just said or was not told before, so about the tab that was the current one then.
  const heard = <T extends Named>(value: T): T => ({ ...value, session: tabFor(before, value.session) });
  switch (effect.type) {
    case "alarm":
    case "elicit":
    // It got its names when it was first sent.
    case "host_command": return effect;
    case "hello": return { ...effect, adopted: effect.adopted.map(named) };
    case "assign": {
      const summary = preview(next, effect.session);
      const { assignment } = effect;
      // Only decorate the outbound copy. Keep all project instructions intact.
      if (!summary) return named(effect);
      const name = assignment.projectName ?? "";
      const instructions = summary + assignment.instructions;
      if (!fitsShared({ name, instructions })) return named(effect);
      return named({ ...effect, assignment: { ...assignment, instructions } });
    }
    case "name": return named(effect);
    case "stop": return { ...effect, stop: named(effect.stop) };
    case "deliver": return { ...effect, delivery: named(effect.delivery) };
    case "settle": return { ...effect, settle: named(effect.settle) };
    case "clear": return { ...effect, clear: named(effect.clear) };
    case "ack_event": return heard(effect);
    case "ack_unresolved":
    case "confirm": return { ...effect, key: heard(effect.key) };
  }
}

// ─── A tab that is gone, and the next one ────────────────────────────────────

/** Whether anything that a host says of a tab's gate and composer can still be so. */
export const hasTab = ({ ended, compute }: Pick<Session, "ended" | "compute">): boolean => !ended && compute !== "parked";

/** What was in the way of a prompt there, and what was asked for to get it out of the way. */
export function forgetComposer({ next }: Pick<Draft, "next">, worker: string): void {
  const isOther = ({ session }: Named) => session !== worker;
  next.uncleared = next.uncleared.filter(({ key }) => isOther(key));
  next.stops = next.stops.filter(({ stop }) => isOther(stop));
  next.pendingClears = next.pendingClears.filter(isOther);
  next.refusals = without(next.refusals, worker);
  next.failedClears = without(next.failedClears, worker);
  next.clearSeqs = without(next.clearSeqs, worker);
}

/** The worker goes on in this tab. What belonged to the one before starts anew, first of all the numbers of its events. */
export function addTab(draft: Draft, worker: string, tab: string): void {
  const { next } = draft;
  const old = next.sessions.get(worker);
  if (!old) return;
  const {
    done: _done, opening: _opening, parkAt: _parkAt,
    lastTurn: _lastTurn, activeSince: _activeSince, silence: _silence, unexplained: _unexplained, ...kept
  } = old;
  next.sessions = new Map(next.sessions).set(worker, {
    ...kept, tabs: [...tabsOf(old), tab], sequence: 0, ready: false, activeTurn: null, awaitingSubagents: new Map(), blocks: new Map(),
    renamesTaken: 0,
  });
  const isOther = ({ session }: Named) => session !== worker;
  const others = <T extends Keyed>(entries: ReadonlyMap<string, T>) => new Map([...entries].filter(([, { key }]) => isOther(key)));
  forgetComposer(draft, worker);
  next.doubts = new Map([...next.doubts].filter(([, doubt]) => isOther(doubt)));
  next.pendingSettles = next.pendingSettles.filter(isOther);
  next.pendingConfirmations = next.pendingConfirmations.filter(isOther);
  // What a person had seen before they had it sent again is one of these numbers too.
  next.mailbox = next.mailbox.map(({ seen, ...mail }) => seen === undefined || seen.session === worker ? mail : { ...mail, seen });
  next.unplaced = others(next.unplaced);
  next.origins = others(next.origins);
  next.endedTurns = without(next.endedTurns, worker);
}

/** Its open has failed, so onod never had it and nothing can come from it. */
export function dropTab(draft: Draft, worker: string, tab: string): void {
  const session = draft.next.sessions.get(worker);
  if (session) draft.session(worker, { tabs: tabsOf(session).filter(other => other !== tab) });
}
