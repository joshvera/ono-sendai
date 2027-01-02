// RFD 0020 §8. Projection only, until team removal can commit all its changes together.
import type { State, TimerEntry } from "./contract";
import { nameKey, type Pending, type Queued, type Sent, type Target } from "#otp/draft";

type Running = State["timers"] extends ReadonlyMap<string, infer Row> ? Row : never;
type MailRows = Pick<State, "mailbox" | "inFlight" | "unresolved">;
type Removal = MailRows & {
  projectId: string;
  orchestrator: string;
  // Running rows have no persisted lead field yet. null means the implicit
  // orchestrator, distinct even from an explicit timer of its own lead.
  running: readonly { timer: Running; lead: string | null }[];
};

type Named = Pick<TimerEntry, "name" | "note">;
type LeadTimer = Named & { lead: string };

function suffixed(name: string, lead: string, taken: ReadonlySet<string>): string {
  const points = [...name];
  for (let n = 1; ; n++) {
    const suffix = n === 1 ? ` (${lead})` : ` (${lead} ${n})`;
    // Lead slugs are ASCII and at most 32 characters.
    const candidate = points.slice(0, 64 - suffix.length).join("").trimEnd() + suffix;
    if (!taken.has(nameKey(candidate))) return candidate;
  }
}

/** Reserve even the names of messages with no mailbox copy. They can come
 * back. Give free original names priority over a suffix someone else needs. */
function names(leads: ReadonlyMap<string, LeadTimer>, taken: Set<string>): Map<string, Named> {
  const result = new Map<string, Named>();
  const collisions = new Map<string, LeadTimer>();
  for (const [id, timer] of leads) {
    const key = nameKey(timer.name);
    if (taken.has(key)) collisions.set(id, timer);
    else {
      taken.add(key);
      result.set(id, { name: timer.name, note: timer.note });
    }
  }
  for (const [id, { name, lead, note }] of collisions) {
    const free = suffixed(name, lead, taken);
    taken.add(nameKey(free));
    result.set(id, { name: free, note });
  }
  return result;
}

// Keep the due/set information already on the letter. No setAt remains on fired timers.
function textOf(text: string, before: Named, after: Named): string {
  const heading = `[Timer: ${before.name}]`;
  const detail = text.startsWith(heading) && text.endsWith("\n" + before.note)
    ? text.slice(heading.length, -before.note.length - 1) : "";
  return `[Timer: ${after.name}]${detail}\n${after.note}`;
}

/** One decision per message in this project, shared by the queue and all attempts.
 * Only an explicit lead address changes. An earlier removal's session stays put. */
export function projectTimerRemoval({
  projectId, orchestrator, running, mailbox, inFlight, unresolved,
}: Removal): MailRows & Pick<State, "timers"> {
  const taken = new Set<string>();
  const leads = new Map<string, LeadTimer>();
  function collect(id: string, { name, note }: Named, lead: string | null) {
    if (lead === null) taken.add(nameKey(name));
    else leads.set(id, { name, note: `[Lead: ${lead}] ${note}`, lead });
  }
  for (const { timer, lead } of running) {
    if (timer.projectId === projectId) collect(timer.id, timer, lead);
  }
  function collectMail({ message, target, source }: Queued | Sent) {
    if (source.type !== "timer" || source.projectId !== projectId) return;
    collect(message, source, "leadOf" in target && target.leadOf === projectId ? target.lead : null);
  }
  for (const mail of mailbox) collectMail(mail);
  const latest = new Map<string, Pending>();
  const order = (attempt: Pending) => attempt.attemptOrder ?? attempt.startedAt;
  for (const pending of [...inFlight, ...unresolved]) {
    const { mail } = pending;
    if (mail.source.type !== "timer" || mail.source.projectId !== projectId) continue;
    collectMail(mail);
    const prior = latest.get(mail.message);
    if (!prior || order(pending) >= order(prior)) latest.set(mail.message, pending);
  }

  const assigned = names(leads, taken);
  const timers = new Map<string, Running>();
  for (const { timer } of running) {
    const fields = timer.projectId === projectId && assigned.get(timer.id);
    timers.set(timer.id, fields ? { ...timer, ...fields } : timer);
  }
  function rewrite<T extends Queued | Sent>(mail: T): T {
    const { message, source } = mail;
    if (source.type !== "timer" || source.projectId !== projectId) return mail;
    const fields = assigned.get(message);
    const timer = leads.get(message);
    if (!fields || !timer) return mail;
    const attempt = latest.get(message);
    const target: Target = attempt && timer.lead !== orchestrator
      ? { session: attempt.key.session } : { orchestratorOf: projectId };
    return { ...mail, target, source: { ...source, ...fields }, text: textOf(mail.text, source, fields) };
  }
  function rewriteAttempt(pending: Pending): Pending {
    const mail = rewrite(pending.mail);
    return mail === pending.mail ? pending : { ...pending, mail };
  }
  return { timers, mailbox: mailbox.map(rewrite), inFlight: inFlight.map(rewriteAttempt), unresolved: unresolved.map(rewriteAttempt) };
}
