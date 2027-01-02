// What onod and ono-worker say to each other on the host connection, one JSON object per text message.
// Everything but the elicitation messages, `adopt` with its answer, and `refused` is ono-otp's own Input and Effect.
import type {
  ActiveHold, AttemptKey, AttemptState, BusyState, Clear, Commands, ContractError, DeliveryResult, Effect, Event, FailureCause,
  FoundAgent, Harness, HoldKey, HostFeature, HostReport, HostResult, Input, Lifecycle, ReportState, StopResult, Unresolved, Written,
} from "ono-otp/contract";
import type { RestartResult } from "ono-otp/restart";
import { atMost, count, flag, integer, isRecord, json, list, Malformed, nullable, object, oneOf, optional, record, text } from "#worker/parse";
import type { Parse } from "#worker/parse";
import { query, type InboxMessage } from "#worker/inbox";
import type { InboxAnswer } from "ono-otp/contract";
import type { UnresolvedView } from "#worker/view";

export type Answer = Commands["elicitation_create"]["value"];

/** If applying failed, error is that failure, independent of later role updates. */
export type RestartReply = RestartResult & { applyFailed?: true };

/** `ono adopt`. It names no project and no role, because an agent can run `ono` too. null is not given. */
export type Adopt = { type: "adopt"; request: string; session: string; name: string | null; emoji: string | null };

/** A person's answer for a message that nobody could confirm. */
export type Decision = Extract<Input, { type: "settle" }>["settle"];

/** What onod can ask. Each is the tool of that name, and the project is that of the agent. */
export type Wanted =
  | { tool: "projects_get" }
  | { tool: "agents_get"; agentId: string }
  | { tool: "agents_submission"; agentId: string; submissionId: string };
export type LookUp = { session: string; project: string; wanted: readonly Wanted[] };
/** In one `look_up`. onod asks again for the rest: see MOST_LOOK_UPS in crates/onod/src/handoff.rs. */
export const MOST_LOOK_UPS = 100;

// The same public arguments as the remote tools. The account parses them with ono-mcp.
// Adoption can only fill a vacancy, in which case only the viewer can give the role.
const change = object({
  name: oneOf("projects_orchestrate", "projects_role", "projects_team_set", "projects_move", "projects_create", "projects_update", "agents_delete"),
  arguments: record,
});
export type RoleChange = { type: "role_change"; request: string; session: string; project: string; change: ReturnType<typeof change> };

/** From onod. */
export type HostMessage =
  | RoleChange
  | InboxMessage
  | HostReport
  | { type: "event"; event: Event }
  | { type: "reply"; key: Unresolved; result: DeliveryResult }
  | { type: "unresolved"; key: Unresolved }
  | Adopt
  // `ono settle`. onod passes a decision on only if an administrator has approved exactly this one (RFD 0001, section 6).
  | { type: "ask_unresolved"; request: string; session: string }
  | { type: "decide"; request: string; decision: Decision }
  // `ono restart` (RFD 0010), which onod does only with an administrator's approval. Without apply it
  // only asks whether the session can be restarted. With it, the session has ended.
  | { type: "restart"; request: string; session: string; apply: boolean }
  // What ono knows of a task, for the agent of this tab (RFD 0017). It is answered only while that agent is in this project.
  | { type: "look_up"; request: string } & LookUp
  | { type: "elicit_result"; request: string; answer: Answer };

/** To onod. */
export type WorkerMessage =
  | { type: "role_change_result"; request: string; error: string | null }
  | { type: "inbox_result"; request: string; answer: InboxAnswer }
  | Exclude<Effect, { type: "alarm" | "elicit" }>
  | Extract<Effect, { type: "elicit" }> & { request: string }
  // Answered elsewhere or timed out. The question can be taken down.
  | { type: "elicit_closed"; request: string }
  // null: the agent is registered, and the host command agents_adopt goes out unless it was before.
  | { type: "adopt_result"; request: string; error: string | null }
  // null: this host has no such session.
  | { type: "unresolved_list"; request: string; prompts: readonly UnresolvedView[] | null }
  | { type: "decide_result"; request: string; error: string | null }
  | { type: "restart_result"; request: string } & RestartReply
  // One for each question, or null: the session is not in that project.
  | { type: "look_up_result"; request: string; answers: readonly Record<string, unknown>[] | null }
  // This event was not stored. After sequence_gap, send again from `expected`. After not_found the
  // session does not exist here, and no repeat will change that.
  | { type: "refused"; session: string; id: string; error: ContractError };

