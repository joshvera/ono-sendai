// What happens when GitHub says that it was asked too much. specs/pr-rate-limit.spock has the rules.
import assert from "node:assert/strict";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { gh } from "../src/github.ts";
import { MINUTE, REPO } from "./support/hub.mjs";
import { setup } from "./support/watch.mjs";

// What gh 2.103.2 printed on stderr, against a server that gave these answers. The one with status 429 also had `Retry-After: 600`.
const LIMITS = {
  "too many at once, status 429, GraphQL": "HTTP 429: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (https://api.github.com/graphql)",
  "too many at once, status 403, REST": "gh: You have exceeded a secondary rate limit. Please wait a few minutes before you try again. (HTTP 403)",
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
/** What GH_DEBUG=api puts before each error, in short. */
const EXCHANGE = "* Request to https://api.github.com/graphql\n< HTTP/2.0 404 Not Found\n< X-Ratelimit-Limit: 5000\n< X-Ratelimit-Remaining: 4000\n< X-Ratelimit-Reset: 4102444800";

const isList = args => args[0] === "pr" && args[1] === "list" && args.includes("open");
const isBranch = args => args[1] === "graphql";

/** Past its baseline, with one open pull request. */
async function watching(options) {
  const it = setup(options);
  it.hub.land(1);
  await it.poll();
  it.hub.open(7);
  assert.deepEqual(await it.poll(), []);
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

/** Puts a `gh` first in PATH that prints this on stderr and fails. Like the real one, it takes DEBUG only if GH_DEBUG is not set. */
async function ghSays(t, words, debug = {}) {
  const dir = await mkdtemp(join(tmpdir(), "pr-watch-gh-"));
  await writeFile(join(dir, "words"), `${words}\n`);
  await writeFile(join(dir, "exchange"), `${EXCHANGE}\n`);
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

test("a used-up hour stops everything until GitHub says that it ends, and what happened meanwhile is told", async () => {
  for (const bucket of ["core", "graphql"]) {
    const it = await watching({ defaultBranch: true });
    const reset = (it.hub.now + 18 * MINUTE) / 1_000;
    Object.assign(it.hub, bucket === "core" ? { remaining: 0, reset } : { graphqlRemaining: 0, graphqlReset: reset });
    it.hub.refuse = args => args[1] !== "rate_limit" && it.hub.now < reset * 1_000 ? `gh failed (1): ${LIMITS["the hour is used up, REST"]}` : null;
    await it.poll();
    it.hub.checks(7, { a: "SUCCESS" });
    assert.deepEqual(await it.minutes(16, () => true), [], bucket);
    assert.deepEqual(await it.poll(), ["7 checks-pass"], bucket);
    assert.equal(it.fine, true);
  }
});

test("an end that cannot be right is not waited for", async () => {
  // Over by now, more than an hour away, and none.
  for (const [reset, minutes] of [[-60, 10], [100 * 60, 60], [null, 10]]) {
    const it = await watching();
    it.hub.remaining = 0;
    it.hub.reset = reset === null ? null : it.hub.now / 1_000 + 60 + reset;
    it.hub.refuse = args => isList(args) ? SECONDARY : null;
    await it.poll();
    assert.deepEqual(await it.minutes(minutes, isList), [minutes], String(reset));
  }
});

test("a limit while it is asked what a base requires is not taken for a base that cannot be read", async () => {
  const it = await watching({ passWhenRequired: true });
  it.hub.require("main", { rules: ["required"] });
  it.hub.checks(7, { a: "SUCCESS" });
  it.hub.now += 40 * MINUTE;
  it.hub.branchError = SECONDARY;
  assert.deepEqual(await it.poll(), [], "no checks-unverified");
  it.hub.branchError = null;
  assert.deepEqual(await it.minutes(9, () => true), []);
  assert.deepEqual(await it.poll(), ["7 checks-missing"]);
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
