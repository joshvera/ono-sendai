// A real, long-lived ono mcp handoff. The socket endpoint plays different
// versions of onod and can drop a reply after receiving the entire request.
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmdirSync } from "node:fs";
import { createServer } from "node:net";
import { createInterface } from "node:readline";
import { resolve } from "node:path";

process.chdir(resolve(import.meta.dirname, "../../.."));
const binary = process.argv[2] ?? execFileSync("cargo",
  ["build", "--locked", "-p", "ono", "--bin", "ono", "--message-format=json"], { encoding: "utf8" })
  .trim().split("\n").map(line => JSON.parse(line)).find(item => item.executable && item.target.name === "ono").executable;
const dir = mkdtempSync("/tmp/record-mcp-");
const socket = dir + "/daemon";
const reference = { locator: "review", sha256: "7".repeat(64) };
const proposal = {
  task: "rain", operation: "record-rain", expected: null,
  next: { owner: "eng", decision: reference, acceptance: reference, evidence: [],
    starts: [{ id: "build", against: 1, how: { product: { kind: "build", receipt: "job-1" } }, late: { claimed: null } }] },
};
let child, replies, state, active, count;
const server = createServer(connection => {
  createInterface({ input: connection }).once("line", line => {
    const request = JSON.parse(line);
    if (request.type === "status") {
      state.probes++;
      const status = { version: "0.1.0", pid: 7, rex: "example.sock", rex_error: null, sessions: 1, inbox: true };
      if (active !== "legacy") status.records = true;
      connection.end(JSON.stringify({ type: "status", status }) + "\n");
    } else {
      state.sent++;
      state.intact = request.type === "record" && request.proposal.operation === proposal.operation &&
        request.proposal.next.starts[0].late?.claimed === null && request.sign.sign.Claude?.tool_use_id === "call-" + count;
      if (active === "lose") connection.end();
      else connection.end(JSON.stringify({ type: "inbox", answer: { saved: "rain" } }) + "\n");
    }
  });
});
server.listen(socket);
await once(server, "listening");
async function stop() {
  if (child && child.exitCode === null) {
    const done = once(child, "exit");
    child.stdin.end();
    await done;
  }
}
async function ask(method, params) {
  const id = ++count;
  child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, id, params }) + "\n");
  const reply = JSON.parse((await replies.next()).value);
  if (reply.id !== id || !reply.result) throw new Error(JSON.stringify(reply));
  return reply.result;
}
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const input = JSON.parse(line);
    if (input.op === "quit") break;
    if (input.op === "reset") {
      await stop();
      child = spawn(binary, ["mcp", "handoff"], { env: { ...process.env, ONO_SOCKET: socket }, stdio: ["pipe","pipe","inherit"] });
      replies = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
      state = { probes: 0, sent: 0, intact: true, schema: false, result: "Quiet" };
      count = 0;
    } else {
      active = input.action.split("::").at(-1);
      if (active === "list_tools") {
        const { tools } = await ask("tools/list", {});
        const record = tools.find(tool => tool.name === "record");
        const start = record.inputSchema.properties.next.properties.starts.items;
        const claim = start.properties.late.properties.claimed;
        state.schema = claim.oneOf?.some(x => x.type === "null") === true &&
          claim.oneOf.some(x => x.type === "integer" && x.minimum === 1) && !record.annotations.readOnlyHint;
      } else {
        const result = await ask("tools/call", { name: "record", arguments: proposal,
          _meta: { "claudecode/toolUseId": "call-" + (count + 1) } });
        const text = result.content[0].text;
        if (process.env.TRACE_MCP) console.error(text);
        state.result = !result.isError && text.includes("rain") ? "Receipt"
          : result.isError && text.includes("does not support record writes") ? "Unsupported"
          : result.isError && text.includes("may have counted") && text.includes("same operation ID") ? "Uncertain" : "Quiet";
      }
    }
    console.log(JSON.stringify({ outcome: "took", state: { ...state, phase: count } }));
  }
} finally {
  await stop();
  server.close();
  await once(server, "close");
  rmdirSync(dir);
}