/** Why ono-worker closed a host connection, for control or for transcripts (history.ts). */
export const CLOSE = {
  /** onod said something ono-worker does not understand. The reason says what. */
  malformed: 4400,
  /** onod spoke for a session of another host. */
  forbidden: 4403,
  /** No ping for SILENCE_MS. */
  silent: 4408,
  /** The same host connected again. Do not reconnect from here. */
  replaced: 4409,
} as const;

/** onod sends the text "ping" at least every PING_MS and gets "pong". It costs the worker nothing. */
export const PING_MS = 30_000;
export const SILENCE_MS = 90_000;

/** The header of the handshake in which onod lists what it knows, by comma. Without it, nothing. */
export const FEATURES_HEADER = "ono-features";
const FEATURES: readonly HostFeature[] = ["effort", "names", "recovery", "adopt", "park", "inbox", "records"];

/** Names from a newer onod are ignored. */
export function featuresOf(header: string | null): readonly HostFeature[] {
  const named = (header ?? "").split(",").map(name => name.trim());
  return FEATURES.filter(feature => named.includes(feature));
}

// ─── Parsing ─────────────────────────────────────────────────────────────────

const unresolved = object<Unresolved>({ message: text, session: text, attempt: text });
const attemptKey = object<AttemptKey>({ session: text, attempt: text });
const holdKey = object<HoldKey>({ session: text, hold: text });
const attemptState = optional(oneOf<AttemptState>("submitted", "dirty"));

export const clear: Parse<Clear> = (value, at) => {
  const from = record(value, at);
  if (from.attempt === undefined) return holdKey(value, at);
  const state = attemptState(from.state, `${at}.state`);
  return {
    ...attemptKey(value, at), ...(state === undefined ? {} : { state }),
    ...(from.hold === undefined ? {} : { hold: text(from.hold, `${at}.hold`) }),
  };
};

export const decision: Parse<Decision> = (value, at) => {
  const { seen, ...decided } = object({
    message: text, session: text, attempt: text, action: oneOf("read", "resend", "release"), seen: optional(count),
  })(value, at);
  return seen === undefined ? decided : { ...decided, seen };
};

const activeHold: Parse<ActiveHold> = (value, at) => {
  const { state, key } = record(value, at);
  switch (oneOf("dirty", "submitted", "held")(state, `${at}.state`)) {
    case "dirty": return { state: "dirty", key: attemptKey(key, `${at}.key`) };
    case "submitted": return { state: "submitted", key: attemptKey(key, `${at}.key`) };
    case "held": return { state: "held", key: holdKey(key, `${at}.key`) };
  }
};

const busyState = oneOf<BusyState>(
  "rex_unavailable", "closing", "starting", "working", "blocked", "typing", "submitted", "dirty", "held", "composer",
  "unconfirmed");

const deliveryResult: Parse<DeliveryResult> = (value, at) => {
  const { type, state } = record(value, at);
  const kind = oneOf("delivered", "busy", "session_ended")(type, `${at}.type`);
  return kind === "busy" ? { type: kind, state: busyState(state, `${at}.state`) } : { type: kind };
};

const stopResult = oneOf<StopResult>("sent", "uncertain", "already_over", "lost", "blocked", "unavailable");

const hostResult: Parse<HostResult> = (value, at) => {
  const { type, reason } = record(value, at);
  const kind = oneOf("ok", "failed")(type, `${at}.type`);
  return kind === "ok" ? { type: kind } : { type: kind, reason: text(reason, `${at}.reason`) };
};

/** Up to the last minute of the year 9999. ono-otp rounds up to the minute, and writes four digits for the year. */
const isTime = (value: unknown): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0 && value <= 253_402_300_740;

/**
 * A newer onod can know more kinds. Malformed would close the connection of the whole host, so a kind that is not known
 * is "other", and a time that is none is left out.
 */
