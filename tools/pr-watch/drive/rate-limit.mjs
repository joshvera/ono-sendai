// `spock test` starts this to replay specs/pr-rate-limit.spock against the real watcher, with the GitHub of the tests in place of `gh`. The
// arguments are the model and, if one rule is to be broken in the code, the name of a mutation.
//
// What was asked is read from the calls. The history follows from that, and is counted here as the spec counts it. What the watcher keeps in
// mind cannot be seen, so `pause`, `times` and `wait` are left out, and the spec fills them in.
import { createInterface } from "node:readline";
import { breakRule } from "./mutations.mjs";

const [model, broken] = process.argv.slice(2);
/** The bounds of the spec's models, so that what one of them does not do is refused here too. */
const HOURS = { refusals: 0, hours: 3 };
if (!Object.hasOwn(HOURS, model)) throw new Error(`unknown model ${model}`);
if (broken) breakRule(broken);
// Loaded after the hook, so that the broken rule is in every module.
const { MINUTE, REPO } = await import("../test/support/hub.mjs");
const { setup } = await import("../test/support/watch.mjs");

const UNIT = 5 * MINUTE;
const LONG = 12;
const OTHER = "example/other";
/** In the order in which they are read. */
const READS = ["Branch", "Pulls", "Others"];
/** As the real `gh` puts it. */
const WORDS = {
  Refused: "gh failed (1): HTTP 403: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (https://api.github.com/graphql)",
  Broken: "gh failed (1): HTTP 504: 504 Gateway Timeout (https://api.github.com/graphql)",
  UsedUp: "gh failed (1): GraphQL: API rate limit already exceeded for user ID 1.",
};
const readOf = args => args[1] === "graphql" ? "Branch" : args[1] === "rate_limit" ? null : args[args.indexOf("--repo") + 1] === OTHER ? "Others" : "Pulls";
const waitAfter = times => times === 0 ? 0 : 2 ** times;
const forEach = value => Object.fromEntries(READS.map(read => [read, value]));

async function world() {
  const it = setup({ defaultBranch: REPO, others: { [OTHER]: "p1" } });
  const { hub } = it;
  hub.land(1);
  // The baselines.
  await it.watcher.poll();
  const answers = forEach("Fine");
  let endsAt = null, asked = [];
  let closed = 0, hammered = false, tooSoon = false, withheld = false;
  const row = forEach(0), left = forEach(0), idle = forEach(0);

  hub.refuse = args => {
    const read = readOf(args);
    if (read === null) return null;
    return endsAt !== null ? WORDS.UsedUp : WORDS[answers[read]] ?? null;
  };
  const usedUp = () => endsAt === null ? 0 : (endsAt - hub.now) / UNIT;
  const useUp = at => {
    endsAt = at;
    hub.graphqlRemaining = at === null ? 4_000 : 0;
    hub.graphqlReset = at === null ? null : at / 1_000;
  };
  const less = n => Math.max(0, n - 1);

  function snapshot() {
    const map = values => READS.map(read => [read, values[read]]);
    return {
      answers: map(answers), used_up: usedUp(), asked, closed, row: map(row), left: map(left), idle: map(idle),
      hammered, too_soon: tooSoon, withheld,
    };
  }

  async function look(later) {
    if (later) {
      hub.now += UNIT;
      if (usedUp() === 0) useUp(null);
      closed = less(closed);
      for (const read of READS) [left[read], idle[read]] = [less(left[read]), Math.min(LONG, idle[read] + 1)];
    }
    const count = hub.calls.length;
    await it.watcher.poll();
    asked = [...new Set(hub.calls.slice(count).map(readOf))].filter(read => read !== null);
    for (const read of READS) {
      if (!asked.includes(read)) {
        withheld ||= closed === 0 && left[read] === 0;
        continue;
      }
      idle[read] = 0;
      hammered ||= closed > 0;
      tooSoon ||= left[read] > 0;
      if (usedUp() > 0) closed = usedUp();
      else if (answers[read] === "Refused") {
        closed = 1;
        row[read] = Math.min(3, row[read] + 1);
        left[read] = waitAfter(row[read]);
      } else if (answers[read] === "Fine") row[read] = 0;
    }
  }

  async function step(action, [first, second]) {
    switch (action) {
      case "look": await look(first); return true;
      case "answer":
        if (answers[first] === second) return false;
        answers[first] = second;
        break;
      case "use_up":
        if (first < 1 || first > HOURS[model] || usedUp() > 0) return false;
        useUp(hub.now + first * UNIT);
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
