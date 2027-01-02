import * as parking from "#otp/parking";
import type {
  ActiveHold, Clear, Command, DeliveryResult, FoundAgent, Host, HostCommand, HostReport, Input, OwnFeature, Session, Settle, State, Stop, Unresolved,
} from "./contract";
import { notFound, sameKey, without, type Draft, type Refusal } from "#otp/draft";
import { givenBack, rolesStoredFor, stripped } from "#otp/holders";
import { names, replaceHostHolds, type Named } from "#otp/holds";
import { readRename } from "#otp/label";
import { abandoned, busy, dormant, forget, forgetAsked, isCurrent, receive, resolve, taken } from "#otp/mailbox";
import { linkedOutcome } from "#otp/outcomes";
import { end, setProject, tell } from "#otp/roles";
import { settleDoubt } from "#otp/runs";
import * as silence from "#otp/silence";
import * as stuck from "#otp/stuck";
import { dropTab, hasTab, tabOf, workerOfCommand } from "#otp/tabs";
import * as waiting from "#otp/waiting";

// ─── Answers to deliveries ───────────────────────────────────────────────────

export function reply(draft: Draft, key: Unresolved, result: DeliveryResult): Refusal {
  switch (result.type) {
    case "delivered":
      taken(draft, key, null);
      return undefined;
    case "session_ended": {
      // Never typed. Queued mail waits for the ended event to say where it goes.
      draft.session(key.session, { ready: false });
      const pending = draft.next.inFlight.find(other => sameKey(other.key, key));
      draft.next.inFlight = draft.next.inFlight.filter(other => other !== pending);
      if (pending?.mail.delivery === "turn") {
        draft.submission(pending.mail, { status: "cancelled" });
      }
      return undefined;
    }
    case "busy": {
      draft.session(key.session, { ready: false });
      const { state } = result;
      if (state === "unconfirmed") {
        abandoned(draft, key);
        return undefined;
      }
      // Busy(typing) does not say whose attempt it is, so it never refuses a turn.
      const pending = busy(draft, key, state === "typing");
      if (pending?.mail.delivery === "turn" && state !== "typing") {
        forget(draft, key.message);
        draft.submission(pending.mail, { status: "busy", state });
      }
      // There was nothing to stop when it was sent, and the turn goes on. One that has begun since is not meant,
      // nor is that of an orchestrator whose successor gets the message.
      const isMeant = pending?.mail.delivery === "interrupt" && isCurrent(draft.next, pending);
      const turn = isMeant && state === "working" ? pending.atRestIn : undefined;
      if (turn !== undefined && draft.next.sessions.get(key.session)?.activeTurn === turn) {
        requestStop(draft, { session: key.session, turn });
      }
      return undefined;
    }
  }
}

export function unresolved(draft: Draft, key: Unresolved): Refusal {
  // The tab holds this attempt until it is settled and cleared, whatever we last heard of its gate.
  draft.session(key.session, { ready: false });
  abandoned(draft, key);
  draft.effects.push({ type: "ack_unresolved", key });
  return undefined;
}

// ─── A person's decisions ────────────────────────────────────────────────────

export function settle(draft: Draft, { action, seen, ...key }: Extract<Input, { type: "settle" }>["settle"]): Refusal {
  const pending = draft.next.unresolved.find(other => sameKey(other.key, key));
  if (!pending) return { code: "stale_attempt", key: { session: key.session, attempt: key.attempt } };
  resolve(draft, pending, action, seen);
  return undefined;
}

const sameClear = (a: Named, b: Named) =>
  a.session === b.session && a.attempt === b.attempt && a.state === b.state && a.hold === b.hold;

/**
 * Only the parts on show are sent. onod repeats the whole key in its answer, even if it did not free
 * an attempt that has no settle yet, and the answer has to be good for every part it names.
 */
