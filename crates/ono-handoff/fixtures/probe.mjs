#!/usr/bin/env node
// Asks the shipped ono what it answers, for docs/research/2026-12-30-what-ono-answers-a-new-holder.md.
//
// The state machine (ono-otp), its queries (ono-worker's AccountOtp) and the tools (ono-mcp) are the real ones. Only onod,
// the clock and the store are made up. Every name and ID is synthetic. It prints the answers as one JSON object, and
// with --write also stores those that the fixtures of this crate use.
//
//   pnpm install && node crates/ono-handoff/fixtures/probe.mjs
import { writeFileSync } from "node:fs";
import { AccountOtp } from "../../../packages/ono-worker/src/otp.ts";
import { callTool } from "../../../packages/ono-mcp/src/index.ts";
import { Account } from "../../../packages/ono-otp/test/helpers.mjs";

const HOST = "h";
const at = id => `${HOST}:${id}`;

class Probe extends Account {
  /** Two members, A and B. A holds the custom role `lead`, or the orchestrator role. */
  static with(role) {
    const probe = new Probe();
    probe.online();
    probe.projectId = probe.project("Example");
    probe.command({ name: "projects_update", args: { projectId: probe.projectId, workerRoles: { lead: "Leads." } } });
    probe.a = probe.open(probe.projectId);
    probe.b = probe.open(probe.projectId);
    probe.role = role;
    probe.moveTo(probe.a);
    probe.ready(probe.a);
    probe.ready(probe.b);
    return probe;
  }

  otp = new AccountOtp({
    machine: {
      get state() { return this.of.state; },
      of: this,
      until: async () => undefined,
      issue: () => undefined,
    },
    run: command => {
      const before = this.state;
      const isDone = this.send({ type: "command", command });
      return isDone ? { ok: true, value: { before, state: this.state, inputId: "", effects: this.effects, response: this.response } }
        : { ok: false, error: { code: this.refused } };
    },
    ask: async () => { throw new Error("not used"); },
    history: async () => { throw new Error("not used"); },
  });

  moveTo(session) {
    if (this.role === "orchestrator") this.promote(this.projectId, session);
    else this.command({ name: "projects_role", args: { projectId: this.projectId, role: this.role, session } });
  }

  async call(name, args) {
    const outcome = await callTool(this.otp, { name, arguments: args });
    if (!outcome.ok) throw new Error(outcome.error.message);
    return outcome.result;
  }
  getProject() { return this.call("projects_get", { projectId: this.projectId }); }
  submission(requestId, agent = this.a) {
    return this.call("agents_submission", { agentId: at(agent), submissionId: requestId });
  }

  /** The attempt that is out, as onod names it. */
  attempt(session = this.a) {
    const found = this.state.inFlight.findLast(({ key }) => key.session === session);
    if (!found) throw new Error("nothing is on its way");
    return found.key;
  }
  /** onod typed it and cannot say whether the agent has it. */
  giveUp() { const key = this.attempt(); this.must({ type: "unresolved", key }); return key; }
  settle(key, action) { this.must({ type: "settle", settle: { ...key, action } }); }
  settled(key) { this.must({ type: "settled", key, gateOpen: true }); }
  take(key) { this.must({ type: "taken", key }); }
  link(key, turn) { this.must({ type: "turn_linked", key, turn }); }
  /** Whether ono still has the prompt anywhere from where it could go to a tab. */
  canStillGo() { return this.state.mailbox.length + this.state.inFlight.length > 0; }
  erase(session) { this.run("agents_delete", { agentId: session, mode: "erase" }); }
}

const S = "request-s";
/** What one reply says, without what every reply has. */
const says = ({ structuredContent: { error, submission, waitsOn } }) => error ? { error: error.code }
  : { state: submission.state, ...(submission.error && { code: submission.error.code }), ...(waitsOn && { waitsOn: waitsOn.reason }) };
const holderOf = ({ structuredContent: { revision, project } }, role) => ({
  revision, holder: role === "orchestrator" ? project.orchestrator : project.roleBindings[role] ?? "(no key)",
  members: project.sessions.length,
});

