// What happens when GitHub says that it was asked too much. specs/pr-rate-limit.spock has the rules.
import assert from "node:assert/strict";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { gh, isRateLimit } from "../src/github.ts";
import { MINUTE, REPO, START } from "./support/hub.mjs";
import { setup } from "./support/watch.mjs";

// What gh 2.103.2 printed on stderr, against a server that gave these answers. The one with status 429 also had `Retry-After: 600`. The two
// that say nothing of a secondary rate limit are written down as it words the others.
const LIMITS = {
  "too many at once, status 429, GraphQL": "HTTP 429: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (https://api.github.com/graphql)",
  "too many at once, status 403, REST": "gh: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (HTTP 403)",
  "too many at once, status 429 and nothing else, GraphQL": "HTTP 429: Too Many Requests (https://api.github.com/graphql)",
  "too many at once, by its older name, REST": "gh: You have triggered an abuse detection mechanism. Please wait a few minutes before you try again. (HTTP 403)",
  "the hour is used up, REST": "gh: API rate limit exceeded for user ID 1. (HTTP 403)",
  "the hour is used up, status 403, GraphQL": "HTTP 403: API rate limit exceeded for user ID 1. (https://api.github.com/graphql)",
  "the hour is used up, status 200, GraphQL": "GraphQL: API rate limit already exceeded for user ID 1.",
};
const OTHERS = {
  "not found": "HTTP 404: Not Found (https://api.github.com/graphql)",
  "no permission": "gh: Resource not accessible by personal access token (HTTP 403)",
  "a gateway": "HTTP 504: 504 Gateway Timeout (https://api.github.com/graphql)",
  "no network": "error connecting to api.github.com",
};
const SECONDARY = `gh failed (1): ${LIMITS["too many at once, status 403, REST"]}`;
const USED_UP = { core: `gh failed (1): ${LIMITS["the hour is used up, REST"]}`, graphql: `gh failed (1): ${LIMITS["the hour is used up, status 200, GraphQL"]}` };
const OTHER = "example/other";
/** What GH_DEBUG=api puts before each error, in short. */
const EXCHANGE = "* Request to https://api.example.test/graphql\n< HTTP/2.0 404 Not Found\n< X-Ratelimit-Limit: 5000\n< X-Ratelimit-Remaining: 4000\n< X-Ratelimit-Reset: 4102444800\n\n{}\n* Request took 2ms";

const isList = args => args[0] === "pr" && args[1] === "list" && args.includes("open");
const isBranch = args => args[1] === "graphql";
/** Asks for the rules of a branch. */
const isRest = args => args[0] === "api" && args[1].startsWith("repos/");

function starting(options) {
  const it = setup(options);
  it.hub.land(1);
  /** Looks each minute, and returns in which of them something was asked that `of` is true for. */
  it.minutes = async (count, of) => {
    const asked = [];
    for (let n = 1; n <= count; n++) {
      it.hub.calls = [];
      await it.poll();
      if (it.hub.calls.some(of)) asked.push(n);
    }
    return asked;
  };
  return it;
}

/** Past its baseline, with one open pull request. */
async function watching(options) {
  const it = starting(options);
  await it.poll();
  it.hub.open(7);
  assert.deepEqual(await it.poll(), []);
  return it;
}

/** Puts a `gh` first in PATH that prints this on stderr and fails. Like the real one, it takes DEBUG only if GH_DEBUG is not set. */
async function ghSays(t, words, debug = {}, exchange = EXCHANGE) {
  const dir = await mkdtemp(join(tmpdir(), "pr-watch-gh-"));
  await writeFile(join(dir, "words"), `${words}\n`);
  await writeFile(join(dir, "exchange"), `${exchange}\n`);
  await writeFile(join(dir, "gh"), `#!/bin/sh\nif [ -n "\${GH_DEBUG-$DEBUG}" ]; then cat "${dir}/exchange" >&2; fi\ncat "${dir}/words" >&2\nexit 1\n`);
  await chmod(join(dir, "gh"), 0o755);
  const before = { PATH: process.env.PATH, GH_DEBUG: process.env.GH_DEBUG, DEBUG: process.env.DEBUG };
  const restore = values => { for (const [key, value] of Object.entries(values)) if (value === undefined) delete process.env[key]; else process.env[key] = value; };
  restore({ GH_DEBUG: undefined, DEBUG: undefined, ...debug, PATH: `${dir}${delimiter}${before.PATH}` });
  t.after(async () => { restore(before); await rm(dir, { recursive: true }); });
}

