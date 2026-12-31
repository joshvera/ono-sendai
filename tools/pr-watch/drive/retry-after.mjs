// Replay pr-retry-after.spock. The only fake below the real gh adapter is the
// subprocess. No network, sleeps, or GitHub credentials are needed.
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import { createInterface } from "node:readline";
import { breakRule } from "./mutations.mjs";

const [broken] = process.argv.slice(2);
if (broken) breakRule(broken);
let exchange;
childProcess.execFile = (file, args, { env }, done) => {
  if (file !== "gh") throw new Error("unexpected command");
  const debug = env.GH_DEBUG === "api" ? exchange : "";
  done({ code: 1 }, "", debug + "gh: secondary rate limit (HTTP 403)\n");
};
syncBuiltinESMExports();
const { gh } = await import("../src/github.ts");
const { setup } = await import("../test/support/watch.mjs");
const { MINUTE } = await import("../test/support/hub.mjs");

async function world() {
  const it = setup({ passWhenRequired: true });
  const { hub } = it;
  const answer = hub.gh;
  let minute = -1, retry = 0, reset = 0;
  const required = ([command, path]) => command === "api" && path.startsWith("repos/");
  hub.gh = async args => {
    if (minute !== 0 || !required(args)) return answer(args);
    hub.calls.push(args);
    return gh(args);
  };
  it.restart();
  await it.poll();
  hub.open(7);
  hub.open(8);
  hub.checks(7, { build: "SUCCESS" });
  hub.calls = [];
  it.said.length = 0;
  const start = hub.now + MINUTE;
  const at = n => new Date(start + n * MINUTE).toISOString();

  const snapshot = () => ({
    minute, retry, reset,
    pulls: hub.calls.some(([command]) => command === "pr"),
    required: hub.calls.some(required),
    warned: it.said.some(line => line.includes("Retry-After") && line.includes(at(retry)) && line.includes(at(Math.max(retry, reset)))),
    failures: it.log.filter(e => e.result === "delivered" && e.event.startsWith("checks-fail-")).length,
    passed: it.log.some(e => e.result === "delivered" && e.event === "checks-pass"),
  });

  async function step(action, [delay, hour]) {
    if (action === "limit" && minute === -1) {
      retry = delay;
      reset = hour;
      exchange = [
        "* Request to https://api.example.test",
        "< HTTP/2.0 403 Forbidden",
        "< Retry-After: " + delay * 60,
        "< X-Ratelimit-Remaining: " + (hour ? 0 : 17),
        "< X-Ratelimit-Reset: " + (start + (hour || 30) * MINUTE) / 1000,
        "", "{}", "* Request took 2ms", "",
      ].join("\n");
    } else if (action !== "look" || minute < 0 || minute >= 14) return false;
    minute += 1;
    hub.calls = [];
    hub.checks(8, { a: "FAILURE", b: minute >= 1 ? "FAILURE" : null, summary: minute >= 2 ? "FAILURE" : null });
    await it.poll();
    return true;
  }
  return { step, snapshot };
}

let fixture = await world();
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  let outcome;
  if (request.op === "reset") fixture = await world();
  else outcome = await fixture.step(request.action.split("::").pop(), request.args ?? []) ? "took" : "refused";
  console.log(JSON.stringify({ outcome, state: fixture.snapshot() }));
}