const cases = {
  async "queued behind a turn"() {
    const p = Probe.with("lead");
    p.tell(p.a, { type: "working" });
    p.prompt(p.a, S);
    return says(await p.submission(S));
  },
  async "sent, no answer yet"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    return says(await p.submission(S));
  },
  async "taken, not linked; then linked; then each end"() {
    const seen = [];
    for (const outcome of ["completed", "errored", "interrupted", "unknown"]) {
      const p = Probe.with("lead");
      p.prompt(p.a, S);
      const key = p.attempt();
      p.take(key);
      const unlinked = says(await p.submission(S));
      p.link(key, "t1");
      const linked = says(await p.submission(S));
      p.tell(p.a, { type: "turn_ended", turn: "t1", outcome, subagents: 0, asked: false });
      seen.push([outcome, unlinked, linked, says(await p.submission(S))]);
    }
    return seen;
  },
  async "taken, not linked; then the session ends"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    p.take(p.attempt());
    p.end(p.a);
    return says(await p.submission(S));
  },
  async "unconfirmed; then the late hook comes"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    const key = p.giveUp();
    const before = says(await p.submission(S));
    p.link(key, "t1");
    const linked = says(await p.submission(S));
    p.take(key);
    return [before, linked, says(await p.submission(S))];
  },
  async "unconfirmed; a person says that the agent has it, and it does not; then the session ends"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    p.settle(p.giveUp(), "read");
    const read = says(await p.submission(S));
    const canStillGo = p.canStillGo();
    p.end(p.a);
    return { read, canStillGo, ended: says(await p.submission(S)) };
  },
  async "the same to the orchestrator A, and the role moves to B before A ends"() {
    const p = Probe.with("orchestrator");
    p.prompt(p.a, S);
    p.settle(p.giveUp(), "read");
    p.moveTo(p.b);
    p.ready(p.b);
    const moved = { ...says(await p.submission(S)), canStillGo: p.canStillGo() };
    p.end(p.a);
    return { moved, ended: says(await p.submission(S)) };
  },
  async "unconfirmed; a person says that the agent has it; then its late hook"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    const key = p.giveUp();
    p.settle(key, "read");
    p.link(key, "t1");
    return says(await p.submission(S));
  },
  async "unconfirmed; the session ends; then a person decides"() {
    const seen = {};
    for (const role of ["lead", "orchestrator"]) {
      const p = Probe.with(role);
      p.prompt(p.a, S);
      const key = p.giveUp();
      p.end(p.a);
      const ended = says(await p.submission(S));
      const isHeard = p.send({ type: "settle", settle: { ...key, action: "read" } });
      seen[role] = { ended, isHeard, after: says(await p.submission(S)) };
    }
    return seen;
  },
  async "refused busy, at delivery turn"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S, "turn");
    p.busy(p.attempt(), "working");
    return says(await p.submission(S));
  },
  async "at delivery turn: an old answer after a reconnect"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S, "turn");
    const key = p.attempt();
    p.offline();
    p.online();
    const isSentAgain = p.effects.some(({ type, delivery }) => type === "deliver" && delivery.attempt === key.attempt);
    p.busy(key, "working");
    const refused = says(await p.submission(S));
    p.take(key);
    return { isSentAgain, refused, afterATookIt: says(await p.submission(S)) };
  },
  async "at delivery turn: typed, then a second copy is asked about"() {
    const seen = {};
    for (const answer of ["typing", "unconfirmed"]) {
      const p = Probe.with("lead");
      p.prompt(p.a, S, "turn");
      p.busy(p.attempt(), "typing");
      p.offline();
      p.online();
      p.busy(p.attempt(), answer);
      seen[answer] = says(await p.submission(S));
    }
    return seen;
  },
  async "at delivery turn: unconfirmed, a person resends it, and it is refused then"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S, "turn");
    const key = p.giveUp();
    p.settle(key, "resend");
    p.settled(key);
    p.ready(p.a);
    p.busy(p.attempt(), "working");
    const reply = await p.submission(S);
    const refused = says(reply);
    p.run("agents_cancel", { agentId: p.a, submissionId: S });
    return { delivery: reply.structuredContent.submission.delivery, refused, cancelled: says(await p.submission(S)) };
  },
  async "queued, then the session ends with no attempt out"() {
    const p = Probe.with("lead");
    p.tell(p.a, { type: "working" });
    p.prompt(p.a, S);
    p.end(p.a);
    return says(await p.submission(S));
  },
  async "to a worker: unconfirmed, a person resends or releases it, then the session ends. Nobody cancels"() {
    const seen = {};
    for (const action of ["resend", "release"]) {
      const p = Probe.with("lead");
      p.prompt(p.a, S);
      const key = p.giveUp();
      p.settle(key, action);
      p.end(p.a);
      seen[action] = says(await p.submission(S));
    }
    return seen;
  },
  async "cancelled while queued, never sent"() {
    const p = Probe.with("lead");
    p.tell(p.a, { type: "working" });
    p.prompt(p.a, S);
    p.run("agents_cancel", { agentId: p.a, submissionId: S });
    return says(await p.submission(S));
  },
  async "cancel asked for while it may be typed"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    p.run("agents_cancel", { agentId: p.a, submissionId: S });
    return says(await p.submission(S));
  },
  async "to a worker: unconfirmed, a person resends or releases it, cancelled, then its late hook"() {
    const seen = {};
    for (const action of ["resend", "release"]) {
      const p = Probe.with("lead");
      p.prompt(p.a, S);
      const key = p.giveUp();
      p.settle(key, action);
      const again = says(await p.submission(S));
      p.run("agents_cancel", { agentId: p.a, submissionId: S });
      const cancelled = says(await p.submission(S));
      p.link(key, "t1");
      p.take(key);
      seen[action] = { again, cancelled, afterATookIt: says(await p.submission(S)) };
    }
    return seen;
  },
  async "to the orchestrator A: typed and unconfirmed, the role moves to B, cancelled there, then A's late hook"() {
    const p = Probe.with("orchestrator");
    p.tell(p.b, { type: "working" });
    p.prompt(p.a, S);
    const key = p.giveUp();
    const before = says(await p.submission(S));
    p.moveTo(p.b);
    const moved = says(await p.submission(S));
    p.run("agents_cancel", { agentId: p.a, submissionId: S });
    const cancelled = says(await p.submission(S));
    p.link(key, "t1");
    p.take(key);
    return { before, moved, cancelled, afterATookIt: says(await p.submission(S)) };
  },
  async "to the orchestrator A, queued; the role moves to B, who takes it"() {
    const p = Probe.with("orchestrator");
    p.tell(p.a, { type: "working" });
    p.prompt(p.a, S);
    p.moveTo(p.b);
    const key = p.attempt(p.b);
    p.take(key);
    p.link(key, "t9");
    const reply = await p.submission(S);
    return { ...says(reply), agentId: reply.structuredContent.submission.agentId === at(p.a) ? "A" : "B", takenBy: key.session === p.b ? "B" : "A",
      askedOfB: says(await p.submission(S, p.b)) };
  },
  async "to the orchestrator A, at delivery turn: unconfirmed, the role moves to B"() {
    const p = Probe.with("orchestrator");
    p.prompt(p.a, S, "turn");
    p.giveUp();
    p.moveTo(p.b);
    return says(await p.submission(S));
  },
  async "to a custom role's holder A: unconfirmed, the role moves to B"() {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    p.giveUp();
    p.moveTo(p.b);
    return says(await p.submission(S));
  },
  async "what is over for ono: does it go to a tab again after the role moved, and A was woken anew?"() {
    const seen = {};
    const ends = {
      cancelled: p => { p.tell(p.a, { type: "working" }); p.prompt(p.a, S); p.run("agents_cancel", { agentId: p.a, submissionId: S }); },
      cancelledByTheEnd: p => { p.tell(p.a, { type: "working" }); p.prompt(p.a, S); p.end(p.a); },
      busy: p => { p.prompt(p.a, S, "turn"); p.busy(p.attempt(), "working"); },
      notLinked: p => { p.prompt(p.a, S); p.take(p.attempt()); },
      linked: p => { p.prompt(p.a, S); const key = p.attempt(); p.take(key); p.link(key, "t1"); },
      // For contrast: this one is not over.
      queued: p => { p.tell(p.a, { type: "working" }); p.prompt(p.a, S); },
    };
    for (const [name, end] of Object.entries(ends)) {
      // Only the orchestrator's mail moves with the role. What is for one session is looked at with that one.
      const p = Probe.with(name === "cancelledByTheEnd" ? "lead" : "orchestrator");
      end(p);
      p.given = [];
      p.moveTo(p.b);
      p.ready(p.b);
      if (!p.state.sessions.get(p.a).ended) p.end(p.a);
      p.run("agents_wake", { agentId: p.a });
      const woken = [...p.state.sessions.values()].find(({ resumedFrom }) => resumedFrom === p.a);
      if (woken) p.ready(woken.id);
      seen[name] = { ...says(await p.submission(S)), isWoken: woken !== undefined, isGivenAgain: p.given.some(text => text.includes(S)) };
    }
    return seen;
  },
  async "to the orchestrator A, queued; the role moves to B, A is erased, and then B is ready"() {
    const p = Probe.with("orchestrator");
    p.tell(p.a, { type: "working" });
    p.tell(p.b, { type: "working" });
    p.prompt(p.a, S);
    p.moveTo(p.b);
    p.end(p.a);
    p.erase(p.a);
    const erased = says(await p.submission(S));
    p.given = [];
    p.ready(p.b);
    return { erased, isGivenToBAfterThat: p.given.some(text => text.includes(S)), stillSays: says(await p.submission(S)) };
  },
  async "asked about before it was sent; then sent"() {
    const p = Probe.with("lead");
    const before = says(await p.submission(S));
    p.prompt(p.a, S);
    return [before, says(await p.submission(S))];
  },
  async "to the orchestrator A, who took it and nobody heard; the role moves to B, who gets it as well"() {
    const p = Probe.with("orchestrator");
    p.prompt(p.a, S);
    const first = p.giveUp();
    p.moveTo(p.b);
    const moved = { ...says(await p.submission(S)), isWithBToo: p.attempt(p.b).attempt !== first.attempt };
    const second = p.attempt(p.b);
    p.take(second);
    p.link(second, "t9");
    p.link(first, "t1");
    p.take(first);
    return { moved, afterBothTookIt: says(await p.submission(S)) };
  },
  async "unknown request; unknown session; an address on another host"() {
    const p = Probe.with("lead");
    return [says(await p.submission("request-never")), says(await p.submission(S, "nobody")),
      says(await p.call("agents_submission", { agentId: `other:${p.a}`, submissionId: S }))];
  },
  async "A took it, ended and was erased"() {
    const p = Probe.with("orchestrator");
    p.prompt(p.b, S);
    const key = p.attempt(p.b);
    p.take(key);
    p.end(p.b);
    p.run("agents_delete", { agentId: p.b, mode: "erase" });
    return says(await p.submission(S, p.b));
  },
  async "the holder: assigned, moved to B, back to A"() {
    const seen = [];
    for (const role of ["orchestrator", "lead"]) {
      const p = Probe.with(role);
      const name = value => JSON.parse(JSON.stringify(value).replaceAll(p.a, "A").replaceAll(p.b, "B"));
      const read = async () => name(holderOf(await p.getProject(), role));
      const first = await read();
      p.moveTo(p.b);
      const second = await read();
      p.moveTo(p.a);
      const third = await read();
      p.project("Another");
      p.open(null);
      seen.push({ role, first, second, third, afterUnrelatedWork: await read() });
    }
    return seen;
  },
  async "the holder ends, and is archived"() {
    const seen = [];
    for (const role of ["orchestrator", "lead"]) {
      const p = Probe.with(role);
      const name = value => JSON.parse(JSON.stringify(value).replaceAll(p.a, "A").replaceAll(p.b, "B"));
      p.end(p.a);
      const ended = name(holderOf(await p.getProject(), role));
      p.run("agents_delete", { agentId: p.a, mode: "archive" });
      seen.push({ role, ended, archived: name(holderOf(await p.getProject(), role)) });
    }
    return seen;
  },
  async "a project that is not there"() {
    const p = Probe.with("lead");
    return (await p.call("projects_get", { projectId: "no-such-project" })).structuredContent;
  },
  async "a create whose answer was lost: what a read shows, and what the same key does"() {
    const p = Probe.with("lead");
    const args = { idempotencyKey: "create-key-1", harness: "claude", workspace: `file://${HOST}/w`, projectId: p.projectId };
    const count = () => p.state.sessions.size;
    const before = count();
    p.run("agents_create", args);
    const [{ request, session }] = p.state.pendingHostCommands.values();
    p.offline();
    p.online();
    const isSentAgain = p.effects.some(effect => effect.type === "host_command" && effect.request === request);
    const agent = await p.call("agents_get", { agentId: at(session) });
    const shown = JSON.stringify([agent, await p.call("agents_list", {}), await p.getProject()]);
    p.run("agents_create", args);
    const again = { new: count() - before, created: p.response.created };
    p.must({ type: "host_result", request, session, result: { type: "failed", reason: "no" } });
    const failed = count() - before;
    p.run("agents_create", args);
    return { isSentAgain, keyIsShown: shown.includes("create-key-1"), again, afterFailedOpen: failed, sameKeyAfterFailedOpen: { new: count() - before, created: p.response.created } };
  },
};

