// A worker with several tabs, one after the other (RFD 0014, section 1). Nothing opens a second tab yet, so the stored state gets
// it here, between two runs of the worker.
import assert from "node:assert/strict";
import { test } from "node:test";
import { addTab } from "ono-otp/tabs";
import { empty } from "ono-otp/transition";
import { Draft } from "../../ono-otp/src/draft.ts";
import { LONGEST_CURSOR } from "../src/history.ts";
import { featuresOf } from "../src/protocol.ts";
import { Tab } from "./support/onod.ts";
import { said, Transcripts } from "./support/transcripts.mjs";
import { acknowledged, eventually, got, quiet, team, tokenOf } from "./support/worker.mjs";

const CONTEXT = { now: 0, inputId: "tabs", mailboxLimit: 50 };

/** The worker goes on in new tabs, and those before have ended. Only the first is in the name that everybody but onod uses. */
async function goesOn({ worker: cloud, onod }, worker, ...names) {
  await acknowledged(onod);
  await cloud.disconnect(onod);
  await cloud.change("sessions", worker.session, session => {
    const draft = new Draft({ ...empty, sessions: new Map([[session.id, session]]) }, CONTEXT);
    for (const name of names) addTab(draft, session.id, name);
    return draft.next.sessions.get(session.id);
  });
  for (const tab of onod.tabs.values()) {
    if (tab === worker) tab.ended = true;
  }
  const tabs = names.map(name => {
    const tab = new Tab(onod, name, worker.label);
    tab.ended = name !== names.at(-1);
    onod.tabs.set(name, tab);
    return tab;
  });
  await cloud.connect(onod);
  const tab = tabs.at(-1);
  tab.ready();
  const { agentId } = worker;
  await acknowledged(onod);
  await eventually(async () => (await cloud.tool("agents_get", { agentId })).agent.status === "idle", "the new tab to be idle");
  return tab;
}

let requests = 0;
async function ask(onod, message, answer) {
  const request = `tabs-${++requests}`;
  onod.say({ ...message, request });
  const { type: _type, request: _request, ...rest } =
    await eventually(() => onod.heard.find(heard => heard.type === answer && heard.request === request), answer);
  return rest;
}
const listOf = async (onod, session) => (await ask(onod, { type: "ask_unresolved", session }, "unresolved_list")).prompts;
const decide = async (onod, { key, seen }, action) =>
  (await ask(onod, { type: "decide", decision: { ...key, action, seen } }, "decide_result")).error;
const restart = (onod, session, apply) => ask(onod, { type: "restart", session, apply }, "restart_result");

/** A prompt to the second tab that nobody could confirm. The first tab has had turns. */
async function inDoubt(t) {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker], prompt } = all;
  for (let n = 0; n < 3; n++) {
    worker.work();
    worker.finish();
  }
  const tab = await goesOn(all, worker, "second");
  tab.takes = false;
  await prompt(worker, "build it");
  await eventually(() => tab.pasted.length === 1, "the paste");
  onod.crash();
  await cloud.connect(onod);
  await eventually(async () => (await cloud.view()).unresolved.length === 1, "the question to a person");
  tab.takes = true;
  return { ...all, worker, cloud, tab };
}
async function clear(cloud) {
  const [{ clear }] = await eventually(async () => {
    const { uncleared } = await cloud.view();
    return uncleared.length === 1 && uncleared;
  }, "the held tab");
  assert.deepEqual(await cloud.post("/api/clear", clear), [200]);
}

// ─── Prompts and decisions ───────────────────────────────────────────────────

test("a worker is prompted in its current tab, and everybody but onod knows it by its ID", async t => {
  const all = await team(t);
  const { worker: cloud, onod, boss, crew: [worker], prompt } = all;
  const tab = await goesOn(all, worker, "second");
  await prompt(worker, "go");
  await got(tab, "go");
  assert.deepEqual(worker.texts, []);
  tab.asks();
  await got(boss, "completed");
  assert.match(boss.texts[0], /second-e\d+/, "a turn of a later tab has its whole name");
  assert.ok((await cloud.view()).sessions.some(({ id, agentId }) => id === worker.session && agentId === worker.agentId));
  assert.ok(!onod.closes.includes(4403));
});

