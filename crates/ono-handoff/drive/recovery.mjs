// Replays `Handoff` of specs/handoff-recovery.spock against the shipped ono and the real `assess`, for `spock test`.
//
// ono is the one of fixtures/ono.mjs. The machine, the agents and the product are the driver's, and it keeps no more of them than
// it needs for the next message to ono. What a reader is told comes from ono's tools, and what it concludes from the crate, by
// examples/handoff_facts.rs. A tab is at work except for the moment in which ono is to deliver to it, so that ono does so only then.
//
//   node crates/ono-handoff/drive/recovery.mjs [a_word_can_be_wrong] [fault]
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { at, Probe } from "../fixtures/ono.mjs";
import { commandFor } from "./mutant.mjs";

const S = "request-s";
const none = "None";
const some = value => ({ Some: value });
const VOUCHERS = ["NoHost", "ThisHost", "AnotherHost"];

const given = process.argv.slice(2);
/** The constant of the spec: a machine that somebody vouches for can have forgotten what it typed. */
const aWordCanBeWrong = given[0] === "a_word_can_be_wrong";
if (aWordCanBeWrong) given.shift();
const { command, args, options } = commandFor(given[0], "handoff_facts", ["assess"]);
const crate = spawn(command, args, { ...options, stdio: ["pipe", "pipe", "inherit"] });
const answers = createInterface({ input: crate.stdout })[Symbol.asyncIterator]();
async function assess(question) {
  crate.stdin.write(`${JSON.stringify(question)}\n`);
  const { value, done } = await answers.next();
  if (done) throw new Error("the crate does not answer");
  return JSON.parse(value);
}

const recorded = name => JSON.parse(readFileSync(new URL(`../fixtures/cancelled/${name}.json`, import.meta.url), "utf8")).structuredContent;
/** The recorded histories of a prompt to one worker: only the second had it. No other field but the times tells them apart. */
const CANCELLED = { neverTyped: recorded("never-typed"), hadBeenTaken: recorded("had-been-taken") };

/** `Status`, by what ono's tool says. */
function statusOf({ state, error }) {
  const says = error ? `${state} ${error.code}` : state;
  const status = {
    queued: "Queued", cancelled: "Cancelled", "failed busy": "Busy", "running unconfirmed": "Unconfirmed", "running not_linked": "NotLinked",
    running: "Linked", completed: "Ended", "failed errored": "Ended", "failed interrupted": "Ended", "failed unknown": "EndedUnknown",
  }[says];
  if (!status) throw new Error(`the spec has no "${says}"`);
  return status;
}

class Run {
  constructor(seed) {
    const pick = count => { const n = seed % count; seed = Math.floor(seed / count); return n; };
    this.isOrchestrator = pick(2) === 1;
    // As `init` allows it.
    const cases = [[false, false, 0], [true, false, 0], [true, false, 1], [true, false, 2], [true, true, 0], [true, true, 2]];
    if (aWordCanBeWrong) cases.push([true, true, 1]);
    [this.isAtOnce, this.forgets, this.voucher] = cases[pick(cases.length)];
    this.isTurned = pick(2) === 1;
    this.ends = pick(3);
    this.p = Probe.with(this.isOrchestrator ? "orchestrator" : "lead");
    this.ids = { A: this.p.a, B: this.p.b };
    for (const id of Object.values(this.ids)) this.p.tell(id, { type: "working" });
    this.sent = false;
    this.erased = false;
    /** By session: the attempt that ono made last, those that are typed there, and the one that the agent took. */
    this.key = {};
    this.typed = { A: [], B: [] };
    this.taken = {};
    this.reply = null;
    this.who = null;
    this.found = null;
  }

  name(id) { return Object.keys(this.ids).find(name => this.ids[name] === id); }
  isLive(name) { return this.p.state.sessions.get(this.ids[name])?.ended === null; }
  /** What ono itself has, also of a prompt to a session that is erased. */
  submission() { return [...this.p.state.submissions.values()].find(({ id }) => id === S); }

  /** Does it, and holds ono to a delivery of S exactly when the spec has one. */
  may(act, to = null) {
    const before = this.p.given.length;
    act();
    const count = this.p.given.slice(before).filter(text => text.includes(S)).length;
    if (count !== (to ? 1 : 0)) throw new Error(`ono delivered it ${count} times`);
    if (to) this.key[to] = this.p.state.inFlight.find(({ mail, key }) => mail.source.type === "prompt" && key.session === this.ids[to]).key;
  }

  async status() {
    if (!this.sent) return "Unsent";
    if (this.erased) return this.lastStatus();
    const { structuredContent } = await this.p.submission(S);
    return statusOf(structuredContent.submission);
  }
  /** No tool says it any more, and a prompt to the role can still go on. */
  lastStatus() {
    const { status, turn, outcome } = this.submission();
    if (status === "busy") return "Busy";
    if (status !== "delivered") return { queued: "Queued", cancelled: "Cancelled", unconfirmed: "Unconfirmed" }[status];
    if (outcome !== null) return outcome === "unknown" ? "EndedUnknown" : "Ended";
    return turn === null ? "NotLinked" : "Linked";
  }

  holder() {
    const project = this.p.state.projects.get(this.p.projectId);
    if (!this.isOrchestrator) return project.roleBindings?.lead ?? null;
    return project.orchestrator === "vacant" ? null : project.orchestrator.session;
  }