/** Whether the look after one that failed like this asks again. */
async function asksAgain(t, words, debug) {
  await ghSays(t, words, debug);
  const it = await watching();
  const fake = it.hub.gh;
  let calls = 0;
  // Only the error is the real thing: what rate_limit says is made up.
  it.hub.gh = async args => {
    if (args[1] === "rate_limit") return fake(args);
    calls += 1;
    return gh(args);
  };
  it.restart();
  await it.poll();
  assert.equal(calls, 1);
  assert.equal(it.fine, false);
  await it.poll();
  return calls === 2;
}

for (const [name, words] of Object.entries(LIMITS)) {
  test(`gh is asked less after a limit: ${name}`, async t => {
    assert.equal(await asksAgain(t, words), false);
  });
}
for (const [name, words] of Object.entries(OTHERS)) {
  for (const debug of [{}, { GH_DEBUG: "api" }, { DEBUG: "api" }]) {
    test(`any other trouble is no limit: ${name}, ${JSON.stringify(debug)}`, async t => {
      assert.equal(await asksAgain(t, words, debug), true);
    });
  }
}

test("with GH_DEBUG a limit is still one, and what is printed about it is the error", async t => {
  await ghSays(t, LIMITS["too many at once, status 403, REST"], { GH_DEBUG: "api" });
  await assert.rejects(gh(["pr", "list"]), { message: SECONDARY });
});

test("a limit without an end stops everything for five minutes, and what was refused waits ten", async () => {
  const it = await watching({ defaultBranch: REPO, others: { "example/other": "p1" } });
  let isLimited = true;
  it.hub.refuse = args => isLimited && isBranch(args) ? SECONDARY : null;
  it.hub.calls = [];
  await it.poll();
  assert.deepEqual(it.hub.calls.map(([, second]) => second), ["graphql", "rate_limit"], "nothing else is asked in that look");
  assert.equal(it.fine, false);
  isLimited = false;
  it.hub.checks(7, { a: "FAILURE" });
  const asked = { branch: [], pulls: [] };
  const told = [];
  for (let n = 1; n <= 10; n++) {
    it.hub.calls = [];
    told.push(...await it.poll());
    if (it.hub.calls.some(isBranch)) asked.branch.push(n);
    if (it.hub.calls.some(isList)) asked.pulls.push(n);
  }
  assert.deepEqual(asked, { branch: [10], pulls: [5, 6, 7, 8, 9, 10] });
  assert.equal(told.length, 2, "late, but told, for each repository");
  assert.equal(it.fine, true);
});

test("a read that is refused again and again waits twice as long each time, though the others are answered in between", async () => {
  const it = await watching({ defaultBranch: true });
  it.hub.refuse = args => isList(args) ? SECONDARY : null;
  await it.poll();
  assert.deepEqual(await it.minutes(150, isList), [10, 30, 70, 110, 150]);
  // Once it is answered, it starts over.
  it.hub.refuse = () => null;
  assert.deepEqual(await it.minutes(41, isList), [40, 41]);
  it.hub.refuse = args => isList(args) ? SECONDARY : null;
  assert.deepEqual(await it.minutes(11, isList), [1, 11]);
});

test("while everything is refused, there is at most one try in five minutes", async () => {
  const it = await watching({ defaultBranch: true, others: { "example/other": "p1", "example/third": "p2" } });
  it.hub.refuse = args => args[1] === "rate_limit" ? null : SECONDARY;
  const asked = await it.minutes(480, args => args[1] !== "rate_limit");
  assert.ok(asked.every((minute, n) => n === 0 || minute - asked[n - 1] >= 5), asked.join());
  assert.ok(asked.filter(minute => minute > 240).length <= 6 * 6, "six reads, each every 40 minutes in the last four hours");
});

