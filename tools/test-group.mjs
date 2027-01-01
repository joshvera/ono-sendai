// A shell, node --test and the file that loops can be three different processes.
// The parent owns the timer. Only the leader of a private session signals its group.
import { fork } from "node:child_process";
import { once } from "node:events";
import { constants } from "node:os";

export async function runGroup(command, args, timeout, cwd) {
  if (!command || !Number.isInteger(timeout) || timeout < 1 || timeout > 2_147_483_647) {
    throw new Error("usage: node tools/test-group.mjs milliseconds command [args...]");
  }
  const leader = fork(new URL("./test-group-leader.mjs", import.meta.url), [command, ...args], {
    cwd, detached: true, execArgv: [],
  });
  let result;
  const finish = value => {
    if (result !== undefined) return;
    result = value;
    // This channel belongs to this invocation even if the leader has already
    // died and Node hasn't delivered its exit event. Never fall back to a PID.
    if (leader.connected) leader.disconnect();
  };
  leader.once("message", finish);
  const interrupt = signal => finish(128 + constants.signals[signal]);
  const signals = ["SIGINT", "SIGHUP", "SIGTERM"];
  for (const signal of signals) process.on(signal, interrupt);
  const timer = setTimeout(() => {
    if (result !== undefined) return;
    console.error(`${command} timed out after ${timeout} ms`);
    finish(124);
  }, timeout);
  try {
    const [code, signal] = await once(leader, "exit");
    if (result === undefined || signal !== "SIGKILL") {
      throw new Error(`test group leader stopped unexpectedly (${signal ?? code})`);
    }
    if (typeof result === "number") return result;
    throw Object.assign(new Error(result.message), { code: result.code });
  } finally {
    clearTimeout(timer);
    for (const signal of signals) process.off(signal, interrupt);
  }
}

if (import.meta.main) {
  const [ms, command, ...args] = process.argv.slice(2);
  process.exitCode = await runGroup(command, args, Number(ms));
}
