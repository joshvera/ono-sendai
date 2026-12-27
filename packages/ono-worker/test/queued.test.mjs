// What a queued prompt says that it waits for: MCP on one side, a simulated onod on the other, and the shipped Worker and
// Durable Object in between.
import assert from "node:assert/strict";
import { test } from "node:test";
import { eventually, got, team } from "./support/worker.mjs";

test("a queued prompt says what it waits for when it is sent and when it is asked about", async t => {
  const { worker: cloud, onod, boss, works } = await team(t);
  const asked = ({ requestId }) =>
    cloud.tool("agents_submission", { agentId: boss.agentId, submissionId: requestId });
  const turn = await works(boss);
  const answer = await cloud.tool("agents_prompt", { agentId: boss.agentId, requestId: "request-1", text: "go" });
  const sent = answer.submission;
  const behind = { reason: "turn", turnId: turn, ahead: 0 };
  assert.deepEqual(answer.waitsOn, behind);
  assert.deepEqual((await asked(sent)).waitsOn, behind);

  await cloud.disconnect(onod);
  await eventually(async () => (await asked(sent)).waitsOn?.reason === "host_offline", "the host to be offline");

  await cloud.connect(onod);
  boss.finish();
  await got(boss, "go");
  await eventually(async () => (await asked(sent)).submission.state !== "queued", "the prompt to be delivered");
  assert.equal((await asked(sent)).waitsOn, null);
});
