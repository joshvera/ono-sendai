// Pi's real extension, with the same hook recorder as the extension tests.
import { createInterface } from "node:readline";
import { start } from "../tests/pi.mjs";

function ignoreTree(source) {
  const handler = 'pi.on("session_tree", () => {\n    starts += 1;\n  });';
  if (source.split(handler).length !== 2) throw new Error("stale session_tree mutation");
  return source.replace(handler, "");
}

const cleanup = [];
const mutate = process.argv[2] === "ignore_tree" ? ignoreTree : undefined;
const pi = await start({ after: fn => cleanup.push(fn) }, { mutate });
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
