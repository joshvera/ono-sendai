// Replays `Start` of specs/handoff-unconfirmed-start.spock against the shipped ono and the real `assess`, for `spock test`.
//
// As in recovery.mjs, ono is the one of fixtures/ono.mjs, and the machine, the agents and the product are the driver's. After each
// step ono has to have delivered S exactly when the spec has. So this also holds the spec's word for whom a prompt can still reach
// against the shipped state machine.
//
//   node crates/ono-handoff/drive/unconfirmed.mjs [fault]
import { at, Probe } from "../fixtures/ono.mjs";
import { crateWith, serve } from "./driver.mjs";

const S = "request-s";
const none = "None";
const some = value => ({ Some: value });
const { assess, end } = crateWith(process.argv[2]);

/** `Status`, by what ono's tool says. The spec does not follow a prompt any further once it counts as delivered. */
function statusOf({ state, error }) {
  const says = error ? `${state} ${error.code}` : state;
  const status = {
    queued: "Queued", cancelled: "Cancelled", "running unconfirmed": "Unconfirmed", "running not_linked": "Delivered", "failed unknown": "Delivered",
  }[says];
  if (!status) throw new Error(`the spec has no "${says}"`);
  return status;
}

function agentOf({ agent, error }) {
  if (error?.code === "unknownAgent") return "NoSuchAgent";
  return { archived: "IsArchived", unavailable: "HasEnded" }[agent.status] ?? "Lives";
}

class Run {
  constructor(seed) {
    const isOrchestrator = seed % 2 === 1;
    this.isTurn = (seed >> 1) % 2 === 1;
    this.isTurned = (seed >> 2) % 2 === 1;
    this.p = Probe.with("orchestrator");
    this.ids = { A: this.p.a, B: this.p.b };
    if (!isOrchestrator) this.p.moveTo(this.p.b);
    this.isAtWork(...Object.values(this.ids));
    this.sent = false;
    this.erased = false;
    /** By session: the attempt that ono made last, those that are typed there, and the one that the agent took last. */
    this.key = {};
    this.typed = { A: [], B: [], Next: [] };
    this.taken = {};
    this.agent = null;
    this.reply = null;
    this.found = null;
  }