  async view() {
    const holder = this.holder();
    return {
      is_orchestrator: this.isOrchestrator,
      holder: holder === null ? none : some(this.name(holder)),
      live: Object.keys(this.ids).filter(name => this.isLive(name)),
      is_at_once: this.isAtOnce,
      status: await this.status(),
      erased: this.erased,
      forgets: this.forgets,
      voucher: VOUCHERS[this.voucher],
      reply: this.reply === null ? "Unread" : this.reply.error ? "NotFound" : { Says: statusOf(this.reply.submission) },
      who: this.who === null ? none : some(this.named(this.who.answer)),
      found: this.found === null ? none : some(this.found),
    };
  }
  named(who) { return who.Is ? { Is: this.name(who.Is.split(":")[1]) } : who; }

  ask(submission, has = { never: false, proof: false, in_part: false }, session = at(this.ids.A)) {
    return assess({
      projectId: this.p.projectId, role: this.p.role, session, request: S, project: this.who?.project ?? null, holder: this.who?.holder ?? null,
      submission, isVouched: this.voucher === 1, isAnotherVouched: this.voucher === 2, has, isTurned: this.isTurned,
    });
  }

  steps = {
    // Of a prompt that is to go in at once, that is also the first `deliver`.
    send: () => {
      const { p } = this;
      this.sent = true;
      this.may(() => p.prompt(p.a, S, this.isAtOnce ? "turn" : undefined), this.isAtOnce ? "A" : null);
      this.isOut = this.isAtOnce;
    },
    deliver: () => {
      if (this.isOut) {
        this.isOut = false;
        return;
      }
      const to = this.submissionIsForTheRole() ? this.name(this.holder()) : "A";
      this.may(() => this.p.ready(this.ids[to]), to);
      this.may(() => this.p.tell(this.ids[to], { type: "working" }));
    },
    the_machine_types: s => { this.typed[s].push(this.key[s]); },
    the_machine_refuses: (s, hasACopy) => {
      if (hasACopy) {
        // ono sends the same attempt again over the new connection, and hears of one of the two.
        this.p.offline();
        this.may(() => this.p.online(), s);
      }
      this.may(() => this.p.busy(this.key[s], "working"));
    },
    agent_takes: s => {
      this.taken[s] = this.typed[s].at(-1);
      this.typed[s] = [];
    },
    ono_hears_of_it: s => this.may(() => this.p.take(this.taken[s])),
    ono_gives_up: s => this.may(() => this.p.must({ type: "unresolved", key: this.key[s] })),
    turn_is_linked: () => {
      this.linked = this.name(this.submission().key.session);
      this.may(() => this.p.link(this.taken[this.linked], "t1"));
    },
    turn_ends: isKnown => {
      const outcome = isKnown ? ["completed", "errored", "interrupted"][this.ends] : "unknown";
      this.may(() => this.p.tell(this.ids[this.linked], { type: "turn_ended", turn: "t1", outcome, subagents: 0, asked: false }));
    },
    cancel: () => this.may(() => this.p.run("agents_cancel", { agentId: this.p.a, submissionId: S })),
    person_resends_or_releases: () => {
      const { key } = this.submission();
      this.may(() => this.p.settle(key, this.isTurned ? "resend" : "release"));
      this.may(() => this.p.must({ type: "settled", key, gateOpen: false }));
      // It waits like any other now.
      this.isAtOnce = false;
    },
    person_says_that_it_was_read: () => this.may(() => this.p.settle(this.submission().key, "read")),
    role_moves: to => {
      const { p } = this;
      const session = to === none ? null : this.ids[to.Some];
      if (session === null && this.isOrchestrator) this.may(() => p.command({ name: "projects_move", args: { sessions: [this.holder()], projectId: null } }));
      else this.may(() => p.moveTo(session));
    },
    session_ends: s => {
      this.may(() => this.p.end(this.ids[s]));
      this.typed[s] = [];
    },
    requested_session_is_erased: () => {
      this.erased = true;
      this.may(() => this.p.erase(this.p.a));
    },
    product_shuts_it_out: () => {},
    ask_who_has_the_role: async () => {
      const project = (await this.p.getProject()).structuredContent;
      const named = project.project.roleBindings[this.p.role]?.id;
      const holder = named ? (await this.p.call("agents_get", { agentId: named })).structuredContent : null;
      this.who = { project, holder };
      this.who.answer = (await this.ask(null)).who;
    },
    ask_about_the_prompt: async () => { this.reply = (await this.p.submission(S)).structuredContent; },
    assess: async (never, proof, in_part) => {
      const has = { never, proof, in_part };
      const { found } = await this.ask(this.reply, has);
      this.found = found;
      if (this.reply?.submission?.state !== "cancelled") return;
      // Whatever became of it, a reader is told the same, and by the recorded answers as well.
      for (const history of Object.values(CANCELLED)) {
        const other = (await this.ask(history, has, history.submission.agentId)).found;
        if (JSON.stringify(other) !== JSON.stringify(found)) throw new Error("the recorded histories are told apart");
      }
    },
  };

  submissionIsForTheRole() { return this.p.state.mailbox.some(({ source, target }) => source.type === "prompt" && "orchestratorOf" in target); }
}

let run;
const lines = createInterface({ input: process.stdin });
for await (const line of lines) {
  const { op, seed, action, args = [] } = JSON.parse(line);
  if (op === "quit") break;
  let answer;
  try {
    if (op === "reset") run = new Run(seed);
    else await run.steps[action.split("::").at(-1)](...args);
    answer = { outcome: "took", state: await run.view() };
  } catch (error) {
    answer = { error: `${action ?? op}: ${error.stack}` };
  }
  console.log(JSON.stringify(answer));
}
crate.stdin.end();