test("while the GraphQL calls of the hour are used up nothing is read, and what happened meanwhile is told when GitHub says that it ends", async () => {
  const it = await watching({ defaultBranch: true });
  const reset = (it.hub.now + 18 * MINUTE) / 1_000;
  Object.assign(it.hub, { graphqlRemaining: 0, graphqlReset: reset });
  it.hub.refuse = args => args[1] !== "rate_limit" && it.hub.now < reset * 1_000 ? USED_UP.graphql : null;
  await it.poll();
  it.hub.checks(7, { a: "SUCCESS" });
  assert.deepEqual(await it.minutes(16, () => true), []);
  assert.deepEqual(await it.poll(), ["7 checks-pass"]);
  assert.equal(it.fine, true);
});

/** Uses up the REST calls for so many minutes from the next look on. GraphQL has some left. */
function useUpRest(it, minutes) {
  const end = it.hub.now + (minutes + 1) * MINUTE;
  Object.assign(it.hub, { remaining: 0, reset: end / 1_000, graphqlRemaining: 4_900 });
  it.hub.refuse = args => isRest(args) && it.hub.now < end ? USED_UP.core : null;
}

test("while the REST calls of the hour are used up, only a pass waits that needs them: other pull requests and repositories go on", async () => {
  const it = await watching({ passWhenRequired: REPO, defaultBranch: OTHER, others: { [OTHER]: "p2" } });
  const told = () => it.log.splice(0).filter(({ result }) => result === "delivered").map(({ notice }) => notice.replace(/^pr-watch:|:[0-9a-f]{7}|-[0-9a-f]{8}$/g, ""));
  it.hub.require("main", { rules: ["a"] });
  it.hub.open(8);
  await it.poll();
  told();
  useUpRest(it, 55);
  it.hub.checks(7, { a: "SUCCESS" });
  it.hub.checks(8, { a: "FAILURE" });
  it.hub.land(2);
  it.hub.commitChecks(2, { a: "FAILURE" });
  await it.poll();
  const own = REPO.replace("/", ":"), other = OTHER.replace("/", ":");
  assert.deepEqual(told().sort(), [`${other}:7:checks-pass`, `${other}:8:checks-fail`, `${other}:default:checks-fail`, `${own}:8:checks-fail`].sort());
  assert.equal(it.fine, false, "the pass is still owed");
  it.hub.change(8, { state: "MERGED" });
  await it.poll();
  assert.deepEqual(told().sort(), [`${other}:8:merged`, `${own}:8:merged`].sort());
  assert.deepEqual(await it.minutes(53, isRest), [], "nothing is asked over REST");
  assert.deepEqual(told(), [], "nor is the wait told as trouble with the branch, though the checks ended long ago");
  await it.poll();
  assert.deepEqual(told(), [`${own}:7:checks-pass`]);
  assert.equal(it.fine, true);
});

test("a base branch that was read before the limit is reached counts, and only the pass that needs the other one waits", async () => {
  const it = await watching({ passWhenRequired: true });
  it.hub.open(8, { baseRefName: "next" });
  await it.poll();
  for (const number of [7, 8]) it.hub.checks(number, { a: "SUCCESS" });
  it.hub.refuse = args => isRest(args) && args[1].includes("next") ? SECONDARY : null;
  assert.deepEqual(await it.poll(), ["7 checks-pass"]);
  it.hub.refuse = () => null;
  assert.deepEqual(await it.minutes(9, isRest), []);
  assert.deepEqual(await it.poll(), ["8 checks-pass"]);
});