export function clear(draft: Draft, asked: Clear): Refusal {
  const { session } = asked;
  if (!draft.next.sessions.has(session)) return notFound("session", session);
  const [first, second] = draft.next.uncleared.filter(hold => names(asked, hold)).map(hold =>
    hold.state === "held" || !draft.knows(session, "recovery") ? hold.key : { ...hold.key, state: hold.state });
  if (!first) return { code: "stale_clear", key: asked };
  const key: Clear = second ? { ...first, ...second } : first;
  if ("attempt" in key && draft.next.failedClears.get(session) === key.attempt) {
    draft.next.failedClears = without(draft.next.failedClears, session);
  }
  draft.next.clearSeqs = new Map(draft.next.clearSeqs).set(session, (draft.next.clearSeqs.get(session) ?? 0) + 1);
  if (!draft.next.pendingClears.some(other => sameClear(other, key))) {
    draft.next.pendingClears = [...draft.next.pendingClears, key];
  }
  draft.send(session, { type: "clear", clear: key });
  return undefined;
}

// ─── Reports ─────────────────────────────────────────────────────────────────

function gate(draft: Draft, session: string, open: boolean): void {
  const known = draft.next.sessions.get(session);
  if (known && !hasTab(known)) return;
  draft.session(session, { ready: open });
  if (open) silence.over(draft, session);
}

const dirty = ({ session, attempt }: Unresolved): ActiveHold => ({ state: "dirty", key: { session, attempt } });

function lift(draft: Draft, key: Clear): void {
  if ("attempt" in key && draft.next.failedClears.get(key.session) === key.attempt) {
    draft.next.failedClears = without(draft.next.failedClears, key.session);
  }
  draft.next.uncleared = draft.next.uncleared.filter(hold => !names(key, hold));
}

/** This attempt was settled before it was freed, so a late answer must not show it as dirty again. */
function retireSettle(draft: Draft, key: Clear): void {
  draft.next.pendingSettles = draft.next.pendingSettles.filter(settled => !names(key, dirty(settled)));
}

/** A tab has at most one attempt in the way and one hold. A newer one replaces it. */
function show(draft: Draft, hold: ActiveHold): void {
  const session = draft.next.sessions.get(hold.key.session);
  if (!session || !hasTab(session)) return;
  draft.next.uncleared = [...draft.next.uncleared.filter(other =>
    other.key.session !== hold.key.session || (other.state === "held") !== (hold.state === "held")), hold];
}

function refuse(draft: Draft, id: string, refused: boolean): void {
  const session = draft.next.sessions.get(id);
  if (refused === draft.next.refusals.has(id) || !session || !hasTab(session)) return;
  draft.next.refusals = refused ? new Map(draft.next.refusals).set(id, draft.now) : without(draft.next.refusals, id);
}

function stopResult(draft: Draft, { stop, result }: Extract<HostReport, { type: "stop_result" }>): void {
  draft.next.stops = draft.next.stops.map(entry =>
    entry.stop.session === stop.session && entry.stop.turn === stop.turn && mayStop(entry.result)
      ? { ...entry, result } : entry);
}

/** Esc is pressed at most once per turn ID. Only an answer that rules it out allows another request. */
const mayStop = (result: State["stops"][number]["result"]) =>
  result === null || result === "blocked" || result === "unavailable";

export function requestStop(draft: Draft, stop: Stop): void {
  const old = draft.next.stops.find(entry => entry.stop.session === stop.session && entry.stop.turn === stop.turn);
  if (old && (old.result === null || !mayStop(old.result))) return;
  draft.next.stops = [
    ...draft.next.stops.filter(entry => entry !== old), { stop, requestedAt: draft.now, result: null },
  ];
  draft.send(stop.session, { type: "stop", stop });
}