test("a person settles and clears the prompt of a second tab at the web, by the worker's ID", async t => {
  const { cloud, onod, tab, worker, prompt } = await inDoubt(t);
  const [open] = (await cloud.view()).unresolved;
  assert.deepEqual([open.agentId, open.key.session], [worker.agentId, worker.session]);
  assert.equal(open.hasTurnSince, false, "the first tab's turns are not after it");
  assert.deepEqual(await cloud.post("/api/settle", { ...open.key, action: "resend", seen: open.seen }), [200]);
  await clear(cloud);
  await got(tab, "build it", "build it");
  const clears = onod.heard.filter(({ type }) => type === "clear").map(({ clear }) => clear.session);
  assert.deepEqual(new Set(clears), new Set(["second"]));
  await prompt(worker, "next");
});

test("a host settles the prompt of a second tab by the tab, and of an older tab it hears that there is none", async t => {
  const { cloud, onod, tab, worker } = await inDoubt(t);
  const prompts = await listOf(onod, "second");
  const { unresolved: [shown] } = await cloud.view();
  assert.deepEqual(prompts, [{ ...shown, agentId: "mac:second", key: { ...shown.key, session: "second" } }]);
  assert.equal(prompts[0].hasTurnSince, false);
  assert.equal(await listOf(onod, worker.session), null);
  assert.match(await decide(onod, shown, "read"), /no such session/, "that is the name of its first tab");
  const linux = await cloud.host("linux");
  assert.equal(await listOf(linux, "second"), null);
  assert.match(await decide(linux, prompts[0], "read"), /no such session/);
  assert.equal(await decide(onod, prompts[0], "resend"), null);
  await clear(cloud);
  await got(tab, "build it", "build it");
});

// ─── Older tabs ──────────────────────────────────────────────────────────────

test("a prompt that an older tab took late is confirmed to its host, once", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  await goesOn(all, worker, "second", "third");
  const confirms = () => onod.heard.filter(({ type }) => type === "confirm").map(({ key }) => key);
  const keys = [worker.session, "second"].map(session => ({ message: "m", session, attempt: `of ${session}` }));
  for (const key of keys) onod.say({ type: "taken", key });
  await eventually(() => confirms().length === 2, "both to be confirmed");
  assert.deepEqual(confirms(), keys);
  await cloud.disconnect(onod);
  await cloud.connect(onod);
  await quiet();
  assert.equal(confirms().length, 2, "nothing is kept of them");
});

test("a confirmation that has no answer is said again on the next connection, to the current tab", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker], prompt } = all;
  const tab = await goesOn(all, worker, "second");
  // The host is gone before its answer is.
  const hear = onod.hear.bind(onod);
  onod.hear = message => message.type === "confirm" ? undefined : hear(message);
  await prompt(worker, "go");
  await got(tab, "go");
  const confirms = () => onod.heard.filter(({ type }) => type === "confirm").map(({ key }) => key);
  await eventually(() => confirms().length > 0, "the first");
  await cloud.disconnect(onod);
  onod.links.length = 0;
  const before = confirms().length;
  onod.hear = hear;
  await cloud.connect(onod);
  await eventually(() => confirms().length > before, "the second");
  assert.deepEqual(confirms().at(-1), confirms()[0]);
  assert.equal(confirms()[0].session, "second");
  await eventually(async () => (await cloud.stored("pendingConfirmations")).length === 0, "the answer");
});

