// Drives specs/queued-reason.spock. onod, its tab and the connection belong to the driver. What is queued, out or said is
// read from ono-otp's state.
import { waitsOn } from "#otp/queued";
import { completed, World } from "./world.ts";

const SAID = {
  vacant: "Vacant", host_offline: "HostOffline", sending: "Sending", turn: "Turn", unconfirmed: "Unconfirmed",
  tab_held: "TabHeld", composer: "Composer", mail: "MailFirst", refused: "Refused", nothing_known: "NothingKnown",
};
const some = value => value === null ? "None" : { Some: value };

export function queuedReason({ hasTrouble, hasRoles, hasHolds, hasNews }) {
  const w = new World();
  // The worker is on a host of its own, which stays online.
  w.online("h");
  w.online("h2");
  const project = w.project("p");
  const tab = w.open(project);
  const worker = w.open(project, "h2");
  w.promote(project, tab);

  let events = 0, turn = null, freed = false, news = null;
  const input = value => w.must(value);
  const command = (name, args) => input({ type: "command", command: { name, args } });
  const hears = (session, event) => input({ type: "event", event: w.event(session, `e${++events}`, event) });
  const unwatch = () => command("agents_unsupervise", { worker: tab });
  unwatch();
  // Both have had a turn, so neither is starting.
  for (const session of [tab, worker]) {
    hears(session, { type: "working" });
    hears(session, completed(`e${events}`));
  }
  const takeWakes = () => {
    hears(tab, { type: "ready" });
    for (const { key } of w.state.inFlight) input({ type: "reply", key, result: { type: "delivered" } });
    hears(tab, { type: "working" });
    hears(tab, completed(`e${events}`));
  };
  // The role has read of the worker's turn, and the tab has had one of its own.
  takeWakes();
  hears(worker, { type: "working" });
  let workerTurn = `e${events}`;

  const session = () => w.state.sessions.get(tab);
  const holder = () => w.state.projects.get(project).orchestrator !== "vacant";
  const isOnline = () => w.state.hosts.get("h").online;
  const submission = requestId => [...w.state.submissions].find(([, item]) => item.requestId === requestId);
  const attempt = requestId => w.state.inFlight.find(({ key }) => key.message === submission(requestId)?.[0]);
  const wake = () => w.state.inFlight.find(({ mail }) => mail.source.type === "wake");
  const mail = requestId => {
    const status = submission(requestId)?.[1].status;
    if (status === undefined) return "Unsent";
    if (status === "unconfirmed") return "Unconfirmed";
    if (status !== "queued") return "Over";
    const out = attempt(requestId);
    return out ? out.refused ? "Refused" : "Typed" : "Queued";
  };
  const isTyped = () => mail("earlier") === "Typed" || mail("p") === "Typed" || wake() !== undefined;
  const hasNewsWaiting = () => w.state.mailbox.some(({ source }) => source.type === "signal");
  const isDeciding = () => w.state.pendingSettles.length > 0;
  const isHeld = () => w.state.uncleared.length > 0;
  const hasComposer = () => w.state.refusals.has(tab);
  const prompt = requestId => command("agents_prompt", { agentId: tab, requestId, text: requestId });
  const key = requestId => attempt(requestId).key;
  const decided = () => w.state.pendingSettles[0];

  /** The reason, and that what comes with it is so. */
  function said() {
    if (!submission("p")) return "NotQueued";
    const answer = waitsOn(w.state, tab, "p", w.clock);
    if (answer === null) return "NotQueued";
    if (answer.reason === "turn") {
      const ahead = ["Queued", "Refused"].includes(mail("earlier")) ? 1 : 0;
      if (answer.turn !== session().activeTurn || answer.ahead !== ahead) throw new Error(`not this turn: ${JSON.stringify(answer)}`);
    }
    if (answer.reason === "tab_held" && answer.hold !== "dirty") throw new Error(`not this hold: ${answer.hold}`);
    return SAID[answer.reason];
  }

  const steps = {
    disconnects() {
      if (!hasTrouble || !isOnline()) return false;
      input({ type: "connection", host: { id: "h", online: false } });
    },
    reconnects() {
      if (isOnline()) return false;
      input({ type: "connection", host: { id: "h", online: true } });
    },
    turn_starts() {
      if (!isOnline() || turn !== null) return false;
      hears(tab, { type: "working" });
      turn = `e${events}`;
    },
    turn_ends(frees) {
      if (!isOnline() || turn === null || (frees && mail("earlier") !== "Unconfirmed")) return false;
      hears(tab, completed(turn));
      turn = null;
      freed ||= frees;
    },
    tab_is_ready() {
      if (!isOnline() || turn !== null || session().ready || isHeld() || hasComposer() || isDeciding() || isTyped()) return false;
      if (mail("earlier") === "Unconfirmed" && !freed) return false;
      hears(tab, { type: "ready" });
    },
    earlier_comes() {
      if (!holder() || mail("earlier") !== "Unsent" || mail("p") !== "Unsent") return false;
      prompt("earlier");
    },
    prompt_comes() {
      if (!holder() || mail("p") !== "Unsent") return false;
      prompt("p");
    },
    news_comes() {
      if (!hasNews || hasNewsWaiting() || wake()) return false;
      news = mail("earlier") === "Unsent" && mail("p") === "Unsent" ? "BeforeBoth" : mail("p") === "Unsent" ? "Between" : "AfterBoth";
      hears(worker, completed(workerTurn));
      hears(worker, { type: "working" });
      workerTurn = `e${events}`;
    },
    is_delivered(what) {
      const out = what === "News" ? wake() : attempt(what === "Earlier" ? "earlier" : "p");
      if (!isOnline() || !out || out.refused) return false;
      input({ type: "reply", key: out.key, result: { type: "delivered" } });
    },
    is_refused(what) {
      const name = what === "Earlier" ? "earlier" : "p";
      if (!isOnline() || what === "News" || mail(name) !== "Typed") return false;
      input({ type: "reply", key: key(name), result: { type: "busy", state: "rex_unavailable" } });
    },
    earlier_is_given_up() {
      if (!isOnline() || !holder() || mail("earlier") !== "Typed") return false;
      input({ type: "unresolved", key: key("earlier") });
      freed = false;
    },
    person_decides(read) {
      if (mail("earlier") !== "Unconfirmed") return false;
      input({ type: "settle", settle: { ...w.state.unresolved[0].key, action: read ? "read" : "resend" } });
      freed = false;
    },
    onod_answers(frees) {
      if (!isOnline() || !isDeciding() || (frees && (turn !== null || isHeld() || isTyped())) || (!frees && !hasHolds)) return false;
      const { action: _action, ...settled } = decided();
      input({ type: "settled", key: settled, gateOpen: frees });
    },
    tab_is_cleared() {
      if (!isOnline() || !isHeld()) return false;
      const [{ state, key: held }] = w.state.uncleared;
      input({ type: "tab_hold", state: "freed", key: { ...held, state } });
    },
    composer_is_refused() {
      if (!hasHolds || !isOnline() || hasComposer() || session().ready) return false;
      input({ type: "composer_refusal", session: tab, refused: true });
    },
    composer_is_empty() {
      if (!isOnline() || !hasComposer()) return false;
      input({ type: "composer_refusal", session: tab, refused: false });
    },
    role_is_vacated() {
      if (!hasRoles || !holder() || wake() || mail("earlier") === "Unconfirmed" || isDeciding()) return false;
      command("projects_move", { sessions: [tab], projectId: null });
      command("projects_move", { sessions: [tab], projectId: project });
      unwatch();
    },
    role_returns() {
      if (holder()) return false;
      w.promote(project, tab);
      unwatch();
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(action);
      return steps[action](...args) !== false;
    },
    snapshot: () => ({
      holder: holder(), online: isOnline(), ready: session().ready, turn: turn !== null,
      p: mail("p"), earlier: mail("earlier"), news: some(hasNewsWaiting() ? news : null), wake: wake() !== undefined,
      freed, deciding: isDeciding(), hold: isHeld(), composer: hasComposer(), said: said(),
    }),
  };
}
