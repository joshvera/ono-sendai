import assert from "node:assert/strict";
import test from "node:test";
import { callTool } from "../src/index.ts";
import { Stub } from "./stub.ts";

function account(waitsOn) {
  const otp = new Stub();
  otp.add({ id: "w1" });
  otp.waitsOn = waitsOn;
  return otp;
}

async function ok(otp, name, args) {
  const outcome = await callTool(otp, { name, arguments: args });
  assert.equal(outcome.ok, true, JSON.stringify(outcome));
  assert.equal(outcome.result.isError, undefined, JSON.stringify(outcome.result.structuredContent));
  return outcome.result.structuredContent;
}

test("agents_prompt and agents_submission say what a queued prompt waits for", async () => {
  for (const [waitsOn, wire] of [
    [{ reason: "unconfirmed" }, { reason: "unconfirmed" }],
    [{ reason: "tab_held", hold: "dirty" }, { reason: "tab_held", hold: "dirty" }],
    [{ reason: "turn", turn: "w1:7", ahead: 2 }, { reason: "turn", turnId: "w1:7", ahead: 2 }],
    [null, null],
  ]) {
    const otp = account(waitsOn);
    const args = { agentId: "mac:w1", requestId: "request-1", text: "go" };
    assert.deepEqual((await ok(otp, "agents_prompt", args)).waitsOn, wire);
    const polled = await ok(otp, "agents_submission", { agentId: "mac:w1", submissionId: "mac:request-1" });
    assert.deepEqual(polled.waitsOn, wire);
  }
});
