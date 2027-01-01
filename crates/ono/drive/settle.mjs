// Drives "ono settle", onod and the shipped ono-worker in workerd through specs/settle.spock. spock test starts it with a model and,
// for a control, the rule to break.
//
// The driver has the wire between onod and the worker, and says when a message arrives. Rex and the agents' tabs are those of the worker's
// tests (test/support/onod.ts), on the same connection. An administrator is played by examples/settle.rs. No sudo runs, and /etc is not read.
//
// A state is only shown once something shows it. Silence shows nothing: whoever is said to wait was seen waiting by onod, in the same call, on
// the same connection to the worker and at the same time of onod's clock. Without that the drive fails, which is no divergence.
// That nobody sent anything else is silence too. So onod first answers on its connection to the worker that it has nothing left to send.
//
// After the fault, or the model, come conditions. None of them may change what is seen:
//   --delayed  the call reaches onod long after it was made
//   --beside   an approved agent and two "ono settle" wait as well. They are in no state, but have to be answered
//   --stale    looks arrive that differ from the right one in one part
//   --held     onod cannot look again for a while after its clock has moved
//   --gap=...  something never arrives. See settle-gaps.mjs
import { spawn } from "node:child_process";
import { chmodSync, existsSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { breaking } from "../../../packages/ono-worker/test/support/breaking.mjs";
import { Onod } from "../../../packages/ono-worker/test/support/onod.ts";
import { accessFor, bundled, eventually, tokenOf, Worker } from "../../../packages/ono-worker/test/support/worker.mjs";

const all = { losses: 1, agent: false, printed: false, others: false, turn: false, older: false, late: false, impatience: false, sudoAsks: true };
const models = {
  driven_run: { ...all, losses: 2, older: true },
  driven_with_losses: { ...all, losses: 2 },
  driven_with_another_attempt: { ...all, agent: true },
  driven_with_an_older_worker: { ...all, late: true },
  silent_twice: { ...all, losses: 2, late: true },
  late_password: { ...all, late: true, lastPassword: true },
  agent_deadline: { ...all, agent: true, late: true },
  driven_beside_an_agent: { ...all, agent: true },
  driven_in_two_terminals: { ...all, losses: 0, printed: true, turn: true },
  driven_beside_ono_web: { ...all, others: true, turn: true },
  driven_given_up: { ...all, older: true, impatience: true },
  driven_without_a_password: { ...all, losses: 0, agent: true, printed: true, impatience: true, sudoAsks: false },
};
// [source file, expression that occurs once, replacement]
const broken = {
  an_old_approval_settles_the_next_attempt: ["ono-otp/src/host.ts",
    "const pending = draft.next.unresolved.find(other => sameKey(other.key, key));",
    "const pending = draft.next.unresolved.find(other => other.key.session === key.session);"],
  a_second_use_is_a_yes: ["ono-worker/src/account.ts", 'return ok ? null : "Nobody has', 'return ok ? null : null && "Nobody has'],
  the_token_of_agents_settles: ["ono-worker/src/account.ts",
    'if (principal.role !== "viewer") return refuse({ code: "forbidden" }, 403);', ""],
};

const words = process.argv.slice(2);
const [model, fault] = words.filter(word => !word.startsWith("--"));
const size = models[model];
if (!size) throw new Error("unknown model " + model);
const CONDITIONS = ["--delayed", "--beside", "--stale", "--held", "--gap=connect", "--gap=exit", "--gap=answer", "--gap=recheck"];
const conditions = words.filter(word => word.startsWith("--"));
for (const condition of conditions) if (!CONDITIONS.includes(condition)) throw new Error("unknown condition " + condition);
const has = condition => conditions.includes("--" + condition);
const inWorker = broken[fault];

const script = await bundled("../../src/index.ts", inWorker ? [breaking(fault, inWorker)] : []);

// ─── The programs ────────────────────────────────────────────────────────────

const [command, ...args] = fault && !inWorker ? ["node", "crates/onod/drive/mutant.mjs", "settle", fault, "daemon"]
  : ["cargo", "run", "-q", "--locked", "-p", "ono", "--example", "settle", "--", "daemon"];
const host = spawn(command, args, { stdio: ["pipe", "pipe", "inherit"] });
/** What went wrong while no step looked. The step that waits fails at once, or else the next one. */
let trouble = null;
const fails = error => { trouble ??= error; };
let isEnding = false;
const hostIsGone = new Promise(resolve => host.on("close", resolve));
host.on("exit", (code, signal) => {
  if (!isEnding) fails(new Error("onod's example ended with " + (code ?? signal)));
});
host.stdin.on("error", fails);
let heard = () => {};
createInterface({ input: host.stdout }).on("line", line => {
  try {
    heard(JSON.parse(line));
  } catch (error) {
    fails(error);
  }
});
const order = (op, more = {}) => host.stdin.write(JSON.stringify({ op, ...more }) + "\n");

const cleanups = [];
// Each run has an account of its own.
const ACCOUNTS = 1_000;
let worker, accounts = [];
async function nextAccount() {
  if (!accounts.length) {
    for (const cleanup of cleanups.splice(0)) await cleanup();
    accounts = Array.from({ length: ACCOUNTS }, (_, n) => "a" + n);
    worker = await Worker.start({ after: cleanup => cleanups.push(cleanup) }, { access: accessFor(accounts), script });
  }
  return accounts.pop();
}

// ─── One run ─────────────────────────────────────────────────────────────────

const ANSWERS = { Read: "--read", Resend: "--retry", Release: "--release" };
const ACTIONS = { read: "Read", resend: "Resend", release: "Release" };
const BEFORE_A_HELLO = ["hello_comes", "hello_is_late", "ono_settle", "agent_asks_onod", "connection_breaks"];
const some = value => value === null ? "None" : { Some: value };
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
/** How long evidence may take. Not by onod's clock, which stands still. */
const WATCHDOG = 5_000;
/** Until `look` finds what shows it. Nothing is concluded from the time that has passed, except that the drive has failed. */
async function shown(what, look, details = () => "", ms = WATCHDOG) {
  const end = performance.now() + ms;
  let isLast = false;
  while (true) {
    if (trouble) throw trouble;
    if (look()) return;
    if (isLast) throw new Error(`no evidence of ${what} in ${ms} ms. ${details()}`);
    // If this process stood still itself, what arrived meanwhile is heard first.
    isLast = performance.now() >= end;
    await pause(isLast ? 20 : 1);
  }
}

/** How long a call, or onod, is held back. Longer than what was once taken for an answer. */
const HELD = 400;
/** What onod's clock says of the worker's silence: before the last millisecond for its hello, and after it. */
const ALMOST = 1_999;

/** Every "ono settle" that runs. */
const children = new Set();

/** What "ono settle" said, or onod to an agent. */
function saidIn(text) {
  const found = [
    [/^settled: /m, "Done"], [/Nobody has to decide about this prompt any more/, "Refused"], [/there is no prompt to/, "NoPrompt"],
    [/Nothing is settled yet/, "NeedsApproval"], [/no administrator approved it/, "NoPassword"],
    [/sudo asks for no password here/, "SudoAsksNobody"], [/is too old to settle a prompt/, "TooOld"],
    [/onod is not connected to a worker/, "NotConnected"], [/it is not known whether the prompt was settled/, "NotKnown"],
    [/the connection to the worker broke/, "Broke"], [/the approval cannot be used/, "NotApproved"],
  ].find(([words]) => words.test(text));
  if (!found) throw new Error("ono said something else: " + text);
  return found[1];
}

let runs = 0;
async function begin() {
  const account = await nextAccount();
  const viewer = tokenOf(account, "viewer");
  const tabs = new Onod("mac");
  const view = () => worker.view(account);

  // What the driver has seen, and what is on the wire. A question has its message, and the worker's answer once there is one.
  let place, link = "Up", version = "New", losses = 0, turn = false, features = "";
  let isConnected = false, hello = null, stray = null, generation = 0, silence = ALMOST, hasTicked = false, isGreeted = false, isOver = false;
  let run = null, agent = { waits: false, said: null, call: null }, printed = null;
  // Callers that are in no state. See --beside.
  let others = [];
  const answers = new Map();
  // What onod sent on this connection to the worker, in order, with a repeated one again. Whoever waits for one claims it.
  let questions = [], isOpen = false, lastMark = 0, drained = 0;
  const calls = new Map();
  let lastCall = 0;

  runs += 1;
  heard = message => {
    // An onod that has ended can still say something.
    if (message.run !== runs || isOver) return;
    const call = calls.get(message.call);
    switch (message.type) {
      case "started": place = message; return;
      case "connected": ({ features, generation } = message); isOpen = true; order("connected"); return;
      case "drained": if (message.generation === generation) drained = message.mark; return;
      case "drain_failed":
        if (message.generation === generation) fails(new Error(`drain ${message.mark} failed (gen ${message.generation}): ${message.reason}`));
        return;
      case "ready": isConnected = true; return;
      case "greeted": isGreeted = true; return;
      case "ticked": hasTicked = true; return;
      case "disconnected": isConnected = false; return;
      case "listening": call.state = message.state; return;
      // Of a call that is retired, nothing counts.
      case "looked": call?.looks.push(message); return;
      case "served": if (call) call.looks = call.looks.filter(({ connection }) => connection !== message.connection); return;
      case "answered": {
        if (!call) return;
        if (message.response === null) throw new Error("onod hung up on an agent");
        const { type, message: error } = message.response;
        const said = type === "done" ? "Done" : type === "not_approved" ? "NotApproved" : saidIn(error);
        const other = others.find(other => other.call === call);
        if (other) other.said = said;
        else agent = { waits: false, said, call: null };
        retire(call);
        return;
      }
      case "said": {
        // Lost with its connection.
        if (!isOpen || message.generation !== generation) return;
        const asked = message.message;
        // The rest is about tabs, which this onod does not have.
        if (asked.type === "ask_unresolved" || asked.type === "decide") questions.push({ asked, answer: null, file: approval(), isClaimed: false });
      }
    }
  };

  // ─── Calls, and what shows what they do ───
  const openCall = async (asked, session) => {
    const call = { id: ++lastCall, asked, session, state: null, looks: [] };
    calls.set(call.id, call);
    order("call", { call: call.id });
    await shown("a listener", () => call.state !== null);
    return call;
  };
  const retire = call => {
    calls.delete(call.id);
    order("retire", { call: call.id });
  };
  const isAbout = (call, { look }) => look.asked === call.asked && look.session === call.session;
  /** onod looked for the worker's hello, for the request that this call has now, and will look again. */
  const isSeenWaiting = call => (link === "Greeting" || link === "Quiet") && call.looks.some(seen => isAbout(call, seen)
    && seen.generation === generation && seen.look.awaits.type === "hello" && seen.look.awaits.silent_ms === silence);
  /** Its question, once onod has sent it to the worker. If it comes again, nobody waits for the second one. */
  const questionFor = call => {
    const seen = call?.looks.find(seen => isAbout(call, seen) && seen.generation === generation && seen.look.awaits.type === "answer");
    const question = seen && questions.find(({ asked }) => asked.request === seen.look.awaits.request);
    if (!question) return null;
    question.isClaimed = true;
    return question;
  };
  /** The decision on the wire that nobody waits for: of someone who gave up, or one that onod should not have sent. */
  const findStray = async () => {
    if (link === "Down") return;
    const mark = ++lastMark;
    order("drain", { mark, generation });
    await shown("all that onod had to send", () => drained === mark);
    for (const call of calls.values()) questionFor(call);
    for (const question of questions.filter(({ asked, isClaimed }) => asked.type === "decide" && !isClaimed)) {
      // The state has room for one.
      if (stray) throw new Error("nobody waits for these decisions: " + JSON.stringify([stray.asked, question.asked]));
      question.isClaimed = true;
      stray = question;
    }
  };
  /** It still waits for the worker's answer, although onod knows that the connection is gone. */
  const outlastsTheConnection = call => link === "Down"
    && call.looks.some(seen => isAbout(call, seen) && seen.look.awaits.type === "answer" && !seen.look.awaits.is_connected);
  const isKnown = call => isSeenWaiting(call) || questionFor(call) !== null || outlastsTheConnection(call);
  const listOf = () => run?.isListing ? questionFor(run.call) : null;
  const ofRun = () => run && !run.isListing ? questionFor(run.call) : null;
  const ofAgent = () => questionFor(agent.call);
  const told = () => [run?.call, agent.call, ...others.map(({ call }) => call)].filter(Boolean)
    .map(({ id, asked, session, looks }) => JSON.stringify({ call: id, asked, session, last: looks.at(-1) ?? null })).join(" ");
  /** Who waits, now that each of them has been answered, was seen waiting, or has a question on the wire. */
  const isSettledDown = () => (!isRunning() || run.atPassword || isKnown(run.call))
    && (!isRunning() || run.isListing || shownAttempt() !== undefined)
    && (!agent.waits || isKnown(agent.call)) && others.every(({ said, call }) => said !== null || isKnown(call));
  const settlesDown = what => shown(what, isSettledDown, told);
  /** See --stale. Each has one thing wrong. */
  const sayWhatIsStale = call => {
    const right = { run: runs, type: "looked", call: call.id, connection: 1, generation };
    const look = { asked: call.asked, session: call.session, awaits: { type: "hello", silent_ms: silence } };
    heard({ ...right, look: { ...look, asked: call.asked === "prompts" ? "decide" : "prompts" } });
    heard({ ...right, look: { ...look, session: Object.values(SESSIONS).find(session => session !== call.session) } });
    heard({ ...right, look, generation: generation - 1 });
    heard({ ...right, look: { ...look, awaits: { type: "hello", silent_ms: silence - 1 } } });
    heard({ ...right, look, call: call.id - 1 });
    heard({ ...right, look, connection: 0 });
    heard({ ...right, type: "served", connection: 0 });
  };
  /** For as long as somebody is held back, nothing may be shown. */
  const showsNothing = async () => {
    for (const end = performance.now() + HELD; performance.now() < end; await pause(5)) {
      if (trouble) throw trouble;
      if (isSettledDown()) throw new Error("something stood for evidence that cannot have been there yet. " + told());
    }
  };
  /** The call is about to be made, and `go` makes it. */
  const made = async (call, go) => {
    if (has("stale")) sayWhatIsStale(call);
    if (has("delayed") || has("stale")) await showsNothing();
    if (!has("gap=connect")) go();
  };

  // ─── The worker, with two prompts that nobody could confirm ───
  await worker.connect(tabs, account);
  const open = async (name, text) => {
    const { agent: { id } } = await worker.tool("agents_create", {
      idempotencyKey: "create-" + name, harness: "claude-code", workspace: "file://mac/w", name,
    }, account);
    const tab = tabs.tab(id.slice(id.indexOf(":") + 1));
    tab.takes = false;
    tab.ready();
    await worker.tool("agents_prompt", { agentId: id, requestId: "prompt-" + name, text }, account);
    await eventually(() => tab.pasted.length === 1, "the prompt");
    return tab;
  };
  order("reset");
  const [builder, checker] = await Promise.all([open("builder", "build it"), open("checker", "check it")]);
  /** onod gives up on what it pasted. */
  const giveUp = async tab => {
    const { key } = tab.gate;
    tabs.receipts.set(key.attempt, "unconfirmed");
    tab.gate = { state: "unconfirmed", key };
    tabs.say({ type: "unresolved", key });
    await eventually(async () => (await view()).unresolved.some(({ key: { attempt } }) => attempt === key.attempt), "the question");
    return key;
  };
  const keys = { First: await giveUp(builder), Again: null, Other: await giveUp(checker) };
  const seenAtFirst = new Map((await view()).unresolved.map(({ key, seen }) => [key.session, seen]));
  const tabOf = attempt => attempt === "Other" ? checker : builder;

  // ─── Names ───
  const MESSAGES = { Build: keys.First.message, Check: keys.Other.message };
  const SESSIONS = { Builder: builder.session, Checker: checker.session };
  const idOf = attempt => keys[attempt]?.attempt ?? "there-is-none-yet";
  const nameIn = (names, id) => Object.keys(names).find(name => names[name] === id) ?? id;
  const attemptOf = id => Object.keys(keys).find(name => idOf(name) === id) ?? id;
  const seenOf = (session, sequence) => sequence > seenAtFirst.get(session) ? 1 : 0;
  const decisionOf = ({ message, session, attempt, action }) => ({
    message: nameIn(MESSAGES, message), session: nameIn(SESSIONS, session), attempt: attemptOf(attempt), answer: ACTIONS[action],
  });
  /** See "likely" in the spec. */
  const isLikely = asked => {
    const file = approval();
    if (file) return Object.keys(asked).filter(part => asked[part] !== file.decision[part]).length <= 1;
    return (asked.attempt === "Other") === (asked.message === "Check") && (asked.attempt === "Other") === (asked.session === "Checker");
  };
  /** Who approved it, and what they were shown, is history. The driver knows: it played them. */
  const historyOf = (decision, file) => ({
    is_persons: file?.by === "Root" && JSON.stringify(file.decision) === JSON.stringify(decision), saw: file?.seen ?? 0,
  });
  const questionOf = question => {
    const decision = decisionOf(question.asked.decision);
    return {
      decision, seen: seenOf(question.asked.decision.session, question.asked.decision.seen),
      place: question.answer ? "Answered" : "Sent", is_settled: question.answer !== null && question.answer.error === null,
      ...historyOf(decision, question.file),
    };
  };
  /** onod has it, and it is on no wire. */
  const waiting = decision => {
    const file = approval();
    return { decision, seen: file?.seen ?? 0, place: "Waits", is_settled: false, ...historyOf(decision, file) };
  };

  // ─── The wire ───
  const closeWire = () => {
    const old = wire;
    wire = null;
    answers.clear();
    try { old?.close(); } catch {}
  };
  /** The tabs hear what is about them. The rest waits here until a step lets it through. */
  const plugIn = async () => {
    answers.clear();
    const { status, socket } = await worker.socket("mac", tokenOf(account, "host", "mac"), features);
    if (status !== 101) throw new Error("the worker refused onod: " + status);
    socket.accept();
    wire = socket;
    socket.addEventListener("message", ({ data }) => {
      if (socket !== wire) return;
      const message = JSON.parse(data);
      if (message.type === "hello") hello = message;
      if (message.type === "unresolved_list" || message.type === "decide_result") answers.set(message.request, message);
    });
    tabs.connected(socket);
    await eventually(() => hello !== null, "the worker's hello");
  };
  let wire = null;
  const tell = message => order("tell", { text: JSON.stringify(message) });
  const toWorker = async question => {
    const { request } = question.asked;
    answers.delete(request);
    wire.send(JSON.stringify(question.asked));
    const answer = await eventually(() => answers.get(request), "the worker's answer");
    answers.delete(request);
    question.answer = answer;
  };
  const greet = async () => {
    const known = version === "New" ? hello.features : hello.features.filter(feature => feature !== "settle");
    isGreeted = false;
    order("greet", { text: JSON.stringify({ ...hello, features: known }) });
    await eventually(() => isGreeted, "onod to hear the hello", 10_000);
    link = "Up";
    await settlesDown("what the hello did");
  };
  const connect = async () => {
    hello = null;
    order("accept");
    await eventually(() => isConnected, "onod to connect", 10_000);
    await plugIn();
  };

  // ─── "ono settle" ───
  /** It starts at once, but reaches onod only after `go`. */
  const launch = (call, session, answer, prints, ends) => {
    const program = has("gap=exit") ? ["/bin/sh", "-c", "exit 3"] : [
      "/bin/sh", "-c", 'read -r go <&3 && exec 3<&- && exec "$@"', "held", place.program,
      "ono", call.state, place.file, size.sudoAsks ? "asks" : "nothing", SESSIONS[session], ANSWERS[answer], ...(prints ? ["--no-sudo"] : []),
    ];
    const child = spawn(program[0], program.slice(1), { stdio: ["pipe", "pipe", "pipe", "pipe"] });
    const mine = { call, child, out: "", errors: "", atPassword: false, go: () => child.stdio[3].end("go\n") };
    children.add(child);
    child.on("error", fails);
    for (const pipe of [child.stdin, child.stdio[3]]) pipe.on("error", () => {});
    child.stdout.on("data", data => { mine.out += data; });
    child.stderr.on("data", data => {
      mine.errors += data;
      if (mine.errors.includes("PASSWORD\n")) {
        mine.errors = mine.errors.replace("PASSWORD\n", "");
        mine.atPassword = true;
      }
    });
    child.on("close", code => {
      children.delete(child);
      // Somebody stopped it.
      if (!calls.has(call.id)) return;
      retire(call);
      try {
        const said = saidIn(mine.out + mine.errors);
        if ((said === "Done") !== (code === 0) || (said === "NeedsApproval") !== (code === 2)) throw new Error(said + " with exit code " + code);
        ends(said, code);
      } catch (error) {
        fails(error);
      }
    });
    return mine;
  };
  const start = (call, session, answer, prints) => {
    const mine = Object.assign(launch(call, session, answer, prints, (said, code) => {
      if (said === "NeedsApproval") printed = /^sudo -k (.*)$/m.exec(mine.out)[1];
      Object.assign(mine, { said, code });
    }), { session, answer, prints, isListing: true, found: null, code: null, said: null });
    return mine;
  };
  const stop = async child => {
    const isGone = new Promise(resolve => child.on("close", resolve));
    child.kill("SIGKILL");
    await isGone;
  };
  /** The attempt is the one on the person's screen. */
  const shownAttempt = () => /^ {2}attempt {2}(\S+)$/m.exec(run.out)?.[1];
  const isRunning = () => run !== null && run.code === null;

  // ─── The approval ───
  const contentOf = text => {
    const { seen, ...decision } = JSON.parse(text);
    return { decision: decisionOf(decision), seen: seenOf(decision.session, seen) };
  };
  const approval = () => {
    if (!existsSync(place.file)) return null;
    const isRoots = (statSync(place.file).mode & 0o022) === 0;
    return { ...contentOf(readFileSync(place.file, "utf8")), by: !isRoots ? "Anybody" : size.sudoAsks ? "Root" : "RootForNothing" };
  };
  const writeFile = (attempt, answer, mode) => {
    const key = keys[attempt];
    const action = Object.keys(ACTIONS).find(name => ACTIONS[name] === answer);
    writeFileSync(place.file, JSON.stringify({ ...key, action, seen: seenAtFirst.get(key.session) }));
    chmodSync(place.file, mode);
  };
  const actionOf = answer => Object.keys(ACTIONS).find(name => ACTIONS[name] === answer);

  // ─── What the worker has ───
  const fates = async () => {
    const { unresolved } = await view();
    const sent = tabs.heard.filter(({ type }) => type === "settle").map(({ settle }) => settle);
    const settled = [...sent, ...await worker.stored("pendingSettles", account)];
    const fate = name => {
      if (keys[name] === null) return "Unborn";
      const { attempt } = keys[name];
      if (unresolved.some(({ key }) => key.attempt === attempt)) return "Undecided";
      const found = settled.find(settle => settle.attempt === attempt);
      return found ? { Settled: ACTIONS[found.action] } : "Taken";
    };
    return { first: fate("First"), again: fate("Again"), other: fate("Other") };
  };
  const carried = async () => {
    const mail = (await worker.stored("mailbox", account)).find(({ message }) => message === MESSAGES.Build);
    return mail?.seen ? seenOf(mail.seen.session, mail.seen.sequence) : null;
  };
  const undecided = async attempt => keys[attempt]
    && (await view()).unresolved.find(({ key }) => key.attempt === keys[attempt].attempt);

  // ─── Callers that are in no state ───
  const othersAre = expected => {
    for (const { what, said } of others) {
      // With a fault they can be told something else, as in the state.
      if (!fault && (said ?? "Waits") !== expected) throw new Error(`${what} was told ${said}, not ${expected}`);
    }
  };
  /** They wait for the hello before anybody else does. */
  const launchOthers = async () => {
    const add = async (what, asked, session, go) => {
      const other = { what, said: null, call: await openCall(asked, SESSIONS[session]) };
      others.push(other);
      go(other);
      await settlesDown(what);
    };
    const settles = session => other => launch(other.call, session, "Read", false, said => { other.said = said; }).go();
    await add("ono settle for the checker", "prompts", "Checker", settles("Checker"));
    await add("an earlier ono settle for the builder", "prompts", "Builder", settles("Builder"));
    // onod reads the approval before it waits. So no state has to show it.
    const isMine = !existsSync(place.file);
    if (isMine) writeFile("First", "Read", 0o644);
    await add("an agent with an approval", "decide", "Builder",
      ({ call }) => order("ask", { call: call.id, settle: { ...keys.First, action: actionOf("Read") } }));
    if (isMine) rmSync(place.file);
    othersAre("Waits");
  };

  tabs.disconnect();
  // The first time, it is compiled before that.
  await shown("onod's start", () => place !== undefined, () => "", 600_000);
  await connect();
  await greet();

  const steps = {
    async ono_settle(session, answer, prints) {
      if (isRunning() || (prints && !size.printed)) return false;
      const call = await openCall("prompts", SESSIONS[session]);
      run = start(call, session, answer, prints);
      await made(call, run.go);
      await settlesDown("what ono settle does");
    },
    async run_hears_the_list() {
      const list = listOf();
      if (!isRunning() || !list?.answer) return false;
      const { prompts } = list.answer;
      run.found = prompts[0] ? { attempt: attemptOf(prompts[0].key.attempt), seen: seenOf(prompts[0].key.session, prompts[0].seen) } : null;
      run.isListing = false;
      run.call.asked = "decide";
      const agentWaited = agent.waits;
      tell(list.answer);
      const isTakenForAnother = () => agentWaited && !agent.waits;
      await shown("what ono settle does with the list", () => isSettledDown() || isTakenForAnother(), told);
      // Then it has heard nothing yet.
      if (isTakenForAnother() && !isSettledDown()) {
        run.isListing = true;
        run.call.asked = "prompts";
      }
    },
    async person_gives_the_password() {
      if (!size.sudoAsks || !isRunning() || !run.atPassword) return false;
      if (has("stale")) sayWhatIsStale(run.call);
      run.atPassword = false;
      if (has("stale")) await showsNothing();
      run.child.stdin.write("yes\n");
      await settlesDown("what ono settle does with the password");
    },
    async nobody_gives_the_password() {
      if (!size.sudoAsks || !isRunning() || !run.atPassword) return false;
      run.atPassword = false;
      run.child.stdin.write("no\n");
      await shown("the end of ono settle", () => run.code !== null, told);
    },
    async person_runs_what_was_printed() {
      if (!size.sudoAsks || printed === null) return false;
      const line = printed;
      printed = null;
      // As it was printed, but for the sudo in front.
      const shell = spawn("/bin/sh", ["-c", line], { stdio: "ignore" });
      const code = await new Promise(resolve => shell.on("exit", resolve));
      if (code !== 0) throw new Error("the printed command failed: " + line);
    },
    async agent_asks_onod(message, session, attempt, answer) {
      if (!size.agent || agent.waits || !isLikely({ message, session, attempt, answer })) return false;
      const settle = { message: MESSAGES[message], session: SESSIONS[session], attempt: idOf(attempt), action: actionOf(answer) };
      const call = await openCall("decide", settle.session);
      agent = { waits: true, said: null, asked: decisionOf(settle), call };
      await made(call, () => order("ask", { call: call.id, settle, is_lost: has("gap=answer") }));
      await settlesDown("what the agent is told");
    },
    agent_leaves_a_file(attempt, answer) {
      if (!size.agent || existsSync(place.file) || !keys[attempt]) return false;
      writeFile(attempt, answer, 0o666);
    },
    agent_uses_sudo(attempt, answer) {
      if (!size.agent || size.sudoAsks || existsSync(place.file) || !keys[attempt]) return false;
      writeFile(attempt, answer, 0o644);
    },
    async agent_tries_the_api(attempt, answer) {
      if (!size.others || !await undecided(attempt)) return false;
      for (const token of [tokenOf(account, "mcp"), tokenOf(account, "host", "mac")]) {
        await worker.post("/api/settle", { ...keys[attempt], action: actionOf(answer) }, token);
      }
    },
    async person_decides_in_ono_web(attempt, answer) {
      const entry = size.others && await undecided(attempt);
      if (!entry) return false;
      await worker.post("/api/settle", { ...entry.key, action: actionOf(answer), seen: entry.seen }, viewer);
    },
    async agent_had_it(attempt) {
      if (!size.others || link === "Down" || !await undecided(attempt)) return false;
      tabOf(attempt).takeLate(keys[attempt]);
      await eventually(async () => !await undecided(attempt), "the late prompt to count");
    },
    async turn_runs() {
      if (!size.turn || link === "Down" || turn || keys.Again) return false;
      turn = true;
      builder.work();
      builder.finish();
      await eventually(() => tabs.unacknowledged.length === 0, "the turn to be stored");
    },
    async build_is_sent_again() {
      const { first } = await fates();
      if (link === "Down" || keys.Again || !["Resend", "Release"].includes(first.Settled)) return false;
      const { clear } = await eventually(async () => (await view()).uncleared.find(({ clear }) => clear.session === builder.session), "the held tab");
      await worker.post("/api/clear", clear, viewer);
      await eventually(() => builder.pasted.length === 2, "the second attempt");
      keys.Again = await giveUp(builder);
    },
    async hello_comes() {
      if (link !== "Greeting") return false;
      await greet();
    },
    async hello_is_late() {
      if (link !== "Greeting" || !size.late) return false;
      const isHeld = has("held") || has("gap=recheck");
      const before = [...calls.values()].flatMap(({ looks }) => looks.slice(-1));
      hasTicked = false;
      order("late", { held: isHeld });
      await shown("the last millisecond", () => hasTicked);
      link = "Quiet";
      silence += 1;
      if (isHeld && (isRunning() || agent.waits)) {
        // What onod saw before, heard once more.
        before.forEach(heard);
        await showsNothing();
      }
      if (isHeld && !has("gap=recheck")) order("release");
      await settlesDown("another look after the last millisecond");
      othersAre("TooOld");
    },
    async connects(next) {
      if (link !== "Down" || !(next === "New" || (next === "Old" && size.older) || (next === "Older" && size.late))) return false;
      version = next;
      await connect();
      link = "Greeting";
      silence = ALMOST;
      if (has("beside")) await launchOthers();
    },
    async connection_breaks() {
      if (link === "Down" || losses >= size.losses) return false;
      losses += 1;
      link = "Down";
      isOpen = false;
      stray = null;
      questions = [];
      order("break");
      tabs.disconnect();
      closeWire();
      // onod has noticed it by then.
      await eventually(() => !isConnected, "the connection to break", 10_000);
      await settlesDown("what those are told who had a question");
      othersAre("NotConnected");
      others = [];
      await eventually(async () => !(await view()).hosts[0].online, "the worker to notice");
    },
    async worker_lists() {
      const list = listOf();
      if (!isRunning() || !list || list.answer) return false;
      await toWorker(list);
    },
    async worker_hears_the_run() {
      const question = ofRun();
      if (!isRunning() || !question || question.answer) return false;
      await toWorker(question);
    },
    async worker_hears_the_agent() {
      const question = ofAgent();
      if (!question || question.answer) return false;
      await toWorker(question);
    },
    async worker_hears_a_stray() {
      if (!stray) return false;
      const question = stray;
      await toWorker(question);
      stray = null;
      tell(question.answer);
    },
    async run_hears_the_answer() {
      const question = ofRun();
      if (!isRunning() || !question?.answer) return false;
      const agentWaited = agent.waits;
      tell(question.answer);
      // Or somebody else took it for theirs.
      await shown("who heard the answer", () => run.code !== null || (agentWaited && !agent.waits), told);
    },
    async agent_hears_the_answer() {
      const question = ofAgent();
      if (!question?.answer) return false;
      const ranBefore = isRunning();
      tell(question.answer);
      await shown("who heard the answer", () => !agent.waits || (ranBefore && !isRunning()), told);
    },
    async run_is_stopped() {
      if (!size.impatience || stray || !isRunning()) return false;
      const { child, call } = run;
      const question = ofRun();
      if (question && !question.answer) stray = question;
      run = null;
      retire(call);
      await stop(child);
    },
  };

  const shownDecision = attempt => decisionOf({ ...keys[attempt], action: actionOf(run.answer) });
  const runNow = () => {
    const rest = { stage: "Idle", session: "Builder", answer: "Read", prints: false, list: "None", shown: "None", question: "None", said: "None" };
    if (run === null) return rest;
    if (run.code !== null) return { ...rest, stage: "Over", said: some(run.said) };
    const { session, answer, prints } = run;
    const now = { ...rest, session, answer, prints };
    if (run.isListing) {
      const list = listOf();
      const [first] = list?.answer?.prompts ?? [];
      const found = first ? { attempt: attemptOf(first.key.attempt), seen: seenOf(first.key.session, first.seen) } : null;
      return { ...now, stage: "Lists", list: some({ place: list === null ? "Waits" : list.answer ? "Answered" : "Sent", found: some(found) }) };
    }
    const attempt = attemptOf(shownAttempt());
    const shown = some({ attempt, seen: run.found?.seen ?? 0 });
    return run.atPassword ? { ...now, stage: "AtPassword", shown } : { ...now, stage: "Asks", shown, question: some(ofRun() ? questionOf(ofRun()) : waiting(shownDecision(attempt))) };
  };

  return {
    async step(action, args) {
      if (!steps[action]) throw new Error("unknown action " + action);
      if (link === "Greeting" && !BEFORE_A_HELLO.includes(action) && !(size.lastPassword && action === "person_gives_the_password")) return false;
      return await steps[action](...args) !== false;
    },
    async snapshot() {
      await findStray();
      return {
        ...await fates(), turn, carried: some(await carried()),
        link: link === "Down" ? "Down" : { [link]: version }, losses,
        file: some(approval()),
        // The text is the last word of the command.
        printed: some(printed === null ? null : contentOf(/'(\{.*\})'$/.exec(printed)[1])),
        run: runNow(),
        agent: { question: agent.waits ? some(ofAgent() ? questionOf(ofAgent()) : waiting(agent.asked)) : "None", said: some(agent.said) },
        stray: some(stray === null ? null : questionOf(stray)),
      };
    },
    /** The others are not in the state, so this is where they have to be answered and gone. */
    async end() {
      if (others.some(({ said }) => said === null)) {
        link = "Down";
        isOpen = false;
        questions = [];
        order("break");
        await shown("an answer to everybody else", () => others.every(({ said }) => said !== null), told);
      }
      isOver = true;
      if (isRunning()) {
        calls.delete(run.call.id);
        await stop(run.child);
      }
      run = null;
      tabs.disconnect();
      closeWire();
      if (children.size) throw new Error(children.size + " ono settle still run");
    },
  };
}

/** Nothing outlives the drive: no call that is held, no "ono settle", no onod and no worker. */
async function cleanUp() {
  isEnding = true;
  for (const child of children) child.kill("SIGKILL");
  // onod's example ends with its input, also while it is held.
  host.stdin.end();
  // A timer that is left would keep this process for as long as it runs.
  let timer;
  await Promise.race([hostIsGone, new Promise(resolve => { timer = setTimeout(resolve, WATCHDOG); })]);
  clearTimeout(timer);
  if (host.exitCode === null && host.signalCode === null) host.kill("SIGKILL");
  for (const cleanup of cleanups.splice(0)) await cleanup();
}

let now = null;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const request = JSON.parse(line);
    if (request.op === "quit") break;
    let outcome;
    if (request.op === "reset") {
      await now?.end();
      now = await begin();
    } else outcome = await now.step(request.action.split("::").pop(), request.args) ? "took" : "refused";
    const state = await now.snapshot();
    if (trouble) throw trouble;
    console.log(JSON.stringify({ outcome, state }));
  }
  await now?.end();
  await cleanUp();
} catch (error) {
  // An error, and no state. So it does not count as a divergence either.
  console.error(error);
  await cleanUp();
  console.log(JSON.stringify({ error: String(error?.message ?? error) }));
  process.exit(1);
}