export function report(draft: Draft, input: HostReport): Refusal {
  switch (input.type) {
    case "received":
      receive(draft, input.session, input.record);
      return undefined;
    case "settled": {
      const { key, gateOpen } = input;
      const pending = draft.next.pendingSettles.some(other => sameKey(other, key));
      draft.next.pendingSettles = draft.next.pendingSettles.filter(other => !sameKey(other, key));
      // onod already said whose attempt is in the way: this one, or a newer one.
      const shown = draft.next.uncleared.some(hold => hold.state !== "held" && hold.key.session === key.session);
      // A clear without an answer may already have freed the tab.
      const clearing = draft.next.pendingClears.some(other => names(other, dirty(key)));
      // A newer onod reports the tab by itself. It may have freed it already, and the agent works again.
      const isTold = draft.knows(key.session, "recovery");
      if (pending && !gateOpen && !shown && !clearing && !isTold) show(draft, dirty(key));
      gate(draft, key.session, gateOpen);
      return undefined;
    }
    case "cleared":
      draft.next.pendingClears = draft.next.pendingClears.filter(other => !sameClear(other, input.key));
      // A snapshot may have taken the row away already. The answer counts all the same.
      retireSettle(draft, input.key);
      lift(draft, input.key);
      gate(draft, input.key.session, input.gateOpen);
      return undefined;
    case "clear_failed": {
      const { key } = input;
      draft.next.pendingClears = draft.next.pendingClears.filter(other => !sameClear(other, key));
      const session = draft.next.sessions.get(key.session);
      if ("attempt" in key && session && hasTab(session)
        && draft.next.uncleared.some(hold => hold.state === "dirty" && names(key, hold))) {
        draft.next.failedClears = new Map(draft.next.failedClears).set(key.session, key.attempt);
      }
      return undefined;
    }
    case "taken":
      taken(draft, input.key, null);
      return undefined;
    case "composer_refusal":
      refuse(draft, input.session, input.refused);
      return undefined;
    case "composer_refusals":
      for (const { id, host } of draft.next.sessions.values()) {
        if (host === input.host) refuse(draft, id, input.sessions.includes(id));
      }
      return undefined;
    case "confirmed":
      draft.next.pendingConfirmations = draft.next.pendingConfirmations.filter(other => !sameKey(other, input.key));
      gate(draft, input.key.session, input.gateOpen);
      return undefined;
    case "turn_linked": {
      const { key, turn } = input;
      settleDoubt(draft, key.attempt);
      const origin = draft.next.unplaced.get(key.attempt);
      if (origin && sameKey(origin.key, key)) {
        draft.next.unplaced = without(draft.next.unplaced, key.attempt);
        const id = JSON.stringify([key.session, turn]);
        const done = draft.next.sessions.get(key.session)?.done;
        if (done?.turn === turn) {
          draft.session(key.session, { done: { ...done, prompted: true, ...(origin.quiet && { quiet: true, read: false }) } });
        } else {
          draft.next.origins = new Map(draft.next.origins).set(id, { ...origin, turn });
        }
      }
      // Only a confirming hook links a turn, so for an attempt in flight this is also its answer.
      if (draft.next.inFlight.some(other => sameKey(other.key, key))) taken(draft, key, turn);
      const item = draft.next.submissions.get(key.message);
      if (item?.status === "delivered" && sameKey(item.key, key) && item.turn === null) {
        draft.next.submissions = new Map(draft.next.submissions).set(key.message, {
          ...item, turn, outcome: item.outcome ?? linkedOutcome(draft.next, key, turn), updatedAt: draft.now,
        });
      }
      draft.next.unresolved = draft.next.unresolved.map(p => sameKey(p.key, key) && p.turn === null
        ? { ...p, turn, outcome: linkedOutcome(draft.next, key, turn) } : p);
      return undefined;
    }
    case "stop_result":
      stopResult(draft, input);
      return undefined;
    case "tab_holds":
      draft.next.uncleared = replaceHostHolds(draft.next, input)
        .filter(({ key }) => {
          const session = draft.next.sessions.get(key.session);
          return !session || hasTab(session);
        });
      return undefined;
    case "tab_hold":
      if (input.state === "freed") {
        // A submitted attempt can be freed by its turn, which says nothing about a settle.
        const wasDirty = draft.next.uncleared.some(hold => hold.state === "dirty" && names(input.key, hold));
        if (wasDirty) retireSettle(draft, input.key);
        lift(draft, input.key);
      } else {
        show(draft, input.state === "held"
          ? { state: input.state, key: input.key } : { state: input.state, key: input.key });
        // The agent took a prompt. Ask, so that its message is settled before the turn ends.
        if (input.state === "submitted") draft.retries.add(input.key.session);
      }
      return undefined;
    case "host_result":
      return hostResult(draft, input);
    case "renamed":
      renamed(draft, input);
      return undefined;
    case "found":
      found(draft, input);
      return undefined;
    case "activity":
      silence.wrote(draft, input);
      return undefined;
  }
}

