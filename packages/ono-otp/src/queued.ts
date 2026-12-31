// Why a queued submission has not gone in (RFD 0012, section 4). It is read from the state whenever somebody asks, and
// stored nowhere.
import type { State, WaitsOn } from "./contract";
import { recipient, submissionKey } from "#otp/draft";
import { sessionStatus } from "#otp/queries";
import { waitsBehind } from "#otp/waiting";

/**
 * The first that holds, or null if the submission is not queued. Each is a fact about the tab that is to get the prompt
 * now, or about the attempt at the prompt in that tab. After a handover that is the tab of the role's new holder, and
 * whatever is still out in the tab of the old one says nothing.
 */
export function waitsOn(state: State, agentId: string, requestId: string): WaitsOn | null {
  const message = submissionKey(agentId, requestId);
  if (state.submissions.get(message)?.status !== "queued") return null;
  const attempts = state.inFlight.filter(({ key }) => key.message === message);
  // A prompt to be delivered at once is in no mailbox.
  const mail = state.mailbox.find(other => other.message === message) ?? attempts[0]?.mail;
  const session = state.sessions.get((mail && recipient(state, mail.target)) ?? "");
  // Only the role's mail stays queued without a tab. What is for one session alone ends with that session.
  if (!session) return { reason: "vacant" };
  // What was last heard of a tab proves nothing while its host is offline.
  if (state.hosts.get(session.host)?.online !== true) return { reason: "host_offline" };
  // onod has been given it for this tab, and has not said that it typed nothing.
  if (attempts.some(({ key, refused }) => key.session === session.id && refused !== true)) return { reason: "sending" };
  if (session.compute === "parking" || session.compute === "resuming") return { reason: session.compute };
  const behind = waitsBehind(state, message);
  if (behind) return { reason: "turn", ...behind };
  // A person has to decide, or onod has not answered what was decided. Nobody tells ono-worker if the tab has freed
  // itself since.
  const isUnconfirmed = state.unresolved.some(({ key }) => key.session === session.id)
    || state.pendingSettles.some(key => key.session === session.id);
  if (isUnconfirmed) return { reason: "unconfirmed" };
  const hold = state.uncleared.find(({ key }) => key.session === session.id);
  if (hold) return { reason: "tab_held", hold: hold.state };
  if (state.refusals.has(session.id)) return { reason: "composer" };
  if (sessionStatus(session) === "starting") return { reason: "starting" };
  return { reason: "nothing_known" };
}
