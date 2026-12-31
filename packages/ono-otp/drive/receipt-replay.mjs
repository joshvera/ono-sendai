// Feed the worker's deliveries to onod and the log's events and receipts back
// to the worker. Only the connection, Rex, Claude and the clocks are simulated.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { sessionStatus, submission } from "#otp/queries";
import { waitsOn } from "#otp/queued";
import { Account } from "../test/helpers.mjs";

const fault = process.argv[2];
const [command, ...args] = fault
  ? [process.execPath, "crates/onod/drive/mutant.mjs", "receipt_replay", fault]
  : ["cargo", "run", "-q", "--locked", "-p", "onod", "--example", "receipt_replay"];
const child = spawn(command, args, { stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
let host;
async function onod(request) {
  child.stdin.write(JSON.stringify(request) + "\n");
  const { value, done } = await lines.next();
  if (done) throw new Error("onod stopped before answering");
  host = JSON.parse(value);
}

let w, session, ack, offers;
const online = () => w.state.hosts.get("h").online;
const freed = () => host.gate || host.pastes === 2;
const tab = () => w.state.sessions.get(session);
const next = () => submission(w.state, session, "next").value;

async function deliveries(out) {
  for (const { delivery } of out) {
    const { text, ...key } = delivery;
    if (text === "next") offers++;
    await onod({ deliver: delivery });
    w.answer(key, host.result);
    // Only the follow-up gets its hook. Its alarm asks for the durable receipt.
    if (text === "next" && host.result.state === "typing") {
      await onod("take");
      w.clock = Math.max(w.clock, w.alarmAt);
      w.must({ type: "alarm" });
      assert.deepEqual(w.delivery().key, key);
      await onod({ deliver: w.sent("deliver")[0].delivery });
      w.answer(key, host.result);
      assert.equal(next().status, "delivered");
    }
  }
}

// Outgoing::add_news emits events before outstanding receipts. Requests
// already sent by the worker precede its acknowledgement on the same link.
async function news(reconnect = false) {
  const out = reconnect ? w.sent("deliver") : [];
  await onod("news");
  for (const event of host.events) {
    w.must({ type: "event", event: { ...event, session } });
    out.push(...w.sent("deliver"));
  }
  if (reconnect) {
    w.must({ type: "unresolved", key: { ...host.unresolved, session } });
    ack = w.sent("ack_unresolved")[0].key;
  }
  await deliveries(out);
}

async function reset() {
  w = new Account();
  offers = 0;
  w.online("h", ["recovery"]);
  session = w.open(null);
  await onod("reset");
  await news();
  assert.ok(w.prompt(session, "first"));
  await deliveries(w.sent("deliver"));
  w.offline();
  await onod("turn");
  assert.ok(host.unresolved);
}

async function step(action) {
  switch (action) {
    case "free_tab":
      if (freed()) return false;
      await onod("free");
      if (online()) await news();
      break;
    case "reconnect":
      if (online()) return false;
      w.online("h", ["recovery"]);
      await news(true);
      break;
    case "lose_ack":
      if (!online() || !host.unresolved) return false;
      w.offline();
      break;
    case "acknowledge_then_follow_up":
      if (!online() || !host.unresolved) return false;
      await onod({ ack });
      await news();
      // Let any alarm for the first attempt run before submitting the second.
      w.pass(1);
      assert.equal(sessionStatus(tab()), "idle");
      assert.ok(w.prompt(session, "next", "followUp"));
      assert.equal(w.response.waitsBehind, null);
      await deliveries(w.sent("deliver"));
      w.pass(11);
      if (next().status === "queued") {
        assert.equal(sessionStatus(tab()), "idle");
        assert.equal(next().updatedAt, next().createdAt);
        assert.deepEqual(waitsOn(w.state, session, "next"), { reason: "unconfirmed" });
      }
      break;
    default: throw new Error(action);
  }
  return true;
}

try {
  for await (const line of createInterface({ input: process.stdin })) {
    const request = JSON.parse(line);
    if (request.op === "quit") break;
    let outcome;
    if (request.op === "reset") await reset();
    else outcome = await step(request.action.split("::").pop()) ? "took" : "refused";
    const state = {
      freed: freed(), online: online(), ready: online() && tab().ready,
      unconfirmed: w.status("first") === "unconfirmed", acknowledged: host.unresolved === null,
      queued: next()?.status === "queued", offers, pastes: host.pastes,
    };
    console.log(JSON.stringify({ outcome, state }));
  }
} finally {
  child.stdin.end();
}
