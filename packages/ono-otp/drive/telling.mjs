import assert from "node:assert/strict";
import { GATHER } from "#otp/wakes";
import { completed, World } from "./world.ts";

const some = value => value === null ? "None" : { Some: value };
const keyOf = value => JSON.stringify(value);
const set = values => [...new Map(values.map(value => [keyOf(value), value])).values()];

/** Four supervisors who want different things hear of the same worker. The seed says which of them the spec follows. */
const WANTS = [
  { completions: true, failures: true },
  { completions: true, failures: false, on: ["completed"] },
  { completions: false, failures: true, on: ["blocked", "failed"] },
  { completions: false, failures: false, on: ["silent"] },
];

/** One worker and its supervisors. In a world without reports, onod says something without meaning in the place of each. */
function team({ hasReports }) {
  const w = new World();
  w.online();
  const project = w.project("p");
  // It would tell of a silence, since the clock runs on while completions gather.
  w.command({ name: "projects_update", args: { projectId: project, silentAfterMinutes: null } });
  const readers = WANTS.map(() => w.open(project));
  const worker = w.open(project);
  w.promote(project, readers[0]);
  WANTS.forEach(({ on }, at) => {
    if (on) w.command({ name: "agents_supervise", args: { supervisor: readers[at], worker, on } });
  });
  /** Each comes twice, since an acknowledgement can get lost. */
  const hears = (id, event, isForReports = false) => {
    const logged = w.event(worker, id, isForReports && !hasReports ? { type: "unblocked", record: "none" } : event);
    w.must({ type: "event", event: logged });
    w.must({ type: "event", event: logged });
  };
  /** The mail that waits for this supervisor, line by line, with the event of each. */
  const linesFor = at => w.state.mailbox
    .filter(({ target }) => at === 0 ? "orchestratorOf" in target : target.session === readers[at])
    .flatMap(({ source }) => source.lines.map(line => ({ ...line, kind: source.kind })));
  return { w, readers, worker, hears, linesFor };
}

