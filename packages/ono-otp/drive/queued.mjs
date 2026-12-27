// Drives specs/queued-reason.spock. onod, its tabs and the connections belong to the driver. What is queued, out or said is
// read from ono-otp's state.
import { waitsOn } from "#otp/queued";
import { completed, World } from "./world.ts";

const WHO = ["First", "Second"];
const HOSTS = { First: "h1", Second: "h2" };
/** As an onod of today, which reports the holds of its tabs by itself. */
const FEATURES = ["recovery"];
/** What onod calls the hold of each tab here. An attempt's hold names an attempt that nothing else knows. */
const HOLDS = {
  First: { state: "dirty", key: { attempt: "typed" } },
  Second: { state: "held", key: { hold: "person" } },
};
const SAID = {
  vacant: "Vacant", host_offline: "HostOffline", sending: "Sending", turn: "Turn", unconfirmed: "Unconfirmed",
  tab_held: "TabHeld", composer: "Composer", starting: "Starting", nothing_known: "NothingKnown",
};
const some = value => value === null ? "None" : { Some: value };

export function queuedReason({ hasTrouble, hasHolds, hasOwn, hasDoubt }) {
  const w = new World();
  // Nothing here is a matter of time.
  w.tick = 1;
  for (const host of Object.values(HOSTS)) w.online(host, FEATURES);
  const project = w.project("p");
  const tabs = { First: w.open(project, HOSTS.First), Second: w.open(project, HOSTS.Second) };
  w.promote(project, tabs.First);

  let events = 0;
  const turns = { First: null, Second: null };
  /** The tab that p was sent to, and the one that it is for alone. */
  let asked = null, alone = null;
  const input = value => w.must(value);
  const command = (name, args) => input({ type: "command", command: { name, args } });
  const hears = (name, event) => input({ type: "event", event: w.event(tabs[name], `e${++events}`, event) });
  /** No signal of a tab is mail for the role. Whoever loses the role is supervised by it again. */
  const unwatch = () => {
    for (const name of WHO) command("agents_unsupervise", { worker: tabs[name] });
  };
  unwatch();
  // First has had a turn. Second has said nothing yet.
  hears("First", { type: "working" });
  hears("First", completed(`e${events}`));

  const session = name => w.state.sessions.get(tabs[name]);
  const nameOf = id => WHO.find(name => tabs[name] === id) ?? null;
  const holder = () => {
    const { orchestrator } = w.state.projects.get(project);
    return orchestrator === "vacant" ? null : nameOf(orchestrator.session);
  };
  const isOnline = name => w.state.hosts.get(HOSTS[name]).online;
  const connection = (name, online) => input({ type: "connection", host: { id: HOSTS[name], online, features: FEATURES } });
  const submission = requestId => [...w.state.submissions].find(([, item]) => item.requestId === requestId);
  const attempt = (requestId, name) => w.state.inFlight
    .find(({ key }) => key.message === submission(requestId)?.[0] && key.session === tabs[name]);
  const mail = requestId => {
    const item = submission(requestId)?.[1];
    if (!item) return "Unsent";
    if (item.status === "unconfirmed") return { Undecided: nameOf(item.key.session) };
    return item.status === "queued" ? "Queued" : "Over";
  };
  const isDeciding = name => w.state.pendingSettles.some(key => key.session === tabs[name]);
  const isHeld = name => w.state.uncleared.some(({ key }) => key.session === tabs[name]);
  const hasText = name => w.state.refusals.has(tabs[name]);
  const hold = name => ({ state: HOLDS[name].state, key: { session: tabs[name], ...HOLDS[name].key } });
  const prompt = (name, requestId) => command("agents_prompt", { agentId: tabs[name], requestId, text: requestId });

  /** The reason. One whose turn, place in the line or hold is not that of the tab is no answer that the model ever gives. */
  function said() {
    const answer = asked === null ? null : waitsOn(w.state, tabs[asked], "p");
    if (answer === null) return "NotQueued";
    const reader = alone ?? holder();
    if (answer.reason === "turn") {
      const isAhead = mail("earlier") === "Queued" && holder() === reader && !attempt("earlier", reader);
      if (answer.turn !== turns[reader] || answer.ahead !== Number(isAhead)) return "NotQueued";
    }
    if (answer.reason === "tab_held" && answer.hold !== HOLDS[reader].state) return "NotQueued";
    return SAID[answer.reason];
  }

  const steps = {
    disconnects(name) {
      if (!hasTrouble || !isOnline(name)) return false;
      connection(name, false);
    },
    reconnects(name) {
      if (isOnline(name)) return false;
      connection(name, true);
    },
    turn_starts(name) {
      if (!isOnline(name) || turns[name] !== null) return false;
      hears(name, { type: "working" });
      turns[name] = `e${events}`;
    },
    turn_ends(name) {
      if (!isOnline(name) || turns[name] === null) return false;
      hears(name, completed(turns[name]));
      turns[name] = null;
    },
    tab_is_ready(name) {
      if (!isOnline(name) || turns[name] !== null || session(name).ready) return false;
      if (isHeld(name) || hasText(name) || isDeciding(name)) return false;
      hears(name, { type: "ready" });
    },
    earlier_comes() {
      if (holder() === null || mail("earlier") !== "Unsent" || mail("p") !== "Unsent") return false;
      prompt(holder(), "earlier");
    },
    prompt_comes(name) {
      if (mail("p") !== "Unsent" || (holder() !== name && !hasOwn)) return false;
      alone = holder() === name ? null : name;
      asked = name;
      prompt(name, "p");
    },
    is_delivered(what, name) {
      const out = attempt(what === "Earlier" ? "earlier" : "p", name);
      if (!isOnline(name) || !out || out.refused) return false;
      // In a turn onod tells of the delivery by the link to it, which is an answer as well.
      input(turns[name] === null ? { type: "reply", key: out.key, result: { type: "delivered" } }
        : { type: "turn_linked", key: out.key, turn: turns[name] });
    },
    is_refused(name) {
      const out = attempt("p", name);
      if (!isOnline(name) || !out || out.refused) return false;
      input({ type: "reply", key: out.key, result: { type: "busy", state: "rex_unavailable" } });
    },
    earlier_is_given_up(name) {
      const out = attempt("earlier", name);
      if (!hasDoubt || !isOnline(name) || !out) return false;
      input({ type: "unresolved", key: out.key });
    },
    person_decides(read) {
      const [undecided] = w.state.unresolved;
      if (!undecided) return false;
      input({ type: "settle", settle: { ...undecided.key, action: read ? "read" : "resend" } });
    },
    onod_answers(name, frees) {
      const decided = w.state.pendingSettles.filter(key => key.session === tabs[name]);
      if (!isOnline(name) || decided.length === 0) return false;
      if (frees && (turns[name] !== null || isHeld(name) || hasText(name))) return false;
      // The last answer says how the tab is now.
      decided.forEach(({ action: _action, ...key }, at) =>
        input({ type: "settled", key, gateOpen: frees && at === decided.length - 1 }));
    },
    tab_is_held(name) {
      if (!hasHolds || !isOnline(name) || isHeld(name) || session(name).ready) return false;
      input({ type: "tab_hold", ...hold(name) });
    },
    tab_is_cleared(name) {
      if (!isOnline(name) || !isHeld(name)) return false;
      input({ type: "tab_hold", state: "freed", key: hold(name).key });
    },
    composer_is_refused(name) {
      if (!hasHolds || !isOnline(name) || hasText(name) || session(name).ready) return false;
      input({ type: "composer_refusal", session: tabs[name], refused: true });
    },
    composer_is_empty(name) {
      if (!isOnline(name) || !hasText(name)) return false;
      input({ type: "composer_refusal", session: tabs[name], refused: false });
    },
    role_goes_to(name) {
      if (holder() === name) return false;
      w.promote(project, tabs[name]);
      unwatch();
    },
    role_is_vacated() {
      const old = holder();
      if (old === null) return false;
      // Whoever leaves the project leaves the role, and nothing else about its tab changes.
      command("projects_move", { sessions: [tabs[old]], projectId: null });
      command("projects_move", { sessions: [tabs[old]], projectId: project });
      unwatch();
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(action);
      return steps[action](...args) !== false;
    },
    snapshot: () => ({
      holder: some(holder()),
      online: WHO.filter(isOnline),
      ready: WHO.filter(name => session(name).ready),
      turn: WHO.filter(name => turns[name] !== null),
      started: session("Second").sequence > 0,
      earlier: mail("earlier"),
      p: mail("p"),
      alone: some(alone),
      before: WHO.filter(name => attempt("earlier", name)),
      tries: WHO.map(name => [name, attempt("p", name) ? attempt("p", name).refused ? "Refused" : "Out" : "NotOut"]),
      deciding: WHO.filter(isDeciding),
      hold: WHO.filter(isHeld),
      composer: WHO.filter(hasText),
      said: said(),
    }),
  };
}
