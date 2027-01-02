// The built page, the real worker and its storage. This drive is onod, and holds back what the page is given.
import { createInterface } from "node:readline";
import { EventParser } from "../src/sse.ts";
import { built, Page } from "../test/support/page.mjs";
import { patching } from "../../ono-worker/test/support/breaking.mjs";
import { acknowledged, bundled, eventually, team } from "../../ono-worker/test/support/worker.mjs";

const COUNTS = `  draft.next.clearSeqs = new Map(draft.next.clearSeqs).set(session, (draft.next.clearSeqs.get(session) ?? 0) + 1);\n`;
const KEY = "[clear, clearSeq]";
const MEANT = "return clear.attempt !== undefined && attempt !== undefined ? names(clear, attempt) : holds.some(hold => names(clear, hold));";
const IN_THE_TAB = `if ("attempt" in key && session && hasTab(session)
        && draft.next.uncleared.some(hold => hold.state === "dirty" && names(key, hold))) {`;
/** Each breaks one rule, in the page or in the worker. */
const faults = {
  the_key_is_the_clear: { page: [["ono-web/src/ui/tabs.tsx", KEY, "clear"]] },
  the_key_has_failed: { page: [["ono-web/src/ui/tabs.tsx", KEY, "[clear, failed]"]] },
  the_key_is_the_count: { page: [["ono-web/src/ui/tabs.tsx", KEY, "clearSeq"]] },
  the_page_drops_the_count: { page: [["ono-web/src/wire.ts", "found === undefined ? 0 : count(found, where)", "0"]] },
  sent_is_not_said: { page: [["ono-web/src/ui/decision.tsx", `outcome.type === "done" ? { type: "sent" }`, `outcome.type === "done" ? { type: "idle" }`]] },
  nothing_is_counted: { worker: [["ono-otp/src/host.ts", COUNTS, ""]] },
  a_failure_is_counted: { worker: [
    ["ono-otp/src/host.ts", COUNTS, ""],
    ["ono-otp/src/host.ts", IN_THE_TAB, `${COUNTS.trim().replaceAll("session", "key.session")}\n      ${IN_THE_TAB}`],
  ] },
  one_count_for_everybody: { worker: [["ono-worker/src/view.ts", "state.clearSeqs.get(id) ?? 0", "[...state.clearSeqs.values()].reduce((a, b) => a + b, 0)"]] },
  any_failure_counts: { worker: [["ono-otp/src/host.ts", IN_THE_TAB, `if ("attempt" in key && session && hasTab(session)) {`]] },
  any_clear_takes_back_the_failure: { worker: [["ono-otp/src/host.ts",
    `if ("attempt" in key && draft.next.failedClears.get(session) === key.attempt) {`, "if (true) {"]] },
  clearing_is_of_the_session: { worker: [["ono-worker/src/view.ts", "isAbout(other, holds)", "other.session === id"]] },
  clearing_is_of_any_part: { worker: [["ono-otp/src/holds.ts", MEANT, "return holds.some(hold => names(clear, hold));"]] },
  clearing_is_of_the_same_kind: { worker: [["ono-otp/src/holds.ts", MEANT,
    "return clear.attempt !== undefined ? attempt !== undefined && names(clear, attempt) : holds.some(hold => names(clear, hold));"]] },
  nothing_is_sent_again: { worker: [["ono-otp/src/host.ts", "for (const clear of draft.next.pendingClears) {", "for (const clear of []) {"]] },
};
/** How many clears the model accepts (the worker itself has no limit), and the hold that the tab begins with. */
const [limit, startHold, fault] = process.argv.slice(2);
if (fault && !faults[fault]) throw new Error("unknown fault " + fault);
const broken = faults[fault] ?? {};
const script = broken.worker ? await bundled("../../src/index.ts", [patching(fault, broken.worker)]) : undefined;
const page = broken.page ? (await built([patching(fault, broken.page)])).script : undefined;

const turn = () => new Promise(resolve => setTimeout(resolve, 0));
/** React renders in a task of its own after the page has heard something. */
const rendered = async () => { for (let n = 0; n < 6; n++) await turn(); };

