// Real WebSocket and durable account, with the test host supplying only the
// evidence and digest which onod would have obtained from the local store.
import assert from "node:assert/strict";
import { test } from "node:test";
import { eventually, team } from "./support/worker.mjs";

test("a host opts into the inbox on each connection and a retry gets one receipt and one hint", async t => {
  const { worker, onod, project, boss, crew: [eng] } = await team(t);
  const projectId = project.id;
  await worker.tool("projects_update", { projectId, workerRoles: { eng: "Build" } });
  await worker.asViewer("projects_role", { projectId, role: "eng", session: eng.agentId });
  const greets = () => onod.heard.filter(m => m.type === "hello");
  const reconnect = async features => {
    const count = greets().length;
    await worker.disconnect(onod);
    onod.features = features;
    await worker.connect(onod);
    return eventually(() => greets()[count], "hello after reconnect");
  };
  let n = 0;
  const ask = async (tab, query) => {
    const request = "q" + ++n;
    onod.say({ type: "inbox", request, session: tab.session, project: projectId, query });
    const result = await eventually(() => onod.heard.find(m =>
      m.type === "inbox_result" && m.request === request), "inbox reply");
    return result.answer;
  };
  const legacy = onod.features;
  assert.ok(!greets()[0].features.includes("inbox"));
  assert.ok((await reconnect(legacy + ",inbox")).features.includes("inbox"));
  const offer = { kind: "commit", task: "rain", operation: "send-rain", first: boss.session,
    conversation: "topic", digest: "a".repeat(64), write: { kind: "offer", as: "orchestrator", home: "eng" } };
  const written = await ask(boss, offer);
  assert.deepEqual(written, { kind: "written", position: 1, digest: offer.digest });
  await eventually(() => eng.texts.length, "inbox hint");
  assert.match(eng.texts[0], /inbox/);
  assert.ok(!eng.texts[0].includes(offer.digest));
  assert.deepEqual(await ask(boss, offer), written);
  const view = await ask(eng, { kind: "list", role: "eng" });
  assert.equal(view.kind, "snapshot");
  assert.equal(view.tasks[0].waiting_for, "eng");
  assert.deepEqual(view.tasks[0].entries.map(e => e.digest), [offer.digest]);
  assert.equal(view.tasks[0].entries[0].session, boss.session);
  assert.equal(view.tasks[0].entries[0].conversation, undefined);
  assert.equal(eng.texts.length, 1);
  assert.ok(!(await reconnect(legacy)).features.includes("inbox"));
  assert.ok((await reconnect(legacy + ",inbox")).features.includes("inbox"));
  assert.deepEqual(await ask(eng, { kind: "entry", digest: offer.digest }), view);

  // A daemon with only the earlier inbox protocol never gets head data.
  const heads = { kind: "heads", task: offer.task };
  assert.equal((await ask(eng, heads)).kind, "refused");
  const modern = legacy + ",inbox,records";
  assert.ok((await reconnect(modern)).features.includes("records"));
  const initial = await ask(eng, heads);
  assert.deepEqual(initial, { kind: "heads", session: eng.session, heads: [] });
  const head = { task: offer.task, owner: "eng", record: "d".repeat(64), revision: 1,
    request: "e".repeat(64), operation: "f".repeat(64) };
  const commit = { kind: "record", session: initial.session, head, previous: null, ordinary: true, offer: offer.digest };
  assert.equal((await ask(eng, commit)).kind, "refused");
  assert.deepEqual(await ask(eng, heads), initial);
  const accept = { ...offer, first: eng.session, operation: "take-rain", digest: "b".repeat(64),
    conversation: "work", write: { kind: "accept", head: offer.digest, challenges: [] } };
  assert.equal((await ask(eng, accept)).kind, "written");
  const recorded = await ask(eng, commit);
  assert.deepEqual(recorded, { kind: "recorded", request: head.request });
  assert.ok(!(await reconnect(legacy + ",inbox")).features.includes("records"));
  assert.equal((await ask(eng, commit)).kind, "refused");
  assert.ok((await reconnect(modern)).features.includes("records"));
  assert.deepEqual(await ask(eng, commit), recorded);
  assert.deepEqual(await ask(eng, heads), { ...initial, heads: [head] });
});
