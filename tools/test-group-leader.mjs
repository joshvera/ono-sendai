// fork(..., { detached: true }) gives this process a new POSIX session.
// It stays the group leader even when the command exits before its children.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { constants } from "node:os";

// -1 would signal every permitted process. Never run as a standalone command.
if (!process.send || process.pid <= 1) throw new Error("expected a private test group");

// The sender itself reserves the ID up to and including the signal. Closing
// the channel also covers the wrapper dying while the command is running.
function stop() {
  process.kill(-process.pid, "SIGKILL");
}
process.once("disconnect", stop);
if (!process.connected) stop();

const [command, ...args] = process.argv.slice(2);
let result;
try {
  const child = spawn(command, args, { stdio: "inherit" });
  const [code, signal] = await once(child, "exit");
  result = code ?? 128 + constants.signals[signal];
} catch (error) {
  result = { message: error.message, code: error.code };
}
// The parent disconnects after receiving the status, or earlier on cancellation.
process.send(result, error => {
  if (error) stop();
});