/** The worker as the page reaches it. Its events and its answer to a clear are kept until they are given. */
class Between {
  frames = [];
  given = null;
  answer = null;
  #cloud;
  #stream = null;
  #read = () => {};
  constructor(cloud) { this.#cloud = cloud; }

  fetch = async (path, init) => {
    const response = await this.#cloud.fetch(path, init);
    if (init.method !== "OPTIONS" && path === "/api/view/stream") return new Response(this.#kept(response.body.getReader()), response);
    if (init.method !== "POST" || path !== "/api/clear") return response;
    const { status, headers } = response;
    const body = await response.text();
    return new Promise((resolve, reject) => {
      this.answer = { status, give: () => resolve(new Response(body, { status, headers })), lose: () => reject(new TypeError("Failed to fetch")) };
    });
  };

  #kept(reader) {
    const events = new EventParser();
    const decoder = new TextDecoder();
    const gather = async () => {
      while (true) {
        const { value, done } = await reader.read();
        if (done) return;
        for (const { event, data } of events.push(decoder.decode(value, { stream: true }))) if (event === "view") this.frames.push(data);
      }
    };
    gather().catch(() => {});
    return new ReadableStream({
      start: controller => { this.#stream = controller; },
      pull: () => this.#read(),
      cancel: () => reader.cancel(),
    }, { highWaterMark: 0 });
  }

  /** All that is kept, in one piece. Done once the page asks for more. */
  async give() {
    const isRead = new Promise(resolve => { this.#read = resolve; });
    this.given = JSON.parse(this.frames.at(-1));
    this.#stream.enqueue(new TextEncoder().encode(this.frames.splice(0).map(data => `event: view\ndata: ${data}\n\n`).join("")));
    await isRead;
  }

  async finish(how) {
    const { answer } = this;
    this.answer = null;
    answer[how]();
    await rendered();
  }
}

const cleanups = [];
async function close() {
  for (const cleanup of cleanups.splice(0).reverse()) await cleanup();
}

async function begin() {
  const t = { after: cleanup => cleanups.push(cleanup) };
  const { worker: cloud, onod, boss, crew: [tab, other] } = await team(t, 2, { script });
  const { session } = tab;
  let since = 0;
  // It answers only when the drive says so.
  tab.clear = () => {};
  const number = id => id === undefined || id === null ? 0 : Number(id.split("-").at(-1));
  const read = ({ attempt, hold, state }) => ({ attempt: number(attempt), hold: number(hold), says_dirty: state === "dirty" });
  const written = ({ attempt, hold, says_dirty }) => ({
    session, ...(attempt ? { attempt: `attempt-${attempt}`, ...(says_dirty ? { state: "dirty" } : {}) } : {}),
    ...(hold ? { hold: `hold-${hold}` } : {}),
  });
  const said = (state, key) => onod.say({ type: "tab_hold", state, key: { session, ...key } });
  /** Everything said before this has been heard, on both sides. */
  const settled = async () => {
    boss.work();
    boss.finish();
    await acknowledged(onod);
  };
  const attemptComes = n => {
    const attempt = `attempt-${n}`;
    tab.gate = { state: "dirty", key: { message: "m", session, attempt } };
    said("dirty", { attempt });
  };
  const attemptGoes = () => {
    const { attempt } = tab.gate.key;
    tab.gate = { state: "free" };
    said("freed", { attempt, state: "dirty" });
  };
  const holdComes = n => said("held", { hold: tab.hold = `hold-${n}` });
  const holdGoes = () => {
    const { hold } = tab;
    tab.hold = null;
    said("freed", { hold });
  };
  const rowOf = view => {
    const found = view.uncleared.find(row => row.session === session);
    return { clear: read(found?.clear ?? {}), clearing: found?.clearing ?? false, failed: found?.failed ?? false, count: found?.clearSeq ?? 0 };
  };
  const isOnline = view => view.hosts.find(({ id }) => id === onod.host).online;
  const clearsHeard = () => onod.heard.slice(since).filter(m => m.type === "clear" && m.clear.session === session).map(m => read(m.clear));
  const unique = keys => [...new Map(keys.map(key => [JSON.stringify(key), key])).values()];

  attemptComes(1);
  if (Number(startHold)) holdComes(Number(startHold));
  other.holdOn();
  await settled();
  const between = new Between(cloud);
  /** Until the worker has sent the view that it would give now. */
  const isSent = () => eventually(async () => between.frames.at(-1) === JSON.stringify(await cloud.view()), "the newest view to be sent");
  const shown = await Page.open(t, { fetch: between.fetch }, { path: "/tabs", script: page });
  await isSent();
  await between.give();
  const row = () => shown.row(tab.agentId) ?? shown.row("worker1");
  await eventually(row, "the tab's row");

  const seen = () => {
    const found = row();
    if (!found) return { step: "NoRow", says_failed: false, attempt: 0, hold: 0 };
    const status = found.querySelector(".decision[role=status]")?.textContent;
    const boxes = [...found.querySelectorAll("input[type=checkbox]")];
    const alert = found.querySelector(".decision [role=alert]")?.textContent;
    const step = status?.startsWith("Will be cleared once") ? "Waits"
      : status !== undefined ? { "Clearing…": "Clearing", "Sending…": "Sends", "Sent.": "Sent" }[status]
      : boxes.length > 0 ? { Asks: boxes.every(box => box.checked) }
      : alert !== undefined ? (alert.startsWith("No answer from the worker.") ? "HasNoAnswer" : "WasRefused")
      : shown.find("Clear", found)?.disabled === false ? "Offers" : `unknown: ${found.textContent}`;
    const facts = [...found.querySelectorAll(".facts code")].map(({ textContent }) => textContent);
    return {
      step, says_failed: [...found.querySelectorAll(".problem:not([role=alert])")].some(p => p.textContent.startsWith("The last clear could not")),
      attempt: number(facts.find(id => id.startsWith("attempt-"))), hold: number(facts.find(id => id.startsWith("hold-"))),
    };
  };
  const click = async element => { element.click(); await rendered(); };

  return {
    async step(action, [asked, other_part]) {
      const view = await cloud.view();
      const now = rowOf(view);
      const online = isOnline(view);
      const { step } = seen();
      const isAsking = typeof step === "object";
      const stored = async () => (await cloud.stored("pendingClears")).filter(clear => clear.session === session).map(read);
      const isIn = (keys, asked) => keys.some(key => JSON.stringify(key) === JSON.stringify(read(written(asked))));
      const tabHas = now.clear;
      const asks = async () => (await counts(session)) < Number(limit);
      switch (action) {
        case "asks_first":
          if (!["Offers", "WasRefused", "HasNoAnswer"].includes(step)) return false;
          await click(shown.find("Clear", row()));
          break;
        case "ticks":
          if (!isAsking || step.Asks) return false;
          for (const box of row().querySelectorAll("input[type=checkbox]")) if (!box.checked) await click(box);
          break;
        case "confirms":
          if (!isAsking || !step.Asks || between.answer || !await asks()) return false;
          await click(row().querySelector(".asking button.primary"));
          await eventually(() => between.answer, "the worker's answer");
          if (online) await settled();
          break;
        case "answer_arrives":
        case "answer_is_lost":
          if (!between.answer) return false;
          await between.finish(action === "answer_arrives" ? "give" : "lose");
          break;
        case "view_arrives":
          if (JSON.stringify([rowOf(between.given), isOnline(between.given)]) === JSON.stringify([now, online])) return false;
          await isSent();
          await between.give();
          await rendered();
          break;
        case "another_page_clears": {
          const [attempt, hold] = [asked, other_part];
          const isThere = (attempt || hold) && (!attempt || attempt === tabHas.attempt) && (!hold || hold === tabHas.hold);
          if (!isThere || !await asks()) return false;
          const [status] = await cloud.post("/api/clear", written({ attempt, hold, says_dirty: tabHas.says_dirty }));
          if (status !== 200) throw new Error(`the clear was refused: ${status}`);
          if (online) await settled();
          break;
        }
        case "another_tab_is_cleared": {
          if (!online || other.hold === null) return false;
          const [status] = await cloud.post("/api/clear", { session: other.session, hold: other.hold });
          if (status !== 200) throw new Error(`the other clear was refused: ${status}`);
          await settled();
          break;
        }
        case "clear_works":
          if (!online || !isIn(await stored(), asked)) return false;
          // onod says what has changed before it answers.
          if (asked.attempt && asked.attempt === tabHas.attempt) attemptGoes();
          if (asked.hold && asked.hold === tabHas.hold) holdGoes();
          onod.say({ type: "cleared", key: written(asked), gateOpen: tab.isOpen });
          await settled();
          break;
        case "clear_fails":
          if (!online || !isIn(clearsHeard(), asked)) return false;
          onod.say({ type: "clear_failed", key: written(asked) });
          await settled();
          break;
        case "attempt_goes":
        case "hold_goes":
          if (!online || !(action === "hold_goes" ? tabHas.hold : tabHas.attempt)) return false;
          (action === "hold_goes" ? holdGoes : attemptGoes)();
          await settled();
          break;
        case "attempt_comes":
        case "hold_comes":
          if (!online || (action === "hold_comes" ? tabHas.hold : tabHas.attempt)) return false;
          (action === "hold_comes" ? holdComes : attemptComes)(asked);
          await settled();
          break;
        case "connection_drops":
          if (!online) return false;
          since = onod.heard.length;
          await cloud.disconnect(onod);
          break;
        case "connection_returns":
          if (online) return false;
          if (asked) Object.assign(tab, { gate: { state: "free" }, hold: null });
          since = onod.heard.length;
          await cloud.connect(onod);
          await settled();
          break;
        default: throw new Error("unknown action " + action);
      }
      return true;
    },
    async snapshot() {
      const view = await cloud.view();
      const [failed] = (await cloud.everything()).filter(({ field, key }) => field === "failedClears" && key === session);
      return {
        now: rowOf(view), online: isOnline(view),
        pending: (await cloud.stored("pendingClears")).filter(clear => clear.session === session).map(read),
        failed: number(failed && JSON.parse(failed.value)), count: await counts(session), elsewhere: await counts(other.session),
        heard: isOnline(view) ? unique(clearsHeard()) : [], given: rowOf(between.given), given_online: isOnline(between.given),
        answer: between.answer === null ? "NoRequest" : { 200: "Done", 409: "Refused" }[between.answer.status], page: seen(),
      };
    },
  };

  async function counts(id) {
    const found = (await cloud.everything()).find(({ field, key }) => field === "clearSeqs" && key === id);
    return found ? JSON.parse(found.value) : 0;
  }
}

let run;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const request = JSON.parse(line);
    if (request.op === "quit") break;
    let outcome;
    if (request.op === "reset") {
      await close();
      run = await begin();
    } else outcome = await run.step(request.action.split("::").pop(), request.args ?? []) ? "took" : "refused";
    console.log(JSON.stringify({ outcome, state: await run.snapshot() }));
  }
} finally {
  await close();
}