test("an older tab's event is acknowledged and changes nothing, and no other host may send one", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  await goesOn(all, worker, "second", "third");
  const event = { type: "ended", reason: "crashed", stranded: true, evidence: null };
  for (const session of [worker.session, "second"]) onod.log({ id: `late-${session}`, session, sequence: 99, event });
  await acknowledged(onod);
  assert.equal((await cloud.tool("agents_get", { agentId: worker.agentId })).agent.status, "idle");
  for (const session of [worker.session, "second", "third"]) {
    const linux = await cloud.host("linux");
    linux.log({ id: `foreign-${session}`, session, sequence: 1, event });
    await eventually(() => linux.closes.includes(4403), `a word about ${session} to be refused`);
  }
  assert.equal((await cloud.tool("agents_get", { agentId: worker.agentId })).agent.status, "idle");
  assert.ok(!onod.closes.includes(4403));
});

test("an event of a second tab that comes too early is refused by the tab's name", async t => {
  const all = await team(t);
  const { onod, crew: [worker] } = all;
  await goesOn(all, worker, "second");
  onod.say({ type: "event", event: { id: "early", session: "second", sequence: 99, event: { type: "working" } } });
  const refused = await eventually(() => onod.heard.find(({ type }) => type === "refused"));
  assert.deepEqual(refused, { type: "refused", session: "second", id: "early", error: { code: "sequence_gap", session: "second", expected: 2 } });
});

test("a rename of an older tab is taken once, and the worker keeps its name", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  await goesOn(all, worker, "second", "third");
  const nameOf = async () => (await cloud.tool("agents_get", { agentId: worker.agentId })).agent.name;
  const name = await nameOf();
  const told = () => onod.heard.filter(({ type, session }) => type === "name" && session !== "third");
  onod.heard.length = 0;
  for (const session of [worker.session, "second"]) {
    onod.tabs.get(session).rename("Late");
    await eventually(() => told().some(heard => heard.session === session), `${session} to hear that it is taken`);
  }
  assert.deepEqual(told(), [worker.session, "second"].map(session => ({ type: "name", session, label: "Late", taken: 1 })));
  assert.equal(await nameOf(), name);
  // onod says each rename again that nobody has taken.
  const said = [];
  const say = onod.say.bind(onod);
  onod.say = message => {
    said.push(message.type);
    say(message);
  };
  await cloud.disconnect(onod);
  await cloud.connect(onod);
  await quiet();
  assert.ok(!said.includes("renamed"));
});

// ─── Commands ────────────────────────────────────────────────────────────────

test("agents_configure and agents_delete of a worker on its second tab get the host's answer", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  const tab = await goesOn(all, worker, "second");
  const { agentId } = worker;
  assert.equal((await cloud.tool("agents_configure", { agentId, thinkingLevel: "high" })).agent.id, agentId);
  await cloud.tool("agents_delete", { agentId, mode: "archive" });
  assert.deepEqual(onod.heard.filter(({ type }) => type === "host_command").slice(-2).map(({ command: { name }, session }) => [name, session]),
    [["agents_configure", "second"], ["agents_delete", "second"]]);
  assert.equal(tab.ended, true);
});

for (const refusal of [null, "Rex said no"]) {
  test(`agents_wake of a worker whose second tab is being opened hears that it ${refusal === null ? "is open" : "failed"}`, async t => {
    const all = await team(t);
    const { worker: cloud, onod, crew: [worker] } = all;
    const { agentId, session } = worker;
    // A wake of an ended worker leaves an open command. Here it is one of the worker's own next tab.
    worker.end("normal", false);
    await acknowledged(onod);
    onod.answers = false;
    const first = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId } }).catch(() => null);
    const command = await eventually(() => onod.heard.findLast(({ command }) => command?.name === "agents_wake"));
    await cloud.disconnect(onod);
    await cloud.change("pendingHostCommands", command.request, stored => ({ ...stored, worker: session, session: "second" }));
    await first;
    await cloud.change("sessions", session, old => ({ ...old, ended: null, sequence: 0, tabs: [session, "second"] }));
    await cloud.connect(onod);
    const waking = cloud.rpc("tools/call", { name: "agents_wake", arguments: { agentId } });
    const repeat = await eventually(() => onod.heard.find(({ command, session: tab }) => command?.name === "agents_wake" && tab === "second"));
    await quiet();
    onod.refusal = refusal;
    onod.carryOut(repeat);
    const { result: { structuredContent } } = await waking;
    if (refusal === null) assert.equal(structuredContent.agent.id, agentId);
    else assert.equal(structuredContent.error.message, refusal);
  });
}