/** The whole list of a host. The agents that ono has are not on it, so an adoption that fails offers nobody again. */
function found(draft: Draft, { host, agents }: Extract<HostReport, { type: "found" }>): void {
  if (draft.next.hosts.get(host)?.online !== true) return;
  const isNew = ({ session }: FoundAgent) => !draft.next.sessions.has(session);
  draft.next.found = new Map(draft.next.found).set(host, agents.filter(isNew));
}

/** A person has renamed the tab. The answer is what the tab is to be called now. A repeat changes nothing, but its answer may have been lost. */
function renamed(draft: Draft, { session: id, count, label }: Extract<HostReport, { type: "renamed" }>): void {
  const session = draft.next.sessions.get(id);
  if (!session) return;
  if (count > session.renamesTaken) draft.session(id, { ...readRename(label, session), renamesTaken: count });
  draft.name(id);
}

function hostResult(draft: Draft, input: Extract<HostReport, { type: "host_result" }>): Refusal {
  const { request, session, result } = input;
  const pending = draft.next.pendingHostCommands.get(request);
  if (!pending || pending.confirmed || pending.session !== session) return undefined;
  draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, request);
  const { command } = pending;
  // Whose command it was, and not whose tab that is: the tab can be off the list by now.
  const worker = workerOfCommand(pending);
  switch (command.name) {
    case "agents_create":
    case "agents_wake":
      if (result.type === "ok") {
        if (worker !== session) parking.opened(draft, worker, pending);
        return undefined;
      }
      if (worker !== session) {
        const target = draft.next.sessions.get(worker);
        // A question can precede a refusal. Older pending opens have no compute phase and no events.
        if (!target || tabOf(target) !== session) return undefined;
        if (target.compute !== "resuming" && target.sequence !== 0) return undefined;
        dropTab(draft, worker, session);
        if (target.compute === "resuming") {
          parking.failed(draft, target, request, result.reason);
          eraseEnded(draft, worker);
        }
        return undefined;
      }
      // The tab never opened. Forget the session, so that the same request can try again.
      neverThere(draft, worker);
      if (command.name === "agents_create") {
        draft.next.creations = without(draft.next.creations, command.args.idempotencyKey);
      }
      return undefined;
    case "agents_adopt":
      if (result.type === "ok") {
        draft.session(worker, { adoption: "done" });
        // What it did before this answer came did not count.
        silence.begin(draft, worker);
      } else neverThere(draft, worker);
      return undefined;
    case "agents_delete":
      if (result.type === "failed") {
        // Several calls can be closing the same session. Only the last failure can
        // restore its roles or make it eligible for a role that a pending erase would wipe.
        for (const other of draft.next.pendingHostCommands.values()) {
          if (other.command.name === "agents_delete" && workerOfCommand(other) === worker) {
            settleDeletes(draft, worker);
            return undefined;
          }
        }
        draft.session(worker, { archived: false });
        tell(draft, worker);
        silence.renew(draft, worker);
      } else {
        const target = draft.next.sessions.get(worker);
        if (!target) {
          settleDeletes(draft, worker);
          return undefined;
        }
        // A successful archive also keeps the session suspended until its end, and archived until no other delete is open.
        if (target.ended && command.args.mode === "erase") {
          erase(draft, worker);
        } else {
          draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(request, { ...pending, confirmed: true });
        }
        settleDeletes(draft, worker);
      }
      return undefined;
    case "agents_configure":
      return undefined;
    case "agents_park":
      if (result.type === "failed") parking.refused(draft, worker);
      return undefined;
  }
}

