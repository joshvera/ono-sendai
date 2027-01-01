// Drives specs/idle-parking-upkeep.spock. onod, the agent and whoever has the role belong to the driver. All that is shown is read from
// ono-otp's state after the one input of the step, so what that input has left undone shows.
import { tabOf } from "#otp/tabs";
import { answer, change, end, features, finish, pending, read, ready, say, team, worker } from "./parking-world.mjs";

const COMPUTE = { parking: "Parking", parked: "Parked", resuming: "Resuming" };
const CAUSES = { offline: "Offline", composer: "Composer" };
const MAILS = ["m1", "m2"];
const older = features.filter(feature => feature !== "effort");

export function make() {
  const a = team();
  // The role is on another host, so that it hears of a failure while the worker's host is away.
  a.online("desk", features);
  a.orchestrator = a.open(a.projectId, "desk");
  a.promote(a.projectId, a.orchestrator);
  change(a, { requested: { model: "large", effort: "high" } });
  finish(a);
  read(a);
  // Only a failed resume is news here, and the role is told of that without a supervision.
  a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
  a.pass(5);

  const isOnline = () => a.state.hosts.get("h").online;
  const attempt = m => a.state.inFlight.find(({ mail }) => mail.source.type === "prompt" && mail.source.requestId === m);
  const wake = () => a.state.inFlight.find(({ key, mail }) => key.session === a.orchestrator && mail.source.type === "wake");
  const submission = m => [...a.state.submissions.values()].find(({ id }) => id === m);
  const waiting = () => a.state.mailbox.flatMap(({ source, target }) =>
    source.type === "prompt" && target.session === a.worker && !attempt(source.requestId) ? [source.requestId] : []);

  function post(m) {
    const item = submission(m);
    if (!item) return "Unsent";
    if (item.status === "queued") return attempt(m) ? "Out" : waiting().includes(m) ? "Queued" : "Lost";
    return { delivered: "Taken", failed: "Failed", cancelled: "Dropped" }[item.status] ?? item.status;
  }

  function stuck(m) {
    const entry = [...a.state.stuck].find(([message]) => message === "prompt." + JSON.stringify([a.worker, m]))?.[1];
    return entry ? { Some: entry.cause === null ? "Nothing" : CAUSES[entry.cause] ?? entry.cause } : "None";
  }

  /** What onod can say of a tab, which it cannot while a prompt is in it without an answer. */
  const speaks = () => isOnline() && !worker(a).ended && worker(a).compute !== "parked" && !MAILS.some(attempt);
  const isTurn = () => worker(a).activeTurn !== null;
  const isAsking = () => worker(a).blocks.size > 0;

  const steps = {
    somebody_sends: m => !submission(m) && a.prompt(a.worker, m),
    the_park_is_refused() {
      const park = pending(a, "agents_park");
      if (!isOnline() || !park) return false;
      answer(a, park, "a new turn has begun");
    },
    the_tab_closes() {
      if (!isOnline() || worker(a).compute !== "parking") return false;
      end(a);
    },
    the_open_fails() {
      const open = pending(a, "agents_wake");
      if (!isOnline() || worker(a).compute !== "resuming") return false;
      answer(a, open, "no such folder");
    },
    the_new_tab_ends() {
      if (!isOnline() || worker(a).compute !== "resuming") return false;
      end(a, "crashed");
    },
    a_turn_begins() {
      if (!speaks() || isTurn() || isAsking()) return false;
      say(a, { type: "working" });
    },
    it_asks_a_person() {
      if (!speaks() || isAsking() || !(isTurn() || worker(a).compute === "resuming")) return false;
      say(a, { type: "blocked", on: "permission", record: null });
    },
    a_person_answers() {
      if (!speaks() || !isAsking()) return false;
      say(a, { type: "unblocked", record: null });
    },
    a_turn_ends() {
      if (!speaks() || !isTurn() || isAsking()) return false;
      say(a, { type: "turn_ended", turn: worker(a).activeTurn, outcome: "interrupted", subagents: 0, asked: false });
    },
    it_is_ready() {
      if (!speaks() || isTurn() || isAsking() || worker(a).ready) return false;
      ready(a);
    },
    onod_looks_at_the_composer(refused) {
      if (!isOnline() || worker(a).ended || a.state.refusals.has(a.worker) === refused) return false;
      a.must({ type: "composer_refusal", session: tabOf(worker(a)), refused });
    },
    it_takes_the_prompt(m) {
      const out = attempt(m);
      if (!isOnline() || !out) return false;
      a.answer({ ...out.key, session: tabOf(worker(a)) }, { type: "delivered" });
    },
    the_host_goes() {
      if (!isOnline()) return false;
      a.offline();
    },
    the_host_comes(able) {
      if (isOnline()) return false;
      a.online("h", able ? features : older);
    },
    the_lead_is_ready() {
      if (a.state.sessions.get(a.orchestrator).ready || wake()) return false;
      a.ready(a.orchestrator);
    },
    the_lead_has_read_it() {
      const told = wake();
      if (!told) return false;
      a.answer(told.key, { type: "delivered" });
    },
  };

  return {
    step: (action, args) => steps[action](...args) !== false,
    snapshot() {
      const s = worker(a);
      const host = a.state.hosts.get("h");
      const named = wake()?.mail.source.events ?? [];
      return {
        compute: s.ended ? "Over" : COMPUTE[s.compute] ?? "Attached",
        online: host.online, able: host.features?.includes("effort") === true,
        done: s.done !== undefined, ready: s.ready, turn: isTurn(), asks: isAsking(),
        timed: Boolean(s.silence), refused: a.state.refusals.has(a.worker),
        queue: waiting(), mail: MAILS.map(m => [m, post(m)]), stuck: MAILS.map(m => [m, stuck(m)]),
        lead: wake() ? "Reading" : a.state.sessions.get(a.orchestrator).ready ? "Ready" : "Busy",
        news: a.state.mailbox.some(({ source }) =>
          source.kind === "failed" && source.worker === a.worker && !named.includes(source.eventId)),
      };
    },
  };
}