  /** So that ono delivers nothing there before a step says so. */
  isAtWork(...sessions) { for (const id of sessions) this.p.tell(id, { type: "working" }); }
  name(id) { return Object.keys(this.ids).find(name => this.ids[name] === id); }
  session(name) { return this.p.state.sessions.get(this.ids[name]); }
  submission() { return [...this.p.state.submissions.values()].find(({ id }) => id === S); }
  holder() {
    const { orchestrator } = this.p.state.projects.get(this.p.projectId);
    return orchestrator === "vacant" ? null : this.name(orchestrator.session);
  }
  isForTheRole() { return this.p.state.mailbox.some(({ source, target }) => source.type === "prompt" && "orchestratorOf" in target); }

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
    if (!this.erased) return statusOf((await this.p.submission(S)).structuredContent.submission);
    // No tool says it any more, and a prompt to the role can still go on.
    const status = { queued: "Queued", cancelled: "Cancelled", unconfirmed: "Unconfirmed", delivered: "Delivered" }[this.submission().status];
    if (!status) throw new Error(`the spec has no "${this.submission().status}"`);
    return status;
  }

  async view() {
    const holder = this.holder();
    return {
      holder: holder === null ? none : some(holder),
      live: Object.keys(this.ids).filter(name => this.erased && name === "A" ? false : this.session(name).ended === null),
      has_opened: "Next" in this.ids,
      is_turn: this.isTurn,
      status: await this.status(),
      is_archived: this.erased ? this.wasArchived : this.session("A").archived,
      is_erased: this.erased,
      agent: this.agent === null ? "NotAsked" : agentOf(this.agent),
      reply: this.reply === null ? "Unread" : this.reply.error ? "NotFound"
        : { Says: { status: statusOf(this.reply.submission), is_turn: this.reply.submission.delivery === "turn", whom: none } },
      found: this.found === null ? none : some(this.found),
    };
  }

  steps = {
    // Of a turn, that is also the first `deliver`.
    send: () => {
      this.sent = true;
      this.may(() => this.p.must({ type: "command", command: {
        name: "agents_prompt", args: { agentId: this.p.a, requestId: S, text: S, ...(this.isTurn && { delivery: "turn" }) },
      } }), this.isTurn ? "A" : null);
      this.isOut = this.isTurn;
    },
    deliver: () => {
      if (this.isOut) {
        this.isOut = false;
        return;
      }
      const to = this.isForTheRole() ? this.holder() : "A";
      this.may(() => this.p.ready(this.ids[to]), to);
      this.may(() => this.isAtWork(this.ids[to]));
    },
    the_machine_types: s => { this.typed[s].push(this.key[s]); },
    agent_takes: s => {
      this.taken[s] = this.typed[s].at(-1);
      this.typed[s] = [];
    },
    // The machine says so if the agent has taken it, and a person if not.
    ono_hears_of_it: () => {
      const { status, key } = this.submission();
      const s = status === "unconfirmed" ? this.name(key.session) : this.isForTheRole() ? this.holder() : this.name(this.inFlight().key.session);
      const isKnown = this.typed[s].length === 0 && this.taken[s];
      this.may(() => isKnown ? this.p.take(this.taken[s]) : this.p.settle(key, "read"));
    },
    ono_gives_up: s => this.may(() => this.p.must({ type: "unresolved", key: this.key[s] })),
    person_resends: () => {
      const { key } = this.submission();
      this.may(() => this.p.settle(key, this.isTurned ? "resend" : "release"));
      this.may(() => this.p.must({ type: "settled", key, gateOpen: false }));
    },
    role_moves: to => {
      const { p } = this;
      if (to === none) this.may(() => p.command({ name: "projects_move", args: { sessions: [this.ids[this.holder()]], projectId: null } }));
      else this.may(() => p.command({ name: "projects_orchestrate", args: { projectId: p.projectId, session: this.ids[to.Some] } }));
    },
    another_session_opens: () => this.may(() => {
      this.ids.Next = this.p.open(this.p.projectId);
      this.isAtWork(this.ids.Next);
    }),
    session_ends: s => {
      this.may(() => this.p.end(this.ids[s]));
      this.typed[s] = [];
    },
    a_is_archived: () => this.may(() => this.p.must({ type: "command", command: { name: "agents_delete", args: { agentId: this.p.a, mode: "archive" } } })),
    the_machine_cannot_close_it: () => {
      const [request] = [...this.p.state.pendingHostCommands].findLast(([, { command }]) => command.name === "agents_delete");
      this.may(() => this.p.must({ type: "host_result", request, session: this.p.a, result: { type: "failed", reason: "made up" } }));
    },
    a_is_erased: () => {
      this.wasArchived = this.session("A").archived;
      this.erased = true;
      this.may(() => this.p.erase(this.p.a));
    },
    ask_about_a: async () => { this.agent = (await this.p.call("agents_get", { agentId: at(this.p.a) })).structuredContent; },
    ask_about_the_prompt: async () => { this.reply = (await this.p.submission(S)).structuredContent; },
    assess: async (proof, against, in_part) => {
      const { found, is_start_held } = await assess({
        projectId: this.p.projectId, role: "orchestrator", session: at(this.p.a), request: S, project: null, holder: null,
        submission: this.reply, aboutSession: this.agent, isVouched: false, isAnotherVouched: false,
        has: { never: against, proof, in_part }, isTurned: this.isTurned,
      });
      // What a proof does for a prompt that was cancelled, or whose end is unknown, is specs/handoff-recovery.spock.
      const isOfAnotherRule = ["cancelled", "failed"].includes(this.reply?.submission?.state);
      this.found = {
        evidence: { proof, against, in_part },
        prompt: found.prompt === "Taken" ? "Taken" : "Unknown",
        is_lifted: !is_start_held && !isOfAnotherRule,
      };
    },
  };

  inFlight() { return this.p.state.inFlight.findLast(({ mail }) => mail.source.type === "prompt"); }
}

await serve(seed => new Run(seed));
end();
