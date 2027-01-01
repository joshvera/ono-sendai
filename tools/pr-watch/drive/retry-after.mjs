// Replay pr-retry-after.spock and pr-retry-boundary.spock. The only fake below
// the real gh adapter is the subprocess. No network, sleeps, or GitHub credentials are needed.
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import { createInterface } from "node:readline";
import { breakRule } from "./mutations.mjs";

const [scenario, mutation] = process.argv.slice(2);
const broken = scenario === "boundary" ? mutation : scenario;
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
const { MINUTE, REPO } = await import("../test/support/hub.mjs");

// Observe the next repository in the same poll and every minute thereafter.
// Both refusals go through the real gh adapter, including the probe's own 403.
async function boundary() {
  const other = "example/second";
  const it = setup({ passWhenRequired: REPO, others: { [other]: "p2" } });
  const { hub } = it;
  const answer = hub.gh;
  const required = ([command, path]) => command === "api" && path.startsWith("repos/");
  const probe = args => args[1] === "rate_limit";
  let minute = -1, hint = "Zero", quota = "Available", probed = false;
  const start = hub.now + 2 * MINUTE;
  const at = n => new Date(start + n * MINUTE);
  const reset = at(4).getTime() / 1000;
  const values = { Zero: "0", PaddedZero: "00", DateNow: at(0).toUTCString(), Seconds: "120", FutureDate: at(2).toUTCString() };
  hub.gh = async args => {
    if (minute !== 0 || !(required(args) || (probe(args) && quota === "ProbeZero"))) return answer(args);
    hub.calls.push(args);
    exchange = [
      "< HTTP/2.0 403 Forbidden",
      "< Retry-After: " + (probe(args) ? "0" : values[hint]),
      "< X-Ratelimit-Remaining: " + (quota.endsWith("Reset") ? 0 : 17),
      ...(quota === "HeaderReset" ? ["< X-Ratelimit-Reset: " + reset] : []),
      "", "{}", "* Request took 1ms", "",
    ].join("\n");
    return gh(args);
  };
  it.restart();
  await it.poll();
  hub.open(7);
  hub.checks(7, { build: "SUCCESS" });
  hub.calls = [];
  it.said.length = 0;

  function notice() {
    if (it.said.length === 0) return "NoneYet";
    const [line] = it.said;
    const has = n => line.includes(at(n).toISOString());
    if (it.said.length !== 1 || has(0)) return "Invalid";
    if (line.includes("Retry-After")) {
      return has(2) && (quota === "HeaderReset" ? has(4) && line.includes("REST") : !has(4) && !line.includes("REST")) ? "Retry" : "Invalid";
    }
    if (line.includes("REST") && has(4) && !line.includes("PR and default branch")) return "RestHour";
    return has(5) && has(10) && !line.includes("REST") ? "Backoff" : "Invalid";
  }

  const snapshot = () => ({
    minute, hint, quota, probed, notice: notice(),
    other: hub.calls.some(args => args.includes(other)), required: hub.calls.some(required),
  });

  async function step(action, args) {
    if (action === "refuse" && minute === -1) {
      [hint, quota] = args;
      if (quota === "ProbeReset") Object.assign(hub, { remaining: 0, reset });
    } else if (action !== "poll" || minute < 0 || minute >= 11) return false;
    minute += 1;
    hub.calls = [];
    await it.poll();
    probed ||= hub.calls.some(probe);
    return true;
  }
  return { step, snapshot };
}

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

const create = scenario === "boundary" ? boundary : world;
let fixture = await create();
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  let outcome;
  if (request.op === "reset") fixture = await create();
  else outcome = await fixture.step(request.action.split("::").pop(), request.args ?? []) ? "took" : "refused";
  console.log(JSON.stringify({ outcome, state: fixture.snapshot() }));
}