const failureCause: Parse<FailureCause> = value => {
  if (!isRecord(value)) return { type: "other" };
  const { type, resets_at } = value;
  switch (type) {
    case "usage_limit": return { type, ...(isTime(resets_at) && { resets_at }) };
    case "auth":
    case "overloaded":
    case "connection": return { type };
    default: return { type: "other" };
  }
};

const REPORT_STATES: readonly ReportState[] = ["done", "blocked", "failed"];
/** In Unicode scalar values. */
const SUMMARY_LENGTH = 300;
/** Control characters, unpaired surrogates, and characters that change the direction of a text. */
const UNSAFE = /[\p{Cc}\p{Cs}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u;
const BLANK = /^\p{White_Space}*$/u;

/**
 * What a report may say (RFD 0013, section 3), or null. It ends up in the prompt of an agent. onod has checked the same, but a
 * host can be older, or not be onod. Both have to agree on specs/report-summaries.json.
 */
function summaryOf(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const line = value.replace(/[\t\n\r\u2028\u2029]+/g, " ");
  return UNSAFE.test(line) || BLANK.test(line) || [...line].length > SUMMARY_LENGTH ? null : line;
}

/**
 * Malformed would close the connection of the whole host, and it would send the same event again. So one that must not be kept
 * becomes an event without meaning, as onod does for an older worker: the end of a block that nobody knows.
 */
const reported: Parse<Lifecycle> = (value, at) => {
  const from = record(value, at);
  const turn = text(from.turn, `${at}.turn`);
  const state = REPORT_STATES.find(known => known === from.state);
  const summary = summaryOf(from.summary);
  if (state === undefined || summary === null) return { type: "unblocked", record: "ono-worker/reported" };
  return { type: "reported", turn, state, summary };
};

const lifecycle: Parse<Lifecycle> = (value, at) => {
  const from = record(value, at);
  const type = oneOf("ready", "working", "resting", "continued", "blocked", "unblocked", "turn_ended", "failure_explained", "subagents_ended",
    "reported", "gap", "ended")(from.type, `${at}.type`);
  switch (type) {
    case "ready":
    case "gap":
    case "working": return { type };
    case "blocked": return { type, ...object({ on: text, record: nullable(text) })(value, at) };
    case "unblocked": return { type, ...object({ record: nullable(text) })(value, at) };
    case "continued":
    case "resting": return { type, ...object({ turn: text })(value, at) };
    case "turn_ended": return { type, ...object({
      turn: text,
      outcome: oneOf("completed", "errored", "interrupted", "unknown"),
      subagents: (left: unknown, where: string) => left === "unknown" ? left : count(left, where),
      asked: flag,
    })(value, at), ...(from.cause !== undefined && { cause: failureCause(from.cause, `${at}.cause`) }) };
    case "reported": return reported(value, at);
    case "failure_explained": return { type, ...object({ turn: text, cause: failureCause })(value, at) };
    case "subagents_ended": return { type, ...object({ turn: text, outcome: oneOf("finished", "unknown") })(value, at) };
    case "ended": return { type, ...object({
      reason: oneOf("normal", "crashed", "host_rebooted"), stranded: flag, evidence: nullable(evidence),
    })(value, at) };
  }
};

const evidence: Parse<{ exit_code: number } | { signal: string }> = (value, at) =>
  isRecord(value) && "signal" in value ? object({ signal: text })(value, at) : object({ exit_code: integer })(value, at);

const foundAgent = object<FoundAgent>({
  session: text, harness: oneOf<Harness>("claude", "codex", "agy", "pi"), workspace: nullable(text), label: nullable(text),
});

const written = object<Written>({ session: text, quietSeconds: count });

const event = object<Event>({ id: text, session: text, sequence: count, event: lifecycle });

export const answer: Parse<Answer> = (value, at) => {
  const { action, content } = record(value, at);
  return {
    action: oneOf("accept", "decline", "cancel")(action, `${at}.action`),
    ...(content === undefined ? {} : { content: record(content, `${at}.content`) }),
  };
};

const wanted: Parse<Wanted> = (value, at) => {
  const tool = oneOf("projects_get", "agents_get", "agents_submission")(record(value, at).tool, `${at}.tool`);
  switch (tool) {
    case "projects_get": return { tool };
    case "agents_get": return { tool, ...object({ agentId: text })(value, at) };
    case "agents_submission": return { tool, ...object({ agentId: text, submissionId: text })(value, at) };
  }
};

export function parseHostMessage(source: string): HostMessage {
  const value = json(source);
  const from = record(value, "message");
  const at = "message";
  switch (from.type) {
    case "event": return { type: from.type, event: event(from.event, "event") };
    case "reply": return { type: from.type, ...object({ key: unresolved, result: deliveryResult })(value, at) };
    case "unresolved": return { type: from.type, key: unresolved(from.key, "key") };
    case "settled":
    case "confirmed": return { type: from.type, ...object({ key: unresolved, gateOpen: flag })(value, at) };
    case "cleared": return { type: from.type, ...object({ key: clear, gateOpen: flag })(value, at) };
    case "clear_failed": return { type: from.type, key: clear(from.key, "key") };
    case "taken": return { type: from.type, key: unresolved(from.key, "key") };
    case "composer_refusal": return { type: from.type, ...object({ session: text, refused: flag })(value, at) };
    case "composer_refusals": return { type: from.type, ...object({ host: text, sessions: list(text) })(value, at) };
    case "received": return { type: from.type, ...object({ session: text, record: text })(value, at) };
    case "turn_linked": return { type: from.type, ...object({ key: unresolved, turn: text })(value, at) };
    case "stop_result": return { type: from.type, ...object({
      stop: object({ session: text, turn: text }), result: stopResult,
    })(value, at) };
    case "tab_holds": return { type: from.type, ...object({ host: text, holds: list(activeHold) })(value, at) };
    case "tab_hold": return from.state === "freed"
      ? { type: from.type, state: from.state, key: clear(from.key, "key") } : { type: from.type, ...activeHold(value, at) };
    case "host_result": return { type: from.type, ...object({ request: text, session: text, result: hostResult })(value, at) };
    case "renamed": return { type: from.type, ...object({ session: text, count, label: nullable(text) })(value, at) };
    case "found": return { type: from.type, ...object({ host: text, agents: list(foundAgent) })(value, at) };
    case "activity": return { type: from.type, ...object({ host: text, sessions: list(written) })(value, at) };
    case "adopt": return { type: from.type, ...object({
      request: text, session: text, name: nullable(text), emoji: nullable(text),
    })(value, at) };
    case "ask_unresolved": return { type: from.type, ...object({ request: text, session: text })(value, at) };
    case "decide": return { type: from.type, ...object({ request: text, decision })(value, at) };
    case "restart": return { type: from.type, ...object({ request: text, session: text, apply: flag })(value, at) };
    case "role_change": return { type: from.type, ...object({ request: text, session: text, project: text, change })(value, at) };
    case "inbox": return { type: from.type, ...object({ request: text, session: text, project: text, query })(value, at) };
    case "look_up": return { type: from.type, ...object({
      request: text, session: text, project: text, wanted: atMost(MOST_LOOK_UPS, wanted),
    })(value, at) };
    case "elicit_result": return { type: from.type, ...object({ request: text, answer })(value, at) };
    default: throw new Malformed(`unknown message type ${JSON.stringify(from.type)}`);
  }
}

/**
 * The sessions a message speaks for. A host may only name its own. ono-otp filters the lists of a whole host,
 * adopt, ask_unresolved and decide answer with an error, since a person can mistype a session, and look_up answers null.
 */
export function sessionsOf(message: HostMessage): readonly string[] {
  switch (message.type) {
    case "event": return [message.event.session];
    case "stop_result": return [message.stop.session];
    case "received":
    case "composer_refusal":
    case "renamed":
    case "host_result": return [message.session];
    case "composer_refusals":
    case "tab_holds":
    case "found":
    case "activity":
    case "adopt":
    case "ask_unresolved":
    case "decide":
    case "restart":
    case "role_change":
    case "inbox":
    case "look_up":
    case "elicit_result": return [];
    default: return [message.key.session];
  }
}
