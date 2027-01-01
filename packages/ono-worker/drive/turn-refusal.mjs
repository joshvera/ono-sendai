// Real MCP, worker and storage. The simulated onod controls the tab as in recovery.test.mjs.
import { createInterface } from "node:readline";
import { breaking } from "../test/support/breaking.mjs";
import { acknowledged, bundled, lose, team } from "../test/support/worker.mjs";

const faults = {
  a_repeat_goes_back_to_the_tab: [
    "ono-otp/src/agents.ts",
    "const previous = draft.next.submissions.get(message);",
    "const previous = undefined;",
  ],
  a_stored_refusal_looks_current: [
    "ono-mcp/src/agents.ts", 'type: "refusedTurn", state: submission.state, duplicate',
    'type: "refusedTurn", state: submission.state, duplicate: false',
  ],
  dirty_does_not_explain_the_hold: [
    "ono-mcp/src/wire.ts", 'state === "dirty"', "false",
  ],
};
const [fault] = process.argv.slice(2);
const script = fault ? await bundled("../../src/index.ts", [breaking(fault, faults[fault])]) : undefined;
const cleanups = [];
async function close() {
  for (const cleanup of cleanups.splice(0)) await cleanup();
}

async function begin() {
  const run = await team({ after: cleanup => cleanups.push(cleanup) }, 1, { script });
  const { worker: cloud, onod, crew: [tab] } = run;
  const { agentId } = tab;
  await lose(run, tab, "first");
  tab.work();
  tab.finish();
  await acknowledged(onod);

  const args = { agentId, requestId: "immediate", text: "second", delivery: "turn" };
  const held = () => tab.gate.state === "unconfirmed";
  let calls = 0, first = "Unasked", said = "Unasked", duplicate = false, explainsHold = false;
  return {
    async step(action) {
      if (calls === 2) return false;
      switch (action) {
        case "edit":
          if (tab.hasDraft) tab.deleteDraft();
          else tab.hasDraft = true;
          break;
        case "free":
          if (!held() || tab.hasDraft) return false;
          tab.freeItself();
          break;
        case "ask": {
          if (!calls && !held() && !tab.hasDraft) return false;
          const { result } = await cloud.rpc("tools/call", { name: "agents_prompt", arguments: args });
          const { error } = result.structuredContent;
          const state = error?.code === "busy" && error.data?.state;
          said = { dirty: "Dirty", composer: "Composer" }[state] ?? "Unasked";
          if (++calls === 1) first = said;
          duplicate = error?.data?.duplicate === true;
          explainsHold = /earlier delivery/.test(error?.message) && /composer may be empty/.test(error?.message);
          break;
        }
        default: throw new Error("unknown action " + action);
      }
      await acknowledged(onod);
      return true;
    },
    async snapshot() {
      const { agent } = await cloud.tool("agents_get", { agentId });
      const sent = onod.heard.filter(m => m.type === "deliver" && m.delivery.text === args.text).length;
      return {
        held: held(), draft: tab.hasDraft, idle: agent.status === "idle", calls, sent,
        first, said, duplicate, explains_hold: explainsHold,
      };
    },
  };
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
    } else outcome = await run.step(request.action.split("::").pop()) ? "took" : "refused";
    console.log(JSON.stringify({ outcome, state: await run.snapshot() }));
  }
} finally {
  await close();
}
