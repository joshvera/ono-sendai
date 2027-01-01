import { fork } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { text } from "node:stream/consumers";

const guard = new URL("./group-signals.mjs", import.meta.url);
const wrapper = new URL("../../test-group.mjs", import.meta.url);

export async function run(cause, signal = "SIGINT") {
  // The background reader inherits stdin on fd 3. Only when the wrapper
  // exits do we close its input. A surviving reader can then tell us so.
  const script = cause === "Alone" ? "echo ready; exit 17" : `
    trap '' HUP
    exec 3<&0
    (read -r line <&3; echo orphan) &
    echo ready
    ${cause === "First" ? "exit 17" : "wait"}
  `;
  const timeout = cause === "Timeout" ? "1000" : "10000";
  const child = fork(wrapper, [timeout, "sh", "-c", script], {
    silent: true,
    execArgv: [],
    env: { ...process.env, NODE_OPTIONS: `--import=${guard.href}` },
  });
  // Release the test itself even if a broken wrapper never ends the shell.
  const release = setTimeout(() => child.stdin.end(), 15_000);
  try {
    const exit = once(child, "exit").then(([code]) => {
      child.stdin.end();
      return code;
    });
    let output = "";
    child.stdout.setEncoding("utf8").on("data", chunk => {
      output += chunk;
      if (cause === "Interrupt" && output === "ready\n") child.send(signal);
    });
    const [status, , errors] = await Promise.all([exit, once(child.stdout, "end"), text(child.stderr)]);
    if (status === null || !output.startsWith("ready\n")) throw new Error(`wrapper failed: ${errors}`);
    return { cause, status, orphan: output.includes("orphan"), unowned: errors.includes("unowned signal") };
  } finally {
    clearTimeout(release);
  }
}

if (import.meta.main) {
  let state;
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action, args } = JSON.parse(line);
    if (op === "quit") break;
    const step = action?.split("::").pop();
    let outcome;
    if (op === "reset") {
      state = { cause: "Running", status: 0, orphan: false, unowned: false };
    } else if (step === "stop" && state.cause === "Running" && args[0] !== "Running") {
      state.cause = args[0];
      outcome = "took";
    } else if (step === "cleanup" && state.cause !== "Running" && !state.status) {
      state = await run(state.cause);
      outcome = "took";
    } else outcome = "refused";
    console.log(JSON.stringify({ outcome, state }));
  }
}
