// Pages of transcripts, which a host reads when somebody asks. They come on a connection of their own, so
// that nothing here can hold up supervision. What they say is passed on and kept nowhere.
import type {
  HistoryEnd, HistoryItem, HistoryProblem, HistoryReader, HistoryRefusal, HistoryReply, HistoryRequest, ToolStatus,
} from "ono-otp/contract";
import { flag, json, list, Malformed, nullable, object, oneOf, optional, record, text } from "#worker/parse";
import type { Parse } from "#worker/parse";

/** Longer than onod looks for the end of a turn. */
export const READ_MS = 5_000;
/** onod's own are shorter. */
export const LONGEST_CURSOR = 512;

export type Read = {
  reader: HistoryReader; session: string; turn: string | null; from: HistoryEnd; cursor: string | null; limit: number;
};
export type Page = Omit<Extract<HistoryReply, { type: "page" }>, "type" | "id">;
type Answered = { type: "page"; page: Page } | { type: "problem"; reason: HistoryProblem };

// ─── The tabs of one worker ──────────────────────────────────────────────────

// onod gives each tab its own part of the transcript, and its cursors are hex numbers with a dash between them. In front of one goes
// the place of the tab, with a dot, unless the worker has one tab: then a cursor is onod's own, whatever it says. One without a
// place is about the first tab, since the worker can have got another tab since.
//
// onod's cursors hold what has to stay the same from page to page: the tab, the end and the turn. Between two tabs there is none of
// onod's, so what stands behind the dot there says the same.

/** Where a read goes on: which tab, and onod's own cursor in it. */
export type Place = { tab: number; cursor: string | null };
/** What stays the same from page to page. */
export type Reading = { tabs: readonly string[]; turn: string | null; from: HistoryEnd };

/** Instead of onod's cursor, for a tab that has not been read yet. None of onod's looks like it. */
const unread = (tab: string, from: HistoryEnd) => `${from}-${tab}`;
const isUnread = (own: string) => /^(start|end)-/.test(own);

/** The tab in which a read begins. A turn has the name of its tab in front, and onod says no to one that it does not know. */
export function beginning({ tabs, turn, from }: Reading): number {
  if (turn !== null) return Math.max(0, tabs.findIndex(tab => turn.startsWith(`${tab}:`)));
  return from === "end" ? tabs.length - 1 : 0;
}

/** Null if the cursor is of another read. Whether one of onod's own is, onod says. */
export function placeIn(cursor: string, reading: Reading): Place | null {
  const { tabs, turn, from } = reading;
  if (tabs.length === 1) return { tab: 0, cursor };
  const [, place = "0", own = cursor] = /^(\d+)\.(.+)$/s.exec(cursor) ?? [];
  const tab = Number(place);
  const name = tabs[tab];
  if (name === undefined || (turn !== null && tab !== beginning(reading))) return null;
  if (!isUnread(own)) return { tab, cursor: own };
  return turn === null && own === unread(name, from) ? { tab, cursor: null } : null;
}

/** Where to go after this tab, or null at the end. A turn is all in one tab. */
export function following({ tabs, turn, from }: Reading, tab: number): Place | null {
  const next = from === "end" ? tab - 1 : tab + 1;
  return turn !== null || tabs[next] === undefined ? null : { tab: next, cursor: null };
}

/** After a page of this tab that ended with onod's own cursor, or with none. */
export function nextCursor(own: string | null, tab: number, reading: Reading): string | null {
  const { tabs, from } = reading;
  if (own !== null) return tabs.length === 1 ? own : `${tab}.${own}`;
  const next = following(reading, tab);
  const name = next && tabs[next.tab];
  return next && name ? `${next.tab}.${unread(name, from)}` : null;
}

// ─── Requests ────────────────────────────────────────────────────────────────

/** What the hosts were asked for and have not answered. Lost with its connection, never sent again. */
export class Reads {
  readonly #waiting = new Map<string, { host: string; done: (answered: Answered) => void }>();

  async ask(host: string, read: Read, send: (request: HistoryRequest) => void): Promise<Answered> {
    const id = crypto.randomUUID();
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await new Promise<Answered>(done => {
        this.#waiting.set(id, { host, done });
        timer = setTimeout(() => done({ type: "problem", reason: "timeout" }), READ_MS);
        send({ type: "read", id, ...read });
      });
    } finally {
      clearTimeout(timer);
      this.#waiting.delete(id);
    }
  }

  /** Only what this host was asked counts. A late answer has nobody waiting. */
  answer(host: string, reply: Exclude<HistoryReply, { type: "hello" }>): void {
    const asked = this.#waiting.get(reply.id);
    if (asked?.host !== host) return;
    if (reply.type === "refuse") return asked.done({ type: "problem", reason: reply.reason });
    const { items, cursor, partial, rewound } = reply;
    asked.done({ type: "page", page: { items, cursor, partial, rewound } });
  }

  /** The connection that they were asked on is gone. */
  drop(host: string): void {
    for (const asked of this.#waiting.values()) {
      if (asked.host === host) asked.done({ type: "problem", reason: "offline" });
    }
  }
}

const refusal = oneOf<HistoryRefusal>(
  "busy", "pending", "turn_unmapped", "stale_cursor", "denied", "unsupported", "too_large");
const words = object<{ text: string; truncated: boolean }>({ text, truncated: flag });
const tool = object<{ name: string; status: ToolStatus }>({ name: text, status: oneOf("ok", "error", "unknown") });

const item: Parse<HistoryItem> = (value, at) => {
  const known = object({ id: text, turn: nullable(text), message: nullable(text) })(value, at);
  const kind = oneOf("user", "assistant", "tool")(record(value, at).kind, `${at}.kind`);
  return kind === "tool" ? { ...known, kind, ...tool(value, at) } : { ...known, kind, ...words(value, at) };
};

export function parseHistoryReply(source: string): HistoryReply {
  const value = json(source);
  const at = "message";
  const { type } = record(value, at);
  switch (type) {
    case "hello": return { type, ...object({ viewer: flag, mcp: flag })(value, at) };
    case "page": {
      const page = object({ id: text, items: list(item), cursor: nullable(text), partial: flag, rewound: optional(flag) })(value, at);
      return { type, ...page, rewound: page.rewound ?? false };
    }
    case "refuse": return { type, ...object({ id: text, reason: refusal })(value, at) };
    default: throw new Malformed("unknown message type");
  }
}
