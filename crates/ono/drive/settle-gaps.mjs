// Drives settle.mjs itself through "driven_without_evidence" in specs/settle.spock: something that it waits for never arrives. Each time it
// has to fail by its own watchdog and say of what. It may show no state for that step, and has to leave nothing running.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

/** The watchdog's five seconds, and the cleanup. */
const OUTER_BOUND = 15_000;
/** Everything before that, with a build. */
const SETUP = 600_000;

const SILENT = [["connection_breaks"], ["connects", "Older"]];
const CLI = ["ono_settle", "Builder", "Read", false];
const WAITS = /^no evidence of .* in 5000 ms/;
// The last step is the one without evidence.
const gaps = {
  NeverConnects: { words: ["driven_with_an_older_worker", "--gap=connect"], steps: [...SILENT, CLI], says: WAITS },
  OnlyStaleLooks: { words: ["driven_with_an_older_worker", "--gap=connect", "--beside", "--stale"], steps: [...SILENT, CLI], says: WAITS },
  ExitsEarly: { words: ["driven_with_an_older_worker", "--gap=exit"], steps: [...SILENT, CLI], says: /^ono said something else/ },
  LosesTheAnswer: { words: ["agent_deadline", "--gap=answer"], steps: [...SILENT, ["agent_asks_onod", "Build", "Builder", "First", "Read"]], says: WAITS },
  IsNotCheckedAgain: { words: ["driven_with_an_older_worker", "--gap=recheck"], steps: [...SILENT, CLI, ["hello_is_late"]], says: WAITS },
};

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));

async function fails({ words, steps, says }) {
  // In a group of its own, so that whatever it leaves can be found.
  const drive = spawn(process.execPath, ["crates/ono/drive/settle.mjs", ...words], { stdio: ["pipe", "pipe", "inherit"], detached: true });
  const isGone = new Promise(resolve => drive.on("close", code => resolve({ code })));
  const answers = createInterface({ input: drive.stdout })[Symbol.asyncIterator]();
  const within = async (promise, ms, what) => {
    const bound = new AbortController();
    const late = new Promise((_, reject) => {
      const timer = setTimeout(() => reject(new Error(what + " took more than " + ms + " ms")), ms);
      bound.signal.addEventListener("abort", () => clearTimeout(timer));
    });
    try {
      return await Promise.race([promise, late]);
    } finally {
      bound.abort();
    }
  };
  const ask = async (request, ms) => {
    drive.stdin.write(JSON.stringify(request) + "\n");
    const { value, done } = await within(answers.next(), ms, JSON.stringify(request));
    if (done) throw new Error("no answer to " + JSON.stringify(request));
    return JSON.parse(value);
  };
  try {
    const shown = [await ask({ op: "reset" }, SETUP)];
    for (const [action, ...args] of steps.slice(0, -1)) shown.push(await ask({ op: "step", action: "State::" + action, args }, OUTER_BOUND));
    if (shown.some(({ state, error }) => !state || error)) throw new Error("it failed too early: " + JSON.stringify(shown.at(-1)));
    const [action, ...args] = steps.at(-1);
    const began = performance.now();
    const last = await ask({ op: "step", action: "State::" + action, args }, OUTER_BOUND);
    if ("state" in last || !says.test(last.error)) throw new Error("it did not say what is missing: " + JSON.stringify(last));
    const { code } = await within(isGone, OUTER_BOUND - (performance.now() - began), "the end of the drive");
    if (code !== 1) throw new Error("it ended with " + code);
    // Signal 0 only asks. Whoever has been killed may take a moment to go.
    const isLeft = () => {
      try {
        return process.kill(-drive.pid, 0);
      } catch (error) {
        return error.code !== "ESRCH";
      }
    };
    for (const end = performance.now() + 2_000; isLeft(); await pause(10)) {
      if (performance.now() > end) throw new Error("it left a process behind");
    }
  } finally {
    // It is this process's own child and not reaped yet, so its number is still its own.
    if (drive.exitCode === null && drive.signalCode === null) process.kill(-drive.pid, "SIGKILL");
  }
}

const initial = () => ({ gaps: 0, last: "None" });
let state = initial();
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  if (request.op === "reset") state = initial();
  else {
    const [gap] = request.args;
    await fails(gaps[gap]);
    state = { gaps: state.gaps + 1, last: { Some: gap } };
  }
  console.log(JSON.stringify({ outcome: "took", state }));
}
