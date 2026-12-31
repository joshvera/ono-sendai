// A shell, node --test and the file that loops can be three different processes.
// Give the command its own POSIX process group. Only the parent owns the timer.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { constants } from "node:os";

export async function runGroup(command, args, timeout, cwd) {
  if (!command || !Number.isInteger(timeout) || timeout < 1 || timeout > 2_147_483_647) {
    throw new Error("usage: node tools/test-group.mjs milliseconds command [args...]");
  }
  const child = spawn(command, args, { cwd, stdio: "inherit", detached: true });
  const kill = () => {
    if (!child.pid) return;
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch (error) {
      if (error.code !== "ESRCH") throw error;
    }
  };
  let stopped;
  const interrupt = signal => {
    stopped = 128 + constants.signals[signal];
    kill();
  };
  const signals = ["SIGINT", "SIGHUP", "SIGTERM"];
  for (const signal of signals) process.on(signal, interrupt);
  const timer = setTimeout(() => {
    console.error(`${command} timed out after ${timeout} ms`);
    stopped = 124;
    kill();
  }, timeout);
  try {
    const [code, signal] = await once(child, "exit");
    return stopped ?? code ?? 128 + constants.signals[signal];
  } finally {
    clearTimeout(timer);
    for (const signal of signals) process.off(signal, interrupt);
    // The shell may have exited first, leaving its children behind.
    kill();
  }
}

if (import.meta.main) {
  const [ms, command, ...args] = process.argv.slice(2);
  process.exitCode = await runGroup(command, args, Number(ms));
}