test("that the hour of one API is used up is no reason for a longer wait after another limit of the other one", async () => {
  const it = await watching({ others: { [OTHER]: "p1" } });
  Object.assign(it.hub, { remaining: 0, reset: (it.hub.now + 56 * MINUTE) / 1_000, graphqlRemaining: 4_900 });
  let isLimited = true;
  it.hub.refuse = args => isLimited && isList(args) && args.includes(REPO) ? SECONDARY : null;
  await it.poll();
  isLimited = false;
  it.hub.checks(7, { a: "FAILURE" });
  const asked = { [REPO]: [], [OTHER]: [] };
  for (let n = 1; n <= 10; n++) {
    it.hub.calls = [];
    await it.poll();
    for (const repo of [REPO, OTHER]) if (it.hub.calls.some(args => isList(args) && args.includes(repo))) asked[repo].push(n);
  }
  assert.deepEqual(asked, { [REPO]: [10], [OTHER]: [5, 6, 7, 8, 9, 10] });
});

test("a limit without an end does not shorten the hour of the other API", async () => {
  const it = await watching({ passWhenRequired: true });
  useUpRest(it, 30);
  const { refuse } = it.hub;
  it.hub.checks(7, { a: "SUCCESS" });
  await it.poll();
  it.hub.refuse = args => isList(args) ? SECONDARY : refuse(args);
  await it.poll();
  it.hub.refuse = refuse;
  assert.deepEqual(await it.minutes(29, isRest), [29]);
});

test("an end that cannot be right is not waited for", async () => {
  // Over by now, more than an hour away, and none.
  for (const [reset, minutes] of [[-60, 10], [100 * 60, 60], [null, 10]]) {
    const it = await watching();
    it.hub.graphqlRemaining = 0;
    it.hub.graphqlReset = reset === null ? null : it.hub.now / 1_000 + 60 + reset;
    it.hub.refuse = args => isList(args) ? SECONDARY : null;
    await it.poll();
    assert.deepEqual(await it.minutes(minutes, isList), [minutes], String(reset));
  }
});

test("an hour that is just over by the clock here, but not by GitHub's, holds up only one look", async () => {
  for (const seconds of [0, 1, 59]) {
    const it = await watching({ others: { [OTHER]: "p1" } });
    it.hub.graphqlRemaining = 0;
    it.hub.graphqlReset = it.hub.now / 1_000 + 60 - seconds;
    it.hub.refuse = args => isList(args) ? USED_UP.graphql : null;
    it.hub.calls = [];
    await it.poll();
    assert.equal(it.hub.calls.filter(isList).length, 1, "nothing else is asked in that look");
    Object.assign(it.hub, { graphqlRemaining: 5_000, graphqlReset: null, refuse: () => null });
    it.hub.checks(7, { a: "FAILURE" });
    assert.equal((await it.poll()).length, 2, `${seconds} s ahead: a minute later, in each repository`);
  }
});

test("a clock that is further ahead does not have GitHub asked each minute", async () => {
  const it = await watching();
  it.hub.graphqlRemaining = 0;
  it.hub.graphqlReset = it.hub.now / 1_000 + 59;
  it.hub.refuse = args => isList(args) ? USED_UP.graphql : null;
  await it.poll();
  assert.deepEqual(await it.minutes(35, isList), [1, 11, 31]);
});

/** The minutes from one to the next, and those until the first one. */
const gaps = minutes => minutes.map((minute, n) => minute - (minutes[n - 1] ?? 0));
const crowd = Array.from({ length: 9 }, (_, n) => `example/${n + 1}`);

test("however many reads are refused again and again, one that is not has its turn after each pause, and they have theirs", async () => {
  const it = await watching({ others: Object.fromEntries(crowd.map(name => [name, "p1"])) });
  // The first nine of ten. In a fixed order, eight are enough to use up every turn.
  const last = crowd.at(-1);
  it.hub.refuse = args => isList(args) && !args.includes(last) ? SECONDARY : null;
  const asked = new Map([REPO, ...crowd].map(name => [name, []]));
  for (let n = 1; n <= 480; n++) {
    it.hub.calls = [];
    await it.poll();
    for (const [name, minutes] of asked) if (it.hub.calls.some(args => isList(args) && args.includes(name))) minutes.push(n);
  }
  const [first, ...others] = gaps(asked.get(last));
  assert.ok(first <= 9 * 5 + 1, `${first}: until each of the nine was refused once`);
  assert.ok(others.length > 80 && others.every(gap => gap === 5), others.join());
  for (const [name, minutes] of asked) assert.ok(minutes.length > 0 && Math.max(...gaps([...minutes, 480])) <= 50, `${name}: ${minutes}`);
});