test("ono restart names a tab, and so does its answer", async t => {
  const all = await team(t);
  const { onod, boss } = all;
  const tab = await goesOn(all, boss, "second");
  assert.deepEqual(await restart(onod, "second", false), { successor: null, role: "same", error: null });
  const denied = await restart(onod, "second", true);
  assert.equal(denied.applyFailed, true);
  assert.match(denied.error, /ended/);
  assert.match((await restart(onod, boss.session, false)).error, /no such session/, "that is its first tab");
  tab.end("normal", false);
  await acknowledged(onod);
  assert.match((await restart(onod, boss.session, true)).error, /no such session/);
  const { successor, role, error } = await restart(onod, "second", true);
  assert.deepEqual([role, error], ["new", null]);
  assert.deepEqual(await restart(onod, "second", false), {
    successor, role: "new", error: null, recovery: "orchestrator", roles: [{ role: "orchestrator", holder: "new", waits: false }],
  });
  const next = await eventually(() => onod.tabs.get(successor), "its tab");
  next.ready();
  await goesOn(all, next, "third");
  assert.equal((await restart(onod, "second", false)).successor, "third");
});

test("ono adopt of a worker's current tab finds that it has been adopted", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  await goesOn(all, worker, "second");
  assert.deepEqual(await ask(onod, { type: "adopt", session: "second", name: null, emoji: null }, "adopt_result"),
    await ask(onod, { type: "adopt", session: all.boss.session, name: null, emoji: null }, "adopt_result"));
  assert.equal((await cloud.view()).sessions.length, 2);
});

test("ono adopt of an older tab finds nobody, also if it has the worker's ID", async t => {
  const all = await team(t);
  const { worker: cloud, onod, crew: [worker] } = all;
  await goesOn(all, worker, "second", "third");
  const adopt = (session, name) => ask(onod, { type: "adopt", session, name, emoji: null }, "adopt_result");
  const nobody = await adopt("nobody", null);
  assert.notEqual(nobody.error, null);
  for (const session of [worker.session, "second"]) {
    for (const name of [null, "Other"]) assert.deepEqual(await adopt(session, name), nobody);
  }
  assert.deepEqual(await adopt("third", null), { error: null });
  assert.equal((await cloud.view()).sessions.length, 2);
});

test("agents_create accepts each tab of an ended worker only while the conversation is free", async t => {
  const all = await team(t);
  const { worker: cloud, onod, project, crew: [worker] } = all;
  const tab = await goesOn(all, worker, "second", "third");
  tab.end("normal", false);
  await acknowledged(onod);
  const args = (host, name) => ({
    idempotencyKey: `again-${host}-${name}`, harness: "claude-code", workspace: "file://mac/w", projectId: project.id, sessionId: `${host}:${name}`,
  });
  for (const name of [worker.session, "second", "third"]) {
    const request = args("mac", name);
    const { agent, created } = await cloud.tool("agents_create", request);
    assert.equal(created, true);
    const open = onod.heard.findLast(({ type }) => type === "host_command");
    assert.equal(open.resumedFrom, "third");
    const replay = await cloud.tool("agents_create", request);
    assert.deepEqual([replay.created, replay.agent.id], [false, agent.id]);
    assert.equal((await cloud.tool("agents_wake", { agentId: worker.agentId })).agent.id, agent.id);
    const other = args("mac", name === "third" ? "second" : "third");
    assert.equal(await cloud.refused("agents_create", { ...other, idempotencyKey: "competing-" + name }), "unsupported");
    assert.equal(await cloud.refused("agents_create", args("linux", name)), "unknownAgent");
    onod.tabs.get(open.session).end("normal", false);
    await acknowledged(onod);
  }
  assert.equal(await cloud.refused("agents_create", args("mac", "nobody")), "unknownAgent");
  assert.equal(await cloud.refused("agents_get", { agentId: "mac:second" }), "unknownAgent", "an agent has one ID");
});

