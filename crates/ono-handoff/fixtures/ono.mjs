// The shipped ono with two members: the state machine (ono-otp), its queries (ono-worker's AccountOtp) and the tools (ono-mcp).
// Only onod, the clock and the store are made up. For probe.mjs, and for the drive of specs/handoff-recovery.spock.
import { AccountOtp } from "../../../packages/ono-worker/src/otp.ts";
import { callTool } from "../../../packages/ono-mcp/src/index.ts";
import { Account } from "../../../packages/ono-otp/test/helpers.mjs";

export const HOST = "h";
export const at = id => `${HOST}:${id}`;

export class Probe extends Account {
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