/** The falsifier of H1: S was sent to A at r1, and the role has moved to B since. A rests, and only a person can say what became of S. */
async function falsifier() {
  const p = Probe.with("lead");
  p.prompt(p.a, S);
  const key = p.giveUp();
  p.moveTo(p.b);
  p.settled(key);
  const replies = { project: await p.getProject(), start: await p.submission(S), holder: await p.call("agents_get", { agentId: at(p.b) }), requested_session: await p.call("agents_get", { agentId: at(p.a) }) };
  return JSON.parse(JSON.stringify(replies)
    .replaceAll(p.a, "session-a").replaceAll(p.b, "session-b").replaceAll(p.projectId, "project-example"));
}

/** Two prompts to one worker that ono calls cancelled. The first was never typed. The second was released by a person, and the worker had it. */
async function cancelled() {
  const run = async wasTaken => {
    const p = Probe.with("lead");
    if (!wasTaken) p.tell(p.a, { type: "working" });
    p.prompt(p.a, S);
    const key = wasTaken ? p.giveUp() : undefined;
    if (key) p.settle(key, "release");
    p.run("agents_cancel", { agentId: p.a, submissionId: S });
    // What the worker's hook says comes too late to change anything.
    if (key) {
      p.link(key, "t1");
      p.take(key);
    }
    return JSON.parse(JSON.stringify(await p.submission(S)).replaceAll(p.a, "session-a"));
  };
  return { "never-typed": await run(false), "had-been-taken": await run(true) };
}