test("an onod says that it knows agents_park with the name park", () => {
  assert.deepEqual(featuresOf("effort,park,later"), ["effort", "park"]);
  assert.deepEqual(featuresOf(null), []);
});

// ─── Transcripts ─────────────────────────────────────────────────────────────

const page = async (cloud, args) => {
  const response = await cloud.fetch("/mcp", { method: "POST", token: tokenOf("vera", "mcp"), body: JSON.stringify({
    jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "agents_history", arguments: args },
  }) });
  const { result: { isError, structuredContent } } = await response.json();
  return isError ? structuredContent.error.code : structuredContent;
};
const texts = ({ items }) => items.map(({ text }) => text);

/** Three tabs with two pages each, unless `pages` says otherwise. As onod, it gives the older page for a cursor from the end. */
async function threeTabs(t, pages = {}) {
  const all = await team(t);
  const { worker: cloud, crew: [worker] } = all;
  await goesOn(all, worker, "second", "third");
  const host = await Transcripts.open(cloud, worker.agentId);
  const own = { [worker.session]: ["a1", "a2"], second: ["b1", "b2"], third: ["c1", "c2"], ...pages };
  let answered = host.asked.length;
  const answer = async () => {
    const request = await host.request(answered++);
    const all = own[request.session];
    if (typeof all === "string") return host.refuse(request, all);
    const step = request.from === "end" ? -1 : 1;
    const at = request.cursor === null ? (step === 1 ? 0 : all.length - 1) : Number(request.cursor);
    const next = at + step;
    host.page(request, all.length === 0 ? [] : [said(all[at], "user", all[at])],
      { cursor: all[next] === undefined ? null : String(next) });
  };
  /** One read with as many requests to the host as it takes. */
  const read = async (args, requests = 1) => {
    const reading = page(cloud, { agentId: worker.agentId, limit: 1, ...args });
    for (let n = 0; n < requests; n++) await answer();
    return reading;
  };
  return { ...all, cloud, worker, host, read };
}

for (const [from, expected] of [["start", ["a1", "a2", "b1", "b2", "c1", "c2"]], ["end", ["c2", "c1", "b2", "b1", "a2", "a1"]]]) {
  test(`the transcript of three tabs is read from the ${from}, and no page spans two`, async t => {
    const { read, host } = await threeTabs(t);
    const before = host.asked.length;
    const found = [];
    let cursor;
    do {
      const got = await read({ from, ...(cursor && { cursor }) });
      found.push(...texts(got));
      cursor = got.nextCursor;
    } while (cursor !== undefined);
    assert.deepEqual(found, expected);
    assert.equal(host.asked.length - before, 6);
  });
}

test("a newest tab with nothing in it is passed over from the end, and read last from the start", async t => {
  // What onod says before the first hook, and after it.
  for (const third of ["unsupported", []]) {
    const { read } = await threeTabs(t, { third });
    const isMissing = third === "unsupported" && { partial: true };
    const { items, nextCursor: _next, ...more } = await read({ from: "end" }, 2);
    assert.deepEqual([texts({ items }), more], [["b2"], { ...isMissing }], "what the newest tab lacks is missing from this page too");
    const { nextCursor: cursor } = await read({ from: "start", cursor: "1.1" });
    assert.deepEqual(await read({ from: "start", cursor }), { items: [], ...isMissing });
  }
  const { read } = await threeTabs(t, { third: "pending" });
  assert.equal(await read({ from: "end" }), "historyPending", "that tab has something to come");
});

