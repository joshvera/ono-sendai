// Why a queued submission has not gone in (RFD 0012, section 4). It is read from the state whenever somebody asks, and
// stored nowhere.
import type { State, WaitsOn } from "./contract";
import { Draft, recipient, submissionKey } from "#otp/draft";
import { nextFor } from "#otp/mailbox";
import { sessionStatus } from "#otp/queries";
import { waitsBehind } from "#otp/waiting";

/** Whether something else is being typed into the tab: an attempt that onod has not refused. */
function isBehindTyped(state: State, session: string, message: string): boolean {
  return state.inFlight.some(({ key, refused }) => key.session === session && key.message !== message && refused !== true);
}

/**
 * Whether something else would be sent to the tab first if it were ready. now says which hosts may still be sending what had
 * happened before, so that no wake speaks of their prompts yet.
 */
function isBehindMail(state: State, session: string, message: string, now: number): boolean {
  // Nothing of this draft is kept.
  return nextFor(new Draft(state, { now, inputId: "", mailboxLimit: 0 }), session)?.message !== message;
}

/** The first that holds, or null if the submission is not queued. */
export function waitsOn(state: State, agentId: string, requestId: string, now: number): WaitsOn | null {
  const message = submissionKey(agentId, requestId);
  if (state.submissions.get(message)?.status !== "queued") return null;
  const attempts = state.inFlight.filter(({ key }) => key.message === message);
  // A prompt to be delivered at once is in no mailbox.
  const mail = state.mailbox.find(other => other.message === message) ?? attempts[0]?.mail;
  const id = mail ? recipient(state, mail.target) : null;
  const sent = attempts.filter(({ refused }) => refused !== true);
  // With nobody in the role, an attempt that is out still names its tab. One with a turn has its answer.
  const session = state.sessions.get(id ?? sent.find(({ turn }) => turn === null)?.key.session ?? "");
  if (!session) return { reason: "vacant" };
  // What was last heard of a tab proves nothing while its host is offline.
  if (state.hosts.get(session.host)?.online !== true) return { reason: "host_offline" };
  if (sent.length > 0) return { reason: "sending" };
  const behind = waitsBehind(state, message);
  if (behind) return { reason: "turn", ...behind };
  // Nobody has to act for it to go in, whatever holds the tab besides.
  if (isBehindTyped(state, session.id, message)) return { reason: "mail" };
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
