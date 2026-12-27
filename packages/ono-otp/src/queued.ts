// Why a queued submission has not gone in (RFD 0012, section 4). It is read from the state whenever somebody asks, and
// stored nowhere.
import type { State, WaitsOn } from "./contract";
import { Draft, recipient, submissionKey } from "#otp/draft";
import { nextFor } from "#otp/mailbox";
import { sessionStatus } from "#otp/queries";
import { waitsBehind } from "#otp/waiting";

/**
 * Whether the tab gets something else first: what is being typed into it, or what would be sent to it if it were ready.
 * now says which hosts may still be sending what had happened before, so that no wake speaks of their prompts yet.
 */
function isBehindMail(state: State, session: string, message: string, now: number): boolean {
  const isTyped = state.inFlight.some(({ key, refused }) =>
    key.session === session && key.message !== message && refused !== true);
  // Nothing of this draft is kept.
  return isTyped || nextFor(new Draft(state, { now, inputId: "", mailboxLimit: 0 }), session)?.message !== message;
}

/** The first that holds, or null if the submission is not queued. */
export function waitsOn(state: State, agentId: string, requestId: string, now: number): WaitsOn | null {
  const message = submissionKey(agentId, requestId);
  if (state.submissions.get(message)?.status !== "queued") return null;
  const attempts = state.inFlight.filter(({ key }) => key.message === message);
  // A prompt to be delivered at once is in no mailbox.
  const mail = state.mailbox.find(other => other.message === message) ?? attempts[0]?.mail;
  const id = mail ? recipient(state, mail.target) : null;
  const session = id === null ? undefined : state.sessions.get(id);
  if (!session) return { reason: "vacant" };
  // What was last heard of a tab proves nothing while its host is offline.
  if (state.hosts.get(session.host)?.online !== true) return { reason: "host_offline" };
  if (attempts.some(({ refused }) => refused !== true)) return { reason: "sending" };
  const behind = waitsBehind(state, message);
  if (behind) return { reason: "turn", ...behind };
  // Somebody has to decide, or onod has not answered what was decided. The tab can have freed itself since, but then it
  // is soon ready and takes what is queued.
  const isUnconfirmed = state.unresolved.some(({ key }) => key.session === session.id)
    || state.pendingSettles.some(key => key.session === session.id);
  if (isUnconfirmed) return { reason: "unconfirmed" };
  const hold = state.uncleared.find(({ key }) => key.session === session.id);
  if (hold) return { reason: "tab_held", hold: hold.state };
  if (state.refusals.has(session.id)) return { reason: "composer" };
  if (sessionStatus(session) === "starting") return { reason: "starting" };
  if (isBehindMail(state, session.id, message, now)) return { reason: "mail" };
  return { reason: attempts.some(({ key }) => key.session === session.id) ? "refused" : "nothing_known" };
}