/**
 * Whatever was given to it is free again. If it was to resume a conversation, the session before it is the last holder of its roles
 * again: otherwise one failed restart would lose them for good.
 */
function neverThere(draft: Draft, id: string): void {
  const session = draft.next.sessions.get(id);
  if (!session) return;
  const { resumedFrom, assignment: { projectId } } = session;
  const roles = rolesStoredFor(draft.next.projects.get(projectId ?? ""), id);
  end(draft, id, { type: "ended", reason: "crashed", stranded: false, evidence: null });
  erase(draft, id);
  const before = resumedFrom === null ? undefined : draft.next.sessions.get(resumedFrom);
  const project = draft.next.projects.get(projectId ?? "");
  if (project && before?.ended && before.assignment.projectId === projectId) setProject(draft, givenBack(project, roles, before.id));
}

export function erase(draft: Draft, session: string): void {
  if (draft.next.sessions.has(session)) draft.next.revision = draft.before.revision + 1;
  const { projectId = null } = draft.next.sessions.get(session)?.assignment ?? {};
  const project = draft.next.projects.get(projectId ?? "");
  // Nobody can give it a role back any more.
  if (project) setProject(draft, stripped(project, session));
  draft.next.sessions = without(draft.next.sessions, session);
  draft.next.pendingSettles = draft.next.pendingSettles.filter(key => key.session !== session);
  draft.next.pendingConfirmations = draft.next.pendingConfirmations.filter(key => key.session !== session);
}

type PendingCommand = State["pendingHostCommands"] extends ReadonlyMap<string, infer V> ? V : never;
type PendingDelete = PendingCommand & { command: Extract<Command, { name: "agents_delete" }> };

function deletesOf(draft: Draft, session: string): PendingDelete[] {
  return [...draft.next.pendingHostCommands.values()].filter(
    (pending): pending is PendingDelete =>
      pending.command.name === "agents_delete" && workerOfCommand(pending) === session,
  );
}

/** Forget confirmed deletes once the session has ended and no unanswered delete can still fail. */
export function settleDeletes(draft: Draft, session: string): void {
  const target = draft.next.sessions.get(session);
  if (target && !target.ended) return;
  const deletes = deletesOf(draft, session);
  if (deletes.some(({ confirmed }) => !confirmed)) return;
  for (const pending of deletes) {
    if (pending.confirmed) draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, pending.request);
  }
}

/** Remember a manual archive of an ended session only while an unanswered delete could still undo it. */
export function archiveEnded(draft: Draft, session: Session, request: Extract<Command, { name: "agents_delete" }>): void {
  draft.session(session.id, { archived: true });
  const deletes = deletesOf(draft, session.id);
  if (!deletes.some(({ confirmed }) => !confirmed) || deletes.some(({ confirmed }) => confirmed)) return;
  const tab = tabOf(session);
  const id = draft.id("request");
  draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(id, {
    type: "host_command",
    request: id,
    host: session.host,
    session: tab,
    ...(session.id !== tab && { worker: session.id }),
    command: request,
    confirmed: true,
  });
}

/** Consume successful deletes once the final signals have been stored. */
export function eraseEnded(draft: Draft, session: string): void {
  const erases = deletesOf(draft, session).some(({ confirmed, command }) => confirmed && command.args.mode === "erase");
  if (erases) erase(draft, session);
  settleDeletes(draft, session);
}

// ─── Connections and time ────────────────────────────────────────────────────

/** An onod from before there was an effort would drop it without a word, and on a wake the model as well. */
export function understands(host: Host, command: HostCommand["command"]): boolean {
  if (command.name === "agents_adopt") return host.features?.includes("adopt") === true;
  if (command.name === "agents_park") return host.features?.includes("park") === true;
  if (command.name !== "agents_create" && command.name !== "agents_wake") return true;
  const { model, effort } = command.args;
  const isNew = (effort ?? null) !== null || (command.name === "agents_wake" && (model ?? null) !== null);
  return !isNew || host.features?.includes("effort") === true;
}