test("however many repositories cannot ask what is required, one that can has its pass told, and all have their failures told", async () => {
  const it = await watching({ passWhenRequired: true, others: Object.fromEntries(crowd.map(name => [name, "p1"])) });
  const last = crowd.at(-1);
  it.hub.checks(7, { a: "SUCCESS" });
  it.hub.refuse = args => isRest(args) && !args[1].startsWith(`repos/${last}/`) ? SECONDARY : null;
  const heard = async minutes => {
    it.log.length = 0;
    for (let n = 0; n < minutes; n++) await it.poll();
    return it.log.filter(({ result }) => result === "delivered").map(({ repo, event }) => `${repo} ${event.replace(/-[0-9a-f]{8}$/, "")}`);
  };
  assert.deepEqual(await heard(60), [`${last} checks-pass`]);
  await heard(180);
  it.hub.open(8);
  it.hub.checks(8, { a: "FAILURE" });
  assert.deepEqual((await heard(50)).sort(), [REPO, ...crowd].map(name => `${name} checks-fail`).sort());
});

test("a limit while it is asked what a base requires is not taken for a base that cannot be read, and the rest is told", async () => {
  const it = await watching({ passWhenRequired: true });
  it.hub.require("main", { rules: ["required"] });
  it.hub.checks(7, { a: "SUCCESS" });
  it.hub.comment(7, "joshvera");
  it.hub.now += 40 * MINUTE;
  it.hub.branchError = SECONDARY;
  assert.match((await it.poll()).join(), /^7 activity-[0-9a-f]{8}$/, "no checks-unverified");
  it.hub.branchError = null;
  assert.deepEqual(await it.minutes(4, () => true), [], "such a limit can be for both APIs");
  assert.deepEqual(await it.minutes(5, isList), [1, 2, 3, 4, 5]);
  assert.deepEqual(await it.poll(), ["7 checks-missing"]);
  assert.equal(it.log.some(({ event }) => event.startsWith("checks-unverified")), false);
});

test("a limit at the first look of all does not put off the baseline, and what passed before it is told once it can be asked", async () => {
  const it = starting({ passWhenRequired: true });
  it.hub.open(7);
  it.hub.checks(7, { a: "SUCCESS" });
  useUpRest(it, 20);
  assert.deepEqual(await it.poll(), []);
  it.hub.open(8);
  it.hub.checks(8, { a: "FAILURE" });
  assert.match((await it.poll()).join(), /^8 checks-fail-[0-9a-f]{8}$/);
  assert.deepEqual(await it.minutes(18, isRest), []);
  assert.deepEqual(await it.poll(), ["7 checks-pass"]);
});

test("while GitHub is not asked, host-watch and a message that is owed go on", async () => {
  const it = await watching({ hostWatch: { projectId: "p1", heartbeat: "beat" } });
  const { prompt } = it.ono;
  it.hub.checks(7, { a: "FAILURE" });
  it.ono.prompt = async () => { throw new Error("no answer"); };
  await it.poll();
  it.hub.refuse = args => isList(args) ? SECONDARY : null;
  await it.poll();
  it.ono.prompt = prompt;
  it.hub.calls = [];
  assert.equal((await it.poll()).length, 1, "the failure");
  for (let n = 0; n < 3; n++) await it.poll();
  assert.deepEqual(it.hub.calls, []);
  assert.match(it.ono.prompts.map(({ text }) => text).join("\n"), /checks failed[^]*host-watch/);
});

test("a limit is printed once for each time that it is reached, with when it goes on", async () => {
  const it = await watching();
  it.hub.refuse = args => isList(args) ? SECONDARY : null;
  it.said.length = 0;
  await it.poll();
  const at = minutes => new Date(it.hub.now + minutes * MINUTE).toISOString();
  assert.deepEqual(it.said, [`${REPO}: GitHub's rate limit is reached. This is read again after ${at(10)}, and nothing before ${at(5)}`]);
  await it.minutes(9, () => true);
  assert.equal(it.said.length, 1);
  await it.poll();
  assert.equal(it.said.length, 2);
});

