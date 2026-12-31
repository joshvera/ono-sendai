// Only on the authenticated host connection, never on a public MCP route.
import type { CommandResponse, InboxAnswer, InboxQuery, InboxWrite, Input, Result, State } from "ono-otp/contract";
import { read } from "ono-otp/inbox";
import { list, Malformed, object, oneOf, record, text, type Parse } from "#worker/parse";

export type InboxMessage = {
  type: "inbox"; request: string; session: string; project: string; query: InboxQuery | null;
};

const digest: Parse<string> = (value, at) => {
  const s = text(value, at);
  if (!/^[a-f0-9]{64}$/.test(s)) throw new Malformed(at);
  return s;
};

const challenges = list(digest);
const deliveries = list(digest);
const verdicts = list(object({ delivery: digest, verdict: oneOf("taken", "sent_back") }));

function parseWrite(value: unknown, at: string): InboxWrite {
  const from = record(value, at);
  const kind = from.kind;
  const against = { head: digest, challenges };
  switch (kind) {
    case "offer": return { kind, ...object({ as: text, home: text })(from, at) };
    case "accept": case "decline": case "amend": return { kind, ...object(against)(from, at) };
    case "result": return { kind, ...object({ ...against, deliveries, offer: digest })(from, at) };
    case "close": return { kind, ...object({ ...against, deliveries })(from, at) };
    case "challenge": return { kind, ...object({ as: text, target: digest })(from, at) };
    case "answer": return { kind, challenges: challenges(from.challenges, at) };
    case "decide": return { kind, deliveries: verdicts(from.deliveries, at) };
    case "deliver": return { kind, offer: digest(from.offer, at),
      ...(from.previous !== undefined && { previous: digest(from.previous, at) }) };
    default: throw new Malformed(at);
  }
}

// In particular never silently turn a mixed answer into a valid one.
const write: Parse<InboxWrite> = (value, at) => {
  const parsed = parseWrite(value, at);
  if (Object.keys(record(value, at)).some(k => !Object.hasOwn(parsed, k))) throw new Malformed(at);
  return parsed;
};

export const query: Parse<InboxQuery | null> = (value, at) => {
  try {
    const from = record(value, at);
    const kind = from.kind;
    switch (kind) {
      case "commit": return { kind, ...object({
        task: text, operation: text, digest, first: text, conversation: text, write,
      })(from, at) };
      case "task": return { kind, task: text(from.task, at) };
      case "entry": return { kind, digest: digest(from.digest, at) };
      case "list": return { kind, role: text(from.role, at) };
      default: return null;
    }
  } catch (error) {
    if (error instanceof Malformed) return null;
    throw error;
  }
};

type Apply = (input: Extract<Input, { type: "inbox" }>) => Result<{ response?: CommandResponse }>;

export function answerInbox(state: State, host: string, { session, project, query }: InboxMessage, apply: Apply): InboxAnswer {
  if (!state.hosts.get(host)?.features?.includes("inbox") || !query)
    return { kind: "refused", reason: "Bad or unsupported inbox request." };
  if (query.kind !== "commit") return read(state, host, session, project, query);
  const { first, conversation, task, operation, digest, write } = query;
  const result = apply({ type: "inbox", call: { host, tab: session, project, first, conversation, task, operation, digest, write } });
  if (!result.ok) {
    const why = result.error;
    return { kind: "refused", reason: why.code === "invalid_argument" ? why.reason : why.code };
  }
  const response = result.value.response;
  if (!response || !("receipt" in response)) throw new Error("missing inbox receipt");
  return { kind: "written", digest: response.receipt.digest, position: response.receipt.position };
}