/** Two prompts to one worker whose session ended, and ono calls both failed, with "unknown". The first was only typed, and a person was wrong to say that the worker had it. The worker was at work on the second. */
async function endedUnknown() {
  const run = async wasTaken => {
    const p = Probe.with("lead");
    p.prompt(p.a, S);
    if (wasTaken) {
      const key = p.attempt();
      p.take(key);
      p.link(key, "t1");
    } else p.settle(p.giveUp(), "read");
    p.end(p.a);
    return JSON.parse(JSON.stringify(await p.submission(S)).replaceAll(p.a, "session-a"));
  };
  return { "never-taken": await run(false), "had-been-taken": await run(true) };
}

const answers = {};
for (const [name, run] of Object.entries(cases)) answers[name] = await run();
console.log(JSON.stringify(answers, null, 1));
const raw = await falsifier();
if (process.argv.includes("--write")) {
  for (const [name, reply] of Object.entries(raw)) {
    writeFileSync(new URL(`falsifier/replies/${name}.json`, import.meta.url), `${JSON.stringify(reply, null, 2)}\n`);
  }
  for (const [dir, replies] of Object.entries({ cancelled: await cancelled(), "ended-unknown": await endedUnknown() })) {
    for (const [name, reply] of Object.entries(replies)) {
      writeFileSync(new URL(`${dir}/${name}.json`, import.meta.url), `${JSON.stringify(reply, null, 2)}\n`);
    }
  }
} else console.log(JSON.stringify(raw, null, 1));