test("a used-up hour is printed once, with which API it is and when it ends", async () => {
  const it = await watching({ passWhenRequired: true });
  it.hub.checks(7, { a: "SUCCESS" });
  useUpRest(it, 20);
  it.said.length = 0;
  await it.poll();
  const end = new Date(it.hub.now + 20 * MINUTE).toISOString();
  await it.minutes(19, () => true);
  assert.deepEqual(it.said, [`${REPO} required checks: GitHub's REST calls of this hour are used up. What needs them is not read before ${end}`]);
});

// Only gh's failed response headers count. Neither earlier exchanges, the
// request, the body, nor inherited debug output may choose a deadline.
async function refusedOnce(t, { headers, status = 429, words = "HTTP 429: Too Many Requests", where = isList, restMinutes }) {
  const it = await watching({ defaultBranch: true, passWhenRequired: true });
  if (restMinutes !== undefined) useUpRest(it, restMinutes);
  it.hub.checks(7, { build: "SUCCESS" });
  const exchange = [
    "* Request to https://api.example.test",
    "> Authorization: private-example",
    "< HTTP/2.0 200 OK",
    "< Retry-After: 8888",
    "", "{}", "* Request took 5ms",
    "* Request to https://api.example.test",
    "< HTTP/2.0 " + status,
    ...headers.map(field => "< " + field),
    "", '{"title":"private-example","message":"Retry-After: 9999"}', "* Request took 2ms",
  ].join("\n");
  await ghSays(t, words, { DEBUG: "api" }, exchange);
  const answer = it.hub.gh;
  let refused = false;
  it.hub.gh = async args => {
    if (refused || !where(args)) return answer(args);
    refused = true;
    it.hub.calls.push(args);
    return gh(args);
  };
  it.restart();
  it.said.length = 0;
  it.hub.calls = [];
  await it.poll();
  assert.equal(it.fine, false);
  assert.doesNotMatch(it.said.join(), /private-example|Authorization|Request took/);
  return it;
}

for (const [name, where] of [["pr list", isList], ["default branch", isBranch], ["required checks", isRest]]) {
  test(name + " respects a short Retry-After down to the second and reports the blind interval once", async t => {
    const it = await refusedOnce(t, { headers: ["rEtRy-AfTeR: 91", "X-RateLimit-Remaining: 3"], where });
    const end = it.hub.now + 91_000;
    assert.ok(!it.hub.calls.some(args => args[1] === "rate_limit"), "no probe inside the pause");
    it.hub.calls = [];
    it.hub.now = end - 1;
    assert.equal(await it.watcher.poll(), false);
    assert.deepEqual(it.hub.calls, []);
    assert.equal(it.said.length, 1);
    assert.match(it.said[0], /Retry-After/);
    assert.ok(it.said[0].includes(new Date(end).toISOString()));
    it.hub.now = end;
    assert.equal(await it.watcher.poll(), true);
    assert.ok(it.hub.calls.some(where));
    assert.equal(it.log.filter(e => e.event === "checks-pass").length, 1);
  });
}

test("a long Retry-After outlasts the fallback cap, without losing failures that appear meanwhile", async t => {
  const it = await refusedOnce(t, { headers: ["Retry-After: 3000"] });
  it.hub.checks(7, { a: "FAILURE", b: null });
  assert.deepEqual(await it.minutes(49, () => true), []);
  assert.match((await it.poll()).join(), /^7 checks-fail-/);
  assert.deepEqual(await it.poll(), []);
});

test("a Retry-After date takes precedence over a shorter reset when both limits apply", async t => {
  const end = START + 10 * MINUTE;
  const it = await refusedOnce(t, { headers: [
    "Retry-After: " + new Date(end).toUTCString(), "X-RateLimit-Remaining: 0", "X-RateLimit-Reset: " + (end / 1_000 - 180),
  ] });
  assert.deepEqual(await it.minutes(7, isList), [7]);
});

