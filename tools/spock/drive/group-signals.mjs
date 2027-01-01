// Preloaded only by the test. Never let a regression send a signal to
// somebody else's group, even if the numeric ID happens to exist again.
import { writeSync } from "node:fs";
import { pathToFileURL } from "node:url";

const wrapper = pathToFileURL(process.argv[1]).href === new URL("../../test-group.mjs", import.meta.url).href;
const send = process.kill.bind(process);
process.kill = (target, signal) => {
  if (!wrapper && process.pid > 1 && target === -process.pid) return send(target, signal);
  writeSync(2, "unowned signal\n");
  return true;
};

if (wrapper) {
  // Deliver a real signal after the command is ready, without addressing a saved PID.
  process.once("message", signal => send(process.pid, signal));
  process.channel.unref();
}