test("a turn is asked of the tab in its name, and one of no tab of the worker's is onod's to refuse", async t => {
  const { read, host, worker } = await threeTabs(t);
  const askedOf = async turnId => {
    await read({ turnId, from: "start" });
    return host.asked.at(-1).session;
  };
  assert.equal(await askedOf("second:4"), "second");
  assert.equal(await askedOf("third:1"), "third");
  assert.equal(await askedOf(`${worker.session}:1`), worker.session);
  assert.equal(await askedOf("elsewhere:1"), worker.session);
  const { nextCursor: next } = await read({ turnId: "second:4", from: "start" });
  const last = await read({ turnId: "second:4", from: "start", cursor: next });
  assert.deepEqual([texts(last), last.nextCursor], [["b2"], undefined], "a turn is all in one tab");
  const count = host.asked.length;
  assert.equal(await read({ turnId: "third:1", from: "start", cursor: next }, 0), "staleCursor");
  assert.equal(host.asked.length, count);
});

test("a cursor that was handed out before the second tab goes on in the first, and one of a tab that is not there is stale", async t => {
  const { read } = await threeTabs(t);
  assert.deepEqual(texts(await read({ from: "start", cursor: "1" })), ["a2"]);
  assert.equal(await read({ from: "start", cursor: "3.1" }, 0), "staleCursor");
});

test("the place of a tab counts against the longest cursor", async t => {
  const { read, host } = await threeTabs(t);
  const count = host.asked.length;
  assert.equal(await read({ from: "start", cursor: `1.${"1".repeat(LONGEST_CURSOR - 1)}` }, 0), "staleCursor");
  assert.equal(host.asked.length, count);
  const own = "1".repeat(LONGEST_CURSOR - 2);
  const reading = read({ from: "start", cursor: `1.${own}` }, 0);
  const request = await host.request(count);
  assert.deepEqual([request.session, request.cursor], ["second", own]);
  host.refuse(request, "stale_cursor");
  assert.equal(await reading, "staleCursor");
});

test("a cursor between two tabs is of one worker, one end and no turn", async t => {
  const { read, host } = await threeTabs(t);
  for (const [from, other, last, items] of [["start", "end", "0.1", ["b1"]], ["end", "start", "2.0", ["b2"]]]) {
    const { nextCursor: cursor } = await read({ from, cursor: last });
    assert.deepEqual(texts(await read({ from, cursor })), items);
    const count = host.asked.length;
    assert.equal(await read({ from: other, cursor }, 0), "staleCursor");
    assert.equal(await read({ from, cursor, turnId: "second:1" }, 0), "staleCursor");
    assert.equal(await read({ from, cursor: cursor.replace("second", "another") }, 0), "staleCursor", "one of another worker's");
    assert.equal(host.asked.length, count);
  }
});

test("a worker with one tab has onod's own cursors, and onod gets whatever a caller says", async t => {
  const { worker: cloud, crew: [worker] } = await team(t);
  const host = await Transcripts.open(cloud, worker.agentId);
  const reading = args => page(cloud, { agentId: worker.agentId, limit: 1, ...args });
  const first = reading({});
  host.page(await host.request(0), [said("a", "user", "a")], { cursor: "1-ab-0" });
  assert.equal((await first).nextCursor, "1-ab-0");
  const last = reading({ cursor: "1-ab-0" });
  const request = await host.request(1);
  assert.equal(request.cursor, "1-ab-0");
  host.page(request, []);
  assert.equal((await last).nextCursor, undefined);
  for (const [n, cursor] of ["0.", "0.1-ab-0", "1.1-ab-0", `0.start-${worker.session}`, `0.end-${worker.session}`].entries()) {
    const read = reading({ cursor });
    const request = await host.request(2 + n);
    assert.deepEqual([request.session, request.cursor], [worker.session, cursor]);
    host.refuse(request, "stale_cursor");
    assert.equal(await read, "staleCursor");
  }
});