test("a second refusal cannot hide the other repository after each Retry-After", async t => {
  const it = await watching({ others: { [OTHER]: "p2" } });
  await ghSays(t, "HTTP 429: Too Many Requests", {}, "< HTTP/2.0 429\n< Retry-After: 120\n\n{}\n* Request took 2ms");
  const answer = it.hub.gh;
  it.hub.gh = async args => {
    if (!isList(args) || args.includes(OTHER)) return answer(args);
    it.hub.calls.push(args);
    return gh(args);
  };
  it.restart();
  await it.poll();
  assert.deepEqual(await it.minutes(6, args => isList(args) && args.includes(OTHER)), [2, 4, 6]);
});

test("a Retry-After on the quota probe itself counts from its answer", async t => {
  const it = await watching();
  await ghSays(t, "HTTP 429: Too Many Requests", {}, "< HTTP/2.0 429\n< Retry-After: 120\n\n{}\n* Request took 2ms");
  const answer = it.hub.gh;
  it.hub.gh = async args => {
    if (args[1] !== "rate_limit") return answer(args);
    it.hub.now += 20_000;
    return gh(args);
  };
  it.hub.refuse = args => isList(args) ? SECONDARY : null;
  it.restart();
  await it.poll();
  it.hub.refuse = () => null;
  const deadline = it.hub.now + 2 * MINUTE;
  assert.ok(it.said.at(-1).includes(new Date(deadline).toISOString()));
  it.hub.calls = [];
  it.hub.now = deadline - 1;
  assert.equal(await it.watcher.poll(), false);
  assert.deepEqual(it.hub.calls, []);
  it.hub.now = deadline;
  assert.equal(await it.watcher.poll(), true);
});

test("a response from an earlier page cannot delay a later network failure", async t => {
  await ghSays(t, "error connecting to api.example.test", {}, [
    "* Request to https://api.example.test", "< HTTP/2.0 429", "< Retry-After: 900", "", "{}", "* Request took 2ms",
    "* Request to https://api.example.test", "> Authorization: private-example", "* Request took 1ms",
  ].join("\n"));
  await assert.rejects(gh(["pr", "list"]), error => {
    assert.equal(isRateLimit(error), false);
    assert.equal(error.message, "gh failed (1): error connecting to api.example.test");
    return true;
  });
});

test("an exhausted REST hour can last longer than Retry-After without delaying GraphQL", async t => {
  const end = START + 12 * MINUTE;
  const it = await refusedOnce(t, {
    where: isRest, status: 403, words: "gh: Forbidden (HTTP 403)",
    headers: ["Retry-After: 120", "X-RateLimit-Remaining: 0", "X-RateLimit-Reset: " + end / 1_000],
  });
  assert.deepEqual(await it.minutes(1, () => true), []);
  assert.deepEqual(await it.minutes(1, isList), [1]);
  assert.ok(!it.hub.calls.some(isRest));
  assert.deepEqual(await it.minutes(6, isRest), []);
  assert.deepEqual(await it.poll(), ["7 checks-pass"]);
});

test("the exhausted response's reset is authoritative even when the probe would disagree", async t => {
  const end = START + 6 * MINUTE;
  const it = await refusedOnce(t, {
    status: 200, words: "GraphQL: API rate limit already exceeded",
    headers: ["X-RateLimit-Remaining: 0", "X-RateLimit-Reset: " + end / 1_000],
  });
  assert.deepEqual(await it.minutes(3, isList), [3]);
});