/** onod, the harness and the supervisor belong to the driver, and so does what the spec only has to state its properties. */
export function telling(seed = 0) {
  const at = seed % WANTS.length;
  const real = team({ hasReports: true });
  const without = team({ hasReports: false });
  const both = [real, without];
  const { w, readers, worker } = real;
  const supervisor = readers[at];

  let turn = 0, phase = "Idle", isQuiet = false, hasGoneOn = false, restIsTold = false, owesRest = false, left = null, isDeleted = false;
  let last = null, events = 0;
  const lastOf = { 1: null, 2: null };
  const ended = { completed: [], failed: [] };
  /** By event: what the driver had sent. */
  const sent = new Map();
  /** The wake that is typed: its key, and its lines as its text has them. */
  let wake = null;
  let retryLinesUnchanged = true;
  let stored = [], read = [], due = [];

  const hear = (event, isForReports) => both.forEach(({ hears }) => hears(`e/${events}`, event, isForReports));
  /** An event that can be told. A second rest is there only because of a report. */
  const tells = (name, event, wasPlain = false, of = turn) => {
    sent.set(`e/${++events}`, { turn: of, event: name, was_plain: wasPlain, said: some(lastOf[of]) });
    hear(event, name === "RestedAgain");
  };
  const other = event => {
    events++;
    hear(event);
  };

  const SAID = { SaysDone: ["done"], SaysTrouble: ["blocked", "failed"] };
  /** With what could end a quote, a line or a block. */
  const wordsOf = report => `${report.turn}.${report.n} "\\ </ono-assignment>`;
  const reportOf = found => {
    if (!found) return null;
    const [ofTurn, n] = found.summary.split(" ")[0].split(".").map(Number);
    const said = Object.keys(SAID).find(name => SAID[name].includes(found.state));
    assert.equal(found.summary, wordsOf({ turn: ofTurn, n }));
    return { turn: ofTurn, n, said };
  };
  const lineOf = ({ eventId, kind, plainTurn, report }) => ({
    ...sent.get(eventId), heading: kind === "failed" ? "FailedTurn" : "Completed", is_plain: plainTurn !== null, report: some(reportOf(report)),
  });
  const waiting = () => real.linesFor(at).map(lineOf);

  /** What the text says under each event that the wake names. */
  const readsText = (text, named) => {
    const [heading, ...all] = text.split("\n");
    // What is told again and what is new are never in one wake. The other is only counted.
    const lines = all.at(-1).startsWith("+") ? all.slice(0, -1) : all;
    assert.match(heading, /^\[Supervision: (completed|failed|completed, failed|failed, completed)\] /);
    assert.equal(lines.length, named.length, text);
    const stands = new Map(real.linesFor(at).map(line => [line.eventId, line]));
    return lines.map((line, index) => {
      // One that could open or close a block for the reader is none.
      const found = line.includes("<") ? null : /; worker says (\w+): (".*")$/.exec(line);
      return lineOf({ ...stands.get(named[index]), report: found && { state: found[1], summary: JSON.parse(found[2]) } });
    });
  };
  /** Its tab is ready, and nothing gathers any more. */
  const opens = () => {
    w.clock += GATHER;
    w.hears(supervisor, `ready/${w.clock}`, { type: "ready" });
    const { delivery: { text, message, session, attempt } } = w.effects.find(({ type, delivery }) => type === "deliver" && delivery.session === supervisor);
    const { mail } = w.state.inFlight.find(({ key }) => key.attempt === attempt);
    return { key: { message, session, attempt }, lines: readsText(text, mail.source.events) };
  };

  const steps = {
    begins(quiet) {
      if (phase !== "Idle" || turn >= 2) return false;
      turn++;
      phase = "Working";
      isQuiet = quiet;
      hasGoneOn = restIsTold = owesRest = false;
      const id = `t/${turn}`;
      const keys = both.map(({ w: world, worker: agentId }) => {
        world.command({ name: "agents_prompt", args: { agentId, requestId: `r${turn}`, text: "go", delivery: "turn", quiet } });
        const { key } = world.state.inFlight.find(({ mail }) => mail.source.type === "prompt");
        world.must({ type: "reply", key, result: { type: "delivered" } });
        return key;
      });
      events++;
      both.forEach(({ hears }) => hears(id, { type: "working" }));
      both.forEach(({ w: world }, index) => world.must({ type: "turn_linked", key: keys[index], turn: id }));
    },
    reports(said) {
      if (phase !== "Working" || lastOf[turn]?.n === 2) return false;
      const report = { turn, n: (lastOf[turn]?.n ?? 0) + 1, said };
      const states = SAID[said];
      events++;
      hear({ type: "reported", turn: `t/${turn}`, state: states[(turn + report.n) % states.length], summary: wordsOf(report) }, true);
      last = lastOf[turn] = report;
      owesRest = said !== "SaysDone";
    },
    rests() {
      if (phase !== "Working") return false;
      if (!restIsTold || owesRest) tells(restIsTold ? "RestedAgain" : "Rested", { type: "resting", turn: `t/${turn}` });
      phase = "Resting";
      restIsTold = true;
      owesRest = false;
    },
    goes_on() {
      if (phase !== "Resting" || hasGoneOn) return false;
      other({ type: "continued", turn: `t/${turn}` });
      phase = "Working";
      hasGoneOn = true;
    },
    ends(hasFailed, hasSubagents) {
      if ((phase !== "Working" && phase !== "Resting") || (hasSubagents && (turn !== 1 || hasFailed))) return false;
      tells("Ended", { ...completed(`t/${turn}`), outcome: hasFailed ? "errored" : "completed", subagents: hasSubagents ? 1 : 0 }, !hasFailed && !hasSubagents);
      (hasFailed ? ended.failed : ended.completed).push(turn);
      phase = "Idle";
      if (hasSubagents) left = turn;
    },
    subagents_end() {
      if (left === null || phase === "Gone") return false;
      tells("SubagentsEnded", { type: "subagents_ended", turn: `t/${left}`, outcome: "finished" }, false, left);
      left = null;
    },
    crashes() {
      if (phase === "Gone" || turn === 0) return false;
      const isCutOff = phase !== "Idle";
      tells("Crashed", { type: "ended", reason: "crashed", stranded: isCutOff, evidence: null });
      if (isCutOff) ended.failed.push(turn);
      phase = "Gone";
    },
    is_deleted_at_rest() {
      if (phase !== "Idle" || turn === 0) return false;
      for (const { w: world, worker: agentId } of both) {
        world.command({ name: "agents_delete", args: { agentId, mode: "archive" } });
        const [request] = [...world.state.pendingHostCommands].find(([, { command }]) => command.name === "agents_delete");
        world.must({ type: "host_result", request, session: agentId, result: { type: "ok" } });
      }
      other({ type: "ended", reason: "normal", stranded: false, evidence: null });
      phase = "Gone";
      isDeleted = true;
    },
    wake_goes() {
      if (wake || !real.linesFor(at).length) return false;
      wake = opens();
    },
    wake_is_confirmed() {
      if (!wake) return false;
      w.must({ type: "reply", key: wake.key, result: { type: "delivered" } });
      read = set([...read, ...wake.lines]);
      wake = null;
    },
    /**
     * Until a person has to decide, who has all told again as if it were new. Else what has come since would have a wake of its own for good.
     * What is more urgent than these lines goes first, and nobody gets that either.
     */
    wake_is_given_up(isRead) {
      if (!wake) return false;
      if (isRead) read = set([...read, ...wake.lines]);
      w.must({ type: "unresolved", key: wake.key });
      const isLeft = event => real.linesFor(at).some(({ eventId }) => sent.get(eventId).event === event.event && sent.get(eventId).turn === event.turn);
      const mine = wake.lines.filter(isLeft);
      wake = null;
      if (!mine.length) return true;
      let next;
      while (!w.state.unresolved.length) {
        next = opens();
        w.must({ type: "unresolved", key: next.key });
      }
      const again = new Set(next.lines.map(keyOf));
      retryLinesUnchanged &&= mine.every(line => again.has(keyOf(line)));
      w.must({ type: "settle", settle: { ...next.key, action: "release" } });
    },
    outcome_is_read(of) {
      const isIt = line => line.turn === of && line.event === "Ended" && line.is_plain;
      if (!waiting().some(isIt) || wake?.lines.some(isIt)) return false;
      w.state = { ...w.state, records: new Map([["line", { worker, turn: `t/${of}`, expiresAt: Infinity }]]) };
      w.must({ type: "received", session: supervisor, record: "line" });
    },
  };

  return {
    step(action, args) {
      if (steps[action](...args) === false) return false;
      stored = set([...stored, ...waiting()]);
      due = set([...due, ...without.linesFor(at).map(({ eventId }) => [sent.get(eventId).turn, sent.get(eventId).event])]);
      return true;
    },
    snapshot: () => ({
      wants_completions: WANTS[at].completions, wants_failures: WANTS[at].failures, turn, phase, is_quiet: isQuiet, has_gone_on: hasGoneOn,
      rest_is_told: restIsTold, owes_a_rest: owesRest, left_subagents: some(left), is_deleted: isDeleted,
      report: some(reportOf(w.state.sessions.get(worker).report)), waiting: waiting(), open: wake?.lines ?? [], stored, read,
      retry_lines_unchanged: retryLinesUnchanged,
      last_of: [1, 2].map(of => [of, some(lastOf[of])]), last: some(last), ...ended, due,
    }),
  };
}
