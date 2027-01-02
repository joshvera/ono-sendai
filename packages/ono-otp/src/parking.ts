// RFD 0014. The worker survives an ended tab. Only a park can do this, and only while the last turn is still finished.
import type { Event, Host, HostCommand, Opening, Session, State } from "./contract";
import { command } from "#otp/agents";
import { recipient, without, type Draft, type Refusal } from "#otp/draft";
import { holderOf, ORCHESTRATOR } from "#otp/holders";
import { understands } from "#otp/host";
import { labelOf } from "#otp/label";
import { dormant, forget, replaceBlocks } from "#otp/mailbox";
import { waitsFor } from "#otp/queries";
import { end, store } from "#otp/roles";
import { addTab, conversationOwner, forgetComposer, ownerOf, tabOf, workerOfCommand } from "#otp/tabs";

// Lane 4 owns rollout. Neither a project write nor a value left in storage can enable it yet.
const AVAILABLE = false;
const DELAY = 5 * 60_000;
const RETRY = 60 * 60_000;

export function needsTab(session: Session | undefined): Refusal {
  if (session?.compute) return { code: "unavailable", reason: "This worker has no available tab. Wake it first." };
}

/** An older ono-worker counts events but leaves done alone. Even a block and unblock can have happened without another turn. */
export function currentDone({ done, lastTurn, sequence }: Session): Session["done"] {
  return done && done.sequence === lastTurn && done.through === sequence ? done : undefined;
}

function finished(session: Session): boolean {
  const done = currentDone(session);
  const { report } = session;
  return !!done && done.prompted && report?.state === "done" && report.turn === done.turn;
}

function hasBusiness(state: State, id: string): boolean {
  const mine = (key: { session: string }) => key.session === id;
  return waitsFor(state, id)
    || state.inFlight.some(({ key }) => mine(key)) || state.unresolved.some(({ key }) => mine(key))
    || state.pendingSettles.some(mine) || state.pendingClears.some(mine) || state.pendingConfirmations.some(mine)
    || state.stops.some(({ stop, result }) => mine(stop) && result === null)
    || state.uncleared.some(({ key }) => mine(key)) || state.refusals.has(id)
    || [...state.pendingHostCommands.values()].some(pending => workerOfCommand(pending) === id);
}

function couldPark(draft: Draft, session: Session): boolean {
  const { next } = draft;
  const { id, assignment, placement } = session;
  if (!AVAILABLE || session.ended || session.archived || session.compute || session.adoption !== null || session.harness !== "claude") return false;
  if (!finished(session) || !session.done?.read) return false;
  if (!session.ready || session.activeTurn !== null || session.blocks.size || session.awaitingSubagents.size) return false;
  const project = next.projects.get(assignment.projectId ?? "");
  if (!project || project.archived || !project.parkWhenDone) return false;
  if (holderOf(next, project.id, ORCHESTRATOR) === id) return false;
  if (!draft.online(id) || !draft.knows(id, "park") || hasBusiness(next, id)) return false;
  const about = ({ source }: State["retained"][number]["mail"]) => source.type === "signal" && source.worker === id;
  if (next.mailbox.some(about) || next.retained.some(({ mail }) => about(mail))) return false;
  for (const { target, worker } of next.supervisions.values()) {
    if (recipient(next, target) === id && next.sessions.get(worker)?.ended === null) return false;
  }
  if (placement?.splitWith && ownerOf(next, placement.splitWith)?.ended === null) return false;
  for (const other of next.sessions.values()) {
    if (other.ended) continue;
    if (other.placement?.splitWith && ownerOf(next, other.placement.splitWith)?.id === id) return false;
  }
  return true;
}

/** Mail for a worker without a tab opens one, or fails. Before anything is sent, or nobody would hear of a failure until the next input. */
export function resume(draft: Draft): void {
  for (const session of draft.next.sessions.values()) {
    const { id, compute, archived } = session;
    if (compute !== "parked" || archived || !draft.online(id) || dormant(draft.next, id)) continue;
    if (!draft.next.mailbox.some(({ target, source }) => source.type === "prompt" && "session" in target && target.session === id)) continue;
    const refusal = reopen(draft, session);
    if (refusal) failed(draft, session, draft.id("request"), refusal.reason);
  }
}

/**
 * One outstanding close per host, oldest deadline first. The next input, including its answer, looks again. This is the end of a
 * transition, so it changes no mail and no reader: nothing after it would look at them.
 */
export function check(draft: Draft): void {
  const busy = new Set<string>();
  const due = new Map<string, Session>();
  for (const session of draft.next.sessions.values()) {
    const { id, host, parkAt, compute } = session;
    if (compute === "parking") {
      busy.add(host);
      continue;
    }
    if (!couldPark(draft, session)) {
      if (parkAt !== undefined) draft.session(id, { parkAt: undefined });
    } else if (parkAt === undefined) {
      draft.session(id, { parkAt: draft.now + DELAY });
    } else if (parkAt <= draft.now && parkAt < (due.get(host)?.parkAt ?? Infinity)) {
      due.set(host, session);
    }
  }
  for (const [host, session] of due) {
    if (busy.has(host)) continue;
    draft.session(session.id, { compute: "parking" });
    command(draft, session.id, {
      type: "host_command", request: draft.id("request"), host, session: tabOf(session),
      command: { name: "agents_park", args: { after: session.sequence } },
    });
  }
}

export function deadlines(state: State, now: number): number[] {
  const times = [];
  for (const { parkAt, compute } of state.sessions.values()) {
    if (!compute && parkAt !== undefined && parkAt > now) times.push(parkAt);
  }
  return times;
}