for (const value of ["0", "00", new Date(START + 3 * MINUTE).toUTCString()]) {
  test("a non-future Retry-After stops the rest of this poll and reports both fallback deadlines: " + value, async t => {
    const it = await refusedOnce(t, { where: isBranch, headers: ["Retry-After: " + value] });
    const at = n => new Date(it.hub.now + n * MINUTE).toISOString();
    assert.deepEqual(it.hub.calls.map(args => args[1]), ["graphql", "rate_limit"]);
    assert.equal(it.said.length, 1);
    assert.ok(it.said[0].includes(at(5)) && it.said[0].includes(at(10)) && !it.said[0].includes(at(0)), it.said[0]);
    assert.deepEqual(await it.minutes(4, () => true), []);
    assert.equal(it.fine, false);
    assert.equal(it.said.length, 1);
    assert.deepEqual(await it.minutes(1, isList), [1]);
    assert.deepEqual(await it.minutes(5, isBranch), [5]);
    assert.equal(it.fine, true);
  });
}

for (const source of ["refusal", "quota probe"]) {
  test("zero on the " + source + " preserves exponential backoff across repeated refusals", async t => {
    const it = await watching({ defaultBranch: true });
    await ghSays(t, "HTTP 429: Too Many Requests", {}, "< HTTP/2.0 429\n< Retry-After: 0\n\n{}\n* Request took 2ms");
    const answer = it.hub.gh;
    it.hub.gh = async args => {
      if (source === "refusal" ? !isBranch(args) : args[1] !== "rate_limit") return answer(args);
      it.hub.calls.push(args);
      return gh(args);
    };
    if (source === "quota probe") it.hub.refuse = args => isBranch(args) ? SECONDARY : null;
    it.restart();
    it.hub.calls = [];
    it.said.length = 0;
    await it.poll();
    const first = it.hub.now;
    const initial = it.hub.calls.map(args => args[1]);
    const attempts = await it.minutes(70, isBranch);
    assert.deepEqual({ initial, attempts }, { initial: ["graphql", "rate_limit"], attempts: [10, 30, 70] });
    const at = n => new Date(first + n * MINUTE).toISOString();
    assert.equal(it.said.length, 4);
    for (const [index, minute] of [0, 10, 30, 70].entries()) {
      const line = it.said[index];
      assert.ok(line.includes(at(minute + 5)) && line.includes(at([10, 30, 70, 110][index])) && !line.includes(at(minute)), line);
    }
  });
}

for (const source of ["header", "probe"]) {
  test("zero with exhausted REST quota uses the " + source + " reset and reports only the REST pause", async t => {
    const end = START + 11 * MINUTE;
    const headers = ["Retry-After: 00", "X-RateLimit-Remaining: 0"];
    if (source === "header") headers.push("X-RateLimit-Reset: " + end / 1_000);
    const it = await refusedOnce(t, { where: isRest, headers, status: 403, words: "gh: Forbidden (HTTP 403)", restMinutes: 8 });
    assert.equal(it.hub.calls.filter(args => args[1] === "rate_limit").length, source === "probe" ? 1 : 0);
    assert.equal(it.said.length, 1);
    assert.match(it.said[0], /REST/);
    assert.doesNotMatch(it.said[0], /Retry-After|PR and default branch/);
    assert.ok(it.said[0].includes(new Date(end).toISOString()), it.said[0]);
    assert.deepEqual(await it.minutes(1, isList), [1]);
    assert.ok(!it.hub.calls.some(isRest));
    assert.deepEqual(await it.minutes(6, isRest), []);
    assert.equal(it.fine, false);
    assert.deepEqual(await it.poll(), ["7 checks-pass"]);
    assert.equal(it.fine, true);
  });
}

for (const value of ["-1", "9.5", "123seconds", "99999999999999999999"]) {
  test("a malformed Retry-After uses the reported fallback: " + value, async t => {
    const it = await refusedOnce(t, { headers: ["Retry-After: " + value] });
    assert.deepEqual(await it.minutes(10, isList), [10]);
    assert.ok(it.said[0].includes(new Date(START + 13 * MINUTE).toISOString()));
  });
}

test("a permission error with ordinary quota headers and a body mentioning Retry-After stays an ordinary error", async t => {
  const it = await refusedOnce(t, {
    status: 403, words: "gh: Forbidden (HTTP 403)", headers: ["X-RateLimit-Remaining: 22", "X-RateLimit-Reset: 4102444800"],
  });
  assert.deepEqual(await it.minutes(1, isList), [1]);
});
