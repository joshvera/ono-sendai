// Pi's real extension, with the same hook recorder as the extension tests.
import { createInterface } from "node:readline";
import { start } from "../tests/pi.mjs";

const cleanup = [];
const pi = await start({ after: fn => cleanup.push(fn) });
let held, asked;
try {
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, action } = JSON.parse(line);
    if (op === "quit") break;
    if (op === "reset") {
      await pi.emit("session_start");
      held = asked = false;
    } else if (action === "Adapter::rewind") {
      await pi.emit("session_tree");
      held = false;
    } else if (action === "Adapter::prompt" || action === "Adapter::lost") {
      const lost = action === "Adapter::lost";
      asked = await pi.ask(lost);
      if (asked && !lost) held = true;
    } else throw new Error(action);
    console.log(JSON.stringify({ outcome: "took", state: { held, needs: !held, asked } }));
  }
} finally {
  for (const fn of cleanup) fn();
}