/** What an onod is told that this knows. It keeps back what an older ono-worker would not understand. */
const KNOWN: readonly OwnFeature[] = ["names", "recovery", "adopt", "causes", "settle", "activity", "restart", "continued", "reports", "lookups", "role_changes"];

/** An onod without `adopt` would never answer, and would send all that the agent did before. */
function failUnanswerable(draft: Draft, host: Host): void {
  for (const { request, session, command, host: at } of draft.next.pendingHostCommands.values()) {
    if (at !== host.id || command.name !== "agents_adopt" || understands(host, command)) continue;
    draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, request);
    neverThere(draft, session);
  }
}

function replay(draft: Draft, { confirmed, worker, ...command }: PendingCommand): void {
  if (confirmed) return;
  // Older Workers could archive during a parked reopen. Keep the request
  // for a late answer, but don't let a reconnect open a dormant worker.
  if (worker !== undefined && command.command.name === "agents_wake" && dormant(draft.next, worker)) return;
  const host = draft.next.hosts.get(command.host);
  // A host that would misread the original command must wait for an upgrade.
  if (host?.online && understands(host, command.command)) draft.effects.push(command);
}

export function replayReopens(draft: Draft, projectId: string): void {
  for (const pending of draft.next.pendingHostCommands.values()) {
    if (pending.command.name !== "agents_wake" || pending.worker === undefined) continue;
    if (draft.next.sessions.get(pending.worker)?.assignment.projectId === projectId) replay(draft, pending);
  }
}

/** On every connection, say again whatever has no answer. Assignments go ahead of any prompt. */
export function connect(draft: Draft, host: Host): Refusal {
  draft.next.hosts = new Map(draft.next.hosts).set(host.id, host);
  // The next list comes with the connection, if at all.
  if (draft.next.found.has(host.id)) draft.next.found = without(draft.next.found, host.id);
  if (!host.online) return undefined;
  failUnanswerable(draft, host);
  parking.downgrade(draft, host);
  const here = (session: string) => draft.next.sessions.get(session)?.host === host.id;
  if (host.features?.some(feature => feature === "inbox" || KNOWN.includes(feature))) {
    const adopted = [...draft.next.sessions.values()]
      .filter(({ id, adoption, ended }) => here(id) && adoption !== null && !ended)
      .map(({ id, adoption }) => ({ session: id, pending: adoption === "pending" }));
    const features: readonly OwnFeature[] = host.features.includes("inbox") ? [...KNOWN, "inbox"] : KNOWN;
    const records = features.includes("inbox") && host.features.includes("records");
    draft.effects.push({ type: "hello", host: host.id, features: records ? [...features, "records"] : features, adopted });
  }
  stuck.reconnect(draft, host.id);
  waiting.reconnect(draft, host.id);
  forgetAsked(draft, host.id);
  for (const session of draft.next.sessions.values()) {
    const { id, assignment, ended } = session;
    if (!here(id) || ended || session.compute === "parked") continue;
    silence.reconnect(draft, session);
    draft.effects.push(draft.assignmentEffect(id, assignment));
    draft.name(id);
    draft.retries.add(id);
  }
  for (const pending of draft.next.pendingHostCommands.values()) {
    if (pending.host === host.id) replay(draft, pending);
  }
  for (const settle of draft.next.pendingSettles) {
    if (here(settle.session)) draft.effects.push({ type: "settle", settle });
  }
  for (const clear of draft.next.pendingClears) {
    if (here(clear.session)) draft.effects.push({ type: "clear", clear });
  }
  for (const key of draft.next.pendingConfirmations) {
    if (here(key.session)) draft.effects.push({ type: "confirm", key });
  }
  for (const { stop, result } of draft.next.stops) {
    if (result === null && here(stop.session)) draft.effects.push({ type: "stop", stop });
  }
  return undefined;
}
