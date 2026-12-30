// `spock test` starts this to replay specs/pr-rate-limit.spock against the real watcher, with the GitHub of the tests in place of `gh`. The
// arguments are the model and, if one rule is to be broken in the code, the name of a mutation.
//
// What was asked is read from the calls. The history follows from that, and is counted here as the spec counts it. What the watcher keeps in
// mind cannot be seen, so `pause`, `times`, `wait` and `line` are left out, and the spec fills them in.
import { createInterface } from "node:readline";
import { breakRule } from "./mutations.mjs";

const [model, broken] = process.argv.slice(2);
const CROWD = ["Pulls", ...Array.from({ length: 7 }, (_, n) => `Repo${n + 1}`)];
/** The spec's models: what is read, for how long an hour can be used up, and what is refused at the start and stays so. */
const MODELS = {
  refusals: { reads: ["Branch", "Pulls", "Others"], hour: 0 },
  both_apis: { reads: ["Pulls", "Required", "Others"], hour: 0 },
  hours: { reads: ["Pulls", "Required", "Others"], hour: 3 },
  crowd: { reads: [...CROWD, "Others"], hour: 0, refused: CROWD, long: 20 },
};
if (!Object.hasOwn(MODELS, model)) throw new Error(`unknown model ${model}`);
const { reads: READS, hour: HOUR, refused: REFUSED = [], long: LONG = 12 } = MODELS[model];
if (broken) breakRule(broken);
// Loaded after the hook, so that the broken rule is in every module.
const { MINUTE, REPO } = await import("../test/support/hub.mjs");
const { setup } = await import("../test/support/watch.mjs");

const UNIT = 5 * MINUTE;
const APIS = ["Rest", "GraphQl"];
const apiOf = read => read === "Required" ? "Rest" : "GraphQl";
/** The repositories besides REPO, each with the read that stands for its pull requests. */
const REPOS = Object.fromEntries(READS.filter(read => /^(Repo|Others)/.test(read)).map(read => [`example/${read}`, read]));
/** As the real `gh` puts it. GitHub has more than one name for too many calls at once. */
const REFUSALS = {
  Branch: "HTTP 403: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (https://api.github.com/graphql)",
  Pulls: "HTTP 429: Too Many Requests (https://api.github.com/graphql)",
  Required: "gh: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (HTTP 403)",
  Others: "HTTP 403: You have triggered an abuse detection mechanism. Please wait a few minutes before you try again. (https://api.github.com/graphql)",
};
const USED_UP = { Rest: "gh: API rate limit exceeded for user ID 1. (HTTP 403)", GraphQl: "GraphQL: API rate limit already exceeded for user ID 1." };
const wordsFor = (read, answer) => answer === "Refused" ? REFUSALS[read] ?? REFUSALS.Branch
  : answer === "Broken" ? "HTTP 504: 504 Gateway Timeout (https://api.github.com/graphql)" : null;

const readOf = args => args[1] === "graphql" ? "Branch" : args[1] === "rate_limit" ? null : args[0] === "api" ? "Required"
  : REPOS[args[args.indexOf("--repo") + 1]] ?? "Pulls";
/** In the words of the spec. */
const coded = read => read.startsWith("Repo") ? { Repo: Number(read.slice(4)) } : read;
const waitAfter = times => times === 0 ? 0 : 2 ** times;
const forEach = (keys, value) => Object.fromEntries(keys.map(key => [key, value]));
const map = values => Object.entries(values).map(([key, value]) => [coded(key), value]);
const less = n => Math.max(0, n - 1);

async function world() {
  const it = setup({
    defaultBranch: READS.includes("Branch") && REPO, passWhenRequired: READS.includes("Required") && REPO,
    others: forEach(Object.keys(REPOS), "p1"),
  });
  const { hub } = it;
  hub.land(1);
  // It passes, so each look asks what its base requires. That never comes.
  hub.open(7);
  hub.checks(7, { a: "SUCCESS" });
  hub.require("main", { rules: ["required"] });
  // The baselines.
  await it.watcher.poll();
  const answers = { ...forEach(READS, "Fine"), ...forEach(REFUSED, "Refused") };
  /** For each API whose calls are used up, when the hour ends by the clock here. That can be over. */
  const endsAt = new Map();
  let asked = [], hammered = false, tooSoon = false, withheld = false;
  const closed = forEach(APIS, 0), row = forEach(READS, 0), left = forEach(READS, 0);
  const idle = forEach(READS.filter(read => read !== "Required"), 0);

  hub.refuse = args => {
    const read = readOf(args);
    if (read === null) return null;
    const words = endsAt.has(apiOf(read)) ? USED_UP[apiOf(read)] : wordsFor(read, answers[read]);
    return words === null ? null : `gh failed (1): ${words}`;
  };
  const isLate = api => endsAt.has(api) && endsAt.get(api) <= hub.now;
  const usedUp = api => endsAt.has(api) && !isLate(api) ? (endsAt.get(api) - hub.now) / UNIT : 0;
  function useUp(api, at) {
    if (at === null) endsAt.delete(api);
    else endsAt.set(api, at);
    const [remaining, reset] = at === null ? [4_000, null] : [0, at / 1_000];
    Object.assign(hub, api === "Rest" ? { remaining, reset } : { graphqlRemaining: remaining, graphqlReset: reset });
  }

  const snapshot = () => ({
    answers: map(answers), used_up: APIS.map(api => [api, usedUp(api)]), late: APIS.filter(isLate), asked: asked.map(coded),
    closed: map(closed), row: map(row), left: map(left), idle: map(idle), hammered, too_soon: tooSoon, withheld,
  });

  async function look(later) {
    if (later) {
      hub.now += UNIT;
      for (const api of APIS) {
        closed[api] = less(closed[api]);
        // By now it is over by both clocks.
        if (isLate(api)) useUp(api, null);
      }
      for (const read of READS) left[read] = less(left[read]);
      for (const read of Object.keys(idle)) idle[read] = Math.min(LONG, idle[read] + 1);
    }
    const count = hub.calls.length;
    await it.watcher.poll();
    // In the order in which they were.
    asked = [...new Set(hub.calls.slice(count).map(readOf))].filter(read => read !== null);
    for (const read of asked) {
      const api = apiOf(read);
      if (read !== "Required") idle[read] = 0;
      hammered ||= closed[api] > 0;
      tooSoon ||= left[read] > 0;
      if (endsAt.has(api)) closed[api] = Math.max(1, usedUp(api));
      else if (answers[read] === "Refused") {
        for (const one of APIS) closed[one] = Math.max(1, closed[one]);
        row[read] = Math.min(3, row[read] + 1);
        left[read] = waitAfter(row[read]);
      } else if (answers[read] === "Fine") row[read] = 0;
    }
    const hasFound = asked.includes("Pulls") && answers.Pulls === "Fine" && !endsAt.has("GraphQl");
    for (const read of READS) {
      if (asked.includes(read) || (read === "Required" && !hasFound)) continue;
      withheld ||= closed[apiOf(read)] === 0 && left[read] === 0;
    }
  }

  async function step(action, [first, second]) {
    switch (action) {
      case "look": await look(first); return true;
      case "answer":
        if (REFUSED.length > 0 || !READS.includes(first) || answers[first] === second) return false;
        answers[first] = second;
        break;
      case "use_up":
        if (second < 1 || second > HOUR || endsAt.has(first)) return false;
        useUp(first, hub.now + second * UNIT);
        break;
      case "lag":
        if (HOUR === 0 || endsAt.has(first)) return false;
        useUp(first, hub.now - 1_000);
        break;
      default: return false;
    }
    asked = [];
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