/** A successful reply says only that the close was accepted. The end itself can come first. */
export function refused(draft: Draft, worker: string): void {
  if (draft.next.sessions.get(worker)?.compute === "parking") {
    draft.session(worker, { compute: undefined, parkAt: draft.now + RETRY });
  }
}

export function downgrade(draft: Draft, host: Host): void {
  if (host.features?.includes("park")) return;
  for (const pending of draft.next.pendingHostCommands.values()) {
    if (pending.host === host.id && pending.command.name === "agents_park") {
      draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, pending.request);
    }
  }
}

/** Use the group sent to the host. The project may have changed since the request. */
export function opened(draft: Draft, worker: string, opening: HostCommand): void {
  const session = draft.next.sessions.get(worker);
  if (session?.compute === "resuming" && tabOf(session) === opening.session && "placement" in opening) {
    draft.session(worker, { placement: opening.placement });
  }
}

export function pendingResume(state: State, session: Session) {
  return [...state.pendingHostCommands.values()].find(p => p.session === tabOf(session) && p.command.name === "agents_wake");
}

export function life(draft: Draft, session: Session, event: Event["event"]): void {
  const { compute, id } = session;
  // A question alone leaves the open pending. A tab that takes work, or has ended, really opened.
  if (compute === "resuming" && (event.type === "ready" || event.type === "working" || event.type === "ended")) {
    const opening = pendingResume(draft.next, session);
    if (opening) opened(draft, id, opening);
  }
  if (event.type !== "ready" && event.type !== "working" && event.type !== "blocked") return;
  if (compute === "resuming" && event.type !== "blocked") draft.session(id, { compute: undefined });
  if (compute === "parking" && ![...draft.next.pendingHostCommands.values()]
    .some(p => p.command.name === "agents_park" && workerOfCommand(p) === id)) {
    draft.session(id, { compute: undefined, parkAt: undefined });
  }
}

function parked(draft: Draft, id: string): void {
  forgetComposer(draft, id);
  draft.session(id, { compute: "parked", ready: false, parkAt: undefined, blocks: new Map(), activeTurn: null });
}

/** Return true if this was the end of the tab alone. An archived worker always goes through ordinary end. */
export function tabEnded(draft: Draft, session: Session, eventId: string, reason: string): boolean {
  const { id, compute } = session;
  if (compute === "parking" || compute === "resuming") {
    const name = compute === "parking" ? "agents_park" : "agents_wake";
    for (const p of draft.next.pendingHostCommands.values()) {
      if (p.command.name === name && p.session === tabOf(session)) {
        draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, p.request);
      }
    }
    if (compute === "parking" && !session.archived && finished(session)) {
      parked(draft, id);
      return true;
    }
  }
  if (compute === "resuming" && !session.archived) {
    failed(draft, session, eventId, `tab ended before it was ready (${reason})`);
    return true;
  }
  if (compute) draft.session(id, { compute: undefined, parkAt: undefined });
  return false;
}

export function resumePlacement(state: State, { assignment }: Session) {
  const project = state.projects.get(assignment.projectId ?? "");
  const group = project?.placement?.group ?? assignment.projectName;
  return group === null ? null : { group };
}

/** The ordinary wake command with a fresh tab, on the same worker. */
export function reopen(draft: Draft, session: Session): { code: "unsupported" | "unavailable"; reason: string } | undefined {
  const { id, assignment, requested, harness, workspace, host } = session;
  if (conversationOwner(draft.next, id, id)) {
    return { code: "unavailable", reason: "Another worker already owns this conversation." };
  }
  const request = draft.id("request");
  const opening = { name: "agents_wake", args: { agentId: id, ...requested } } satisfies Opening;
  const machine = draft.next.hosts.get(host);
  if (!machine || !understands(machine, opening)) {
    return { code: "unsupported", reason: "This host cannot restore the requested model and effort." };
  }
  const tab = draft.id("session");
  addTab(draft, id, tab);
  draft.session(id, { compute: "resuming" });
  draft.send(id, draft.assignmentEffect(id, assignment));
  command(draft, id, {
    type: "host_command", request, host, session: tab, command: opening, harness, workspace,
    placement: resumePlacement(draft.next, session),
    // Replayed unchanged to older peers. The preceding assignment carries the negotiated reader.
    resumedFrom: tabOf(session), label: labelOf(session), role: assignment.role === "lead" ? "worker" : assignment.role,
  });
}

/** No prompt could have been typed before ready. Fail all of them, and leave nothing that would reopen the tab again. */
export function failed(draft: Draft, session: Session, eventId: string, why: string): void {
  const { id, assignment: { projectId } } = session;
  if (session.blocks.size) replaceBlocks(draft, id, undefined);
  if (session.archived) {
    draft.session(id, { compute: undefined });
    end(draft, id, { type: "ended", reason: "crashed", stranded: false, evidence: null });
    return;
  }
  parked(draft, id);
  const reason = `could not reopen the worker: ${why}`;
  for (const mail of draft.next.mailbox) {
    if (mail.source.type !== "prompt" || !("session" in mail.target) || mail.target.session !== id) continue;
    forget(draft, mail.message);
    draft.submission(mail, { status: "failed", reason });
  }
  const readers = [...draft.next.supervisions.values()].filter(s =>
    s.worker === id && (!s.on || s.on.includes("failed")));
  if (projectId && !readers.some(({ target }) => "orchestratorOf" in target && target.orchestratorOf === projectId)) readers.push({
    id: eventId, worker: id, target: { orchestratorOf: projectId }, createdAt: draft.now, updatedAt: draft.now,
  });
  store(draft, session, {
    eventId, kind: "failed", detail: reason, record: null, plainTurn: null, run: null, counts: false,
  }, readers);
}
