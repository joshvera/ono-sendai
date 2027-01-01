// What GitHub says about the pull requests of one repository, through `gh` and its sign-in. Names, titles and texts
// that a stranger can choose end here: what leaves this file is numbers, fixed words, SHAs and hashes.
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import process from "node:process";
import { fields, integer, json, list, matching, oneOf, text, time } from "#pr-watch/parse";
import type { Parse } from "#pr-watch/parse";

export const MERGEABLE = ["MERGEABLE", "CONFLICTING", "UNKNOWN"] as const;
export const REVIEW_STATES = ["APPROVED", "CHANGES_REQUESTED", "REVIEW_REQUIRED", "NONE"] as const;
export type Mergeable = (typeof MERGEABLE)[number];
export type ReviewState = (typeof REVIEW_STATES)[number];

export type Checks = {
  state: "pending" | "pass" | "fail";
  passed: number; failed: number; running: number;
  /** Whether nothing runs, and nothing has just ended that another check may have waited for. */
  isSettled: boolean;
  /** Stands for the set of checks that failed. */
  failing: string;
  /** Whether the last of them ended so long ago that no other is about to begin. */
  isLongOver: boolean;
};
/**
 * What the base branch requires of a head: how many checks, and how many of them have not reported. Or why that could
 * not be read, in words for the person who runs this.
 */
export type Required = { total: number; missing: number } | { unreadable: string };
/** What it takes to ask that. It stays while GitHub's limit stands in the way. */
export type Question = { base: string; reported: ReadonlySet<string> };
/** Comments and reviews, by who wrote them. */
export type Activity = { trusted: number; outsiders: number; /** Stands for all of them. */ digest: string };

type Common = { number: number; headSha: string; createdAt: number };
export type OpenPr = Common & {
  state: "OPEN"; checks: Checks; mergeable: Mergeable; reviewState: ReviewState; activity: Activity;
  /** Null if that was not asked: the repository does not wait for it, or the checks do not pass. */
  required: Required | Question | null;
};
export type EndedPr = Common & { state: "MERGED" | "CLOSED" };
export type Pr = OpenPr | EndedPr;

/** Runs `gh` and returns what it printed. */
export type Gh = (args: readonly string[]) => Promise<string>;

/** As GitHub words it, over REST and GraphQL. `gh` prints that sentence and the status. */
const RATE_LIMIT = /\bAPI rate limit (?:already )?exceeded|\bsecondary rate limit\b|\babuse detection mechanism\b|\bHTTP 429\b/i;

/** Whether a call failed because GitHub was asked too much. Every other trouble, also another 403, is no reason to ask less. */
export const isRateLimit = (error: unknown): boolean => error instanceof Limited || error instanceof Error && RATE_LIMIT.test(error.message);

/** GitHub counts the calls of an hour for each. `gh pr` uses GraphQL, and `gh api` REST, which is called core here. */
export const APIS = ["core", "graphql"] as const;
export type Api = (typeof APIS)[number];

/** The hour that GitHub counts by. */
const LONGEST_RESET_MS = 60 * 60_000;
/** How far the clock here may be ahead of GitHub's. */
const MOST_AHEAD_MS = 60_000;

function resetAt(end: number, now: number): number | null {
  // If they are used up after the end, the clock here is ahead, and it is over soon.
  const until = end > now ? end : end + MOST_AHEAD_MS;
  return until > now ? Math.min(until, now + LONGEST_RESET_MS) : null;
}

class Limited extends Error {
  retryAfter?: string;
  reset?: number;
}

// GitHub sends seconds. Only future deadlines count; non-future delays such as
// 0 fall through to reset, quota probe, or backoff. Also accept the HTTP date
// form, but not the many other things Date.parse takes for dates, such as a
// negative number.
function retryAt(value: string | undefined, now: number): number | null {
  if (!value) return null;
  if (/^\d+$/.test(value)) {
    const until = now + Number(value) * 1_000;
    return until > now && Number.isFinite(new Date(until).getTime()) ? until : null;
  }
  const date = new Date(value);
  return date.getTime() > now && date.toUTCString() === value ? date.getTime() : null;
}

/** A secondary limit may apply to both APIs. Only the exhausted API waits for its hour, even when both headers are present. */
export async function readLimits(run: Gh, api: Api, clock: () => number, error: unknown) {
  if (error instanceof Limited) {
    const now = clock();
    const retry = retryAt(error.retryAfter, now);
    const reset = error.reset === undefined ? null : resetAt(error.reset, now);
    if (retry !== null || reset !== null) return { retry, reset };
  }
  // Only probe if the refusal gave no usable deadline. This call can itself hit a secondary limit.
  try {
    const resources = fields(fields(json(await run(["api", "rate_limit"]), "rate_limit"), "rate_limit").resources, "resources");
    const { remaining, reset } = fields(resources[api], api);
    const empty = integer(0)(remaining, `${api}.remaining`) === 0;
    return { retry: null, reset: empty ? resetAt(integer(0)(reset, `${api}.reset`) * 1_000, clock()) : null };
  } catch (probe) {
    return { retry: probe instanceof Limited ? retryAt(probe.retryAfter, clock()) : null, reset: null };
  }
}

// gh pr list/view hide response headers. Keep the exchange private, including
// on timeout or truncation. Only the final response's header block counts.
function failure(code: string | number, stderr: string): Error {
  const lines = stderr.trim().split(/\r?\n/);
  const end = lines.findLastIndex(line => line.startsWith("* Request took "));
  const diagnostic = lines[end + 1] ?? "";
  const message = `gh failed (${code}): ${/^[*<>]/.test(diagnostic) ? "request failed" : diagnostic}`;
  const request = lines.findLastIndex(line => line.startsWith("* Request to "));
  const start = lines.findIndex((line, i) => i > request && /^< HTTP\/[\d.]+ \d{3}\b/.test(line));
  if (start < 0) return new Error(message);
  const status = lines[start]?.split(" ")[2];
  const headers = new Map<string, string>();
  for (const line of lines.slice(start + 1)) {
    const pair = /^< ([\w-]+):\s*(.*)$/.exec(line);
    if (!pair?.[1]) break;
    headers.set(pair[1].toLowerCase(), pair[2]?.trim() ?? "");
  }
  const retry = headers.get("retry-after");
  const empty = headers.get("x-ratelimit-remaining") === "0";
  if (!RATE_LIMIT.test(message) && status !== "429" && !(status === "403" && (retry || empty))) return new Error(message);
  const limit = new Limited(message);
  if (retry) limit.retryAfter = retry;
  const reset = headers.get("x-ratelimit-reset");
  if (empty && reset && /^\d+$/.test(reset) && Number.isSafeInteger(Number(reset) * 1_000)) limit.reset = Number(reset) * 1_000;
  return limit;
}

export const gh: Gh = args => new Promise((resolve, reject) => {
  const env = { ...process.env, GH_DEBUG: "api", GH_FORCE_TTY: "", NO_COLOR: "1" };
  execFile("gh", args, { env, maxBuffer: 64 * 1024 * 1024, timeout: 60_000 }, (error, stdout, stderr) => {
    if (error === null) resolve(stdout);
    else reject(failure(error.code ?? "stopped", stderr));
  });
});

const digest = (parts: readonly string[]): string =>
  createHash("sha256").update(JSON.stringify([...parts].sort())).digest("hex").slice(0, 8);

type Verdict = "passed" | "skipped" | "failed" | "running";
const VERDICTS: ReadonlyMap<unknown, Verdict> = new Map<unknown, Verdict>([
  ["SUCCESS", "passed"], ["SKIPPED", "skipped"], ["NEUTRAL", "skipped"],
  ...["FAILURE", "ERROR", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"].map(one => [one, "failed"] as const),
]);

type Check = {
  name: string;
  /** What a branch protection or a ruleset calls it. */
  context: string;
  verdict: Verdict; startedAt: number; completedAt: number;
};

const check: Parse<Check> = (value, at) => {
  const one = fields(value, at);
  const isRun = oneOf("CheckRun", "StatusContext")(one.__typename, `${at}.__typename`) === "CheckRun";
  const when = (key: string) => typeof one[key] === "string" && one[key] !== "" ? time(one[key], `${at}.${key}`) : 0;
  const context = isRun ? one.name : one.context;
  return {
    name: JSON.stringify(isRun ? [one.workflowName, one.name] : [one.context]),
    context: typeof context === "string" ? context : "",
    // Whatever is not known here, such as a new word of GitHub's, does not count as finished.
    verdict: (isRun && one.status !== "COMPLETED" ? undefined : VERDICTS.get(isRun ? one.conclusion : one.state)) ?? "running",
    startedAt: when("startedAt"),
    completedAt: when(isRun ? "completedAt" : "startedAt"),
  };
};

/** A job that waits for others has no check yet when the last of them ends. It has to be quiet for this long. */
const QUIET_MS = 30_000;
/**
 * A required check that has not reported this long after the last one ended is not expected any more. And a failure does not wait longer than
 * this for the checks to settle.
 */
export const PATIENCE_MS = 30 * 60_000;

/** One for each name. */
function latestChecks(rollup: unknown, at: string): Check[] {
  // Of two runs with one name, the later one counts. `gh pr checks` also tells apart what started them, but its JSON for a list does not say.
  const latest = new Map<string, Check>();
  for (const one of list(check)(rollup, at)) {
    const other = latest.get(one.name);
    if (other === undefined || one.startedAt >= other.startedAt) latest.set(one.name, one);
  }
  return [...latest.values()];
}

function summarize(checks: readonly Check[], now: number): Checks {
  const count = (verdict: Verdict) => checks.filter(one => one.verdict === verdict).length;
  const [passed, failed, running] = [count("passed"), count("failed"), count("running")];
  const isOver = (since: number) => checks.every(one => now - one.completedAt >= since);
  const isSettled = running === 0 && isOver(QUIET_MS);
  return {
    // Without any check that passed there is nothing to call green: they may not have started.
    state: failed > 0 ? "fail" : passed > 0 && isSettled ? "pass" : "pending",
    passed, failed, running, isSettled, isLongOver: isOver(PATIENCE_MS),
    failing: digest(checks.filter(one => one.verdict === "failed").map(one => one.name)),
  };
}

function summarizeActivity(comments: unknown, reviews: unknown, at: string, trustedActors: ReadonlySet<string>): Activity {
  const entry: Parse<{ id: string; isTrusted: boolean; isDraft: boolean }> = (value, where) => {
    const one = fields(value, where);
    // A deleted account has no login. It is an outsider.
    const login = one.author === null ? "" : fields(one.author, `${where}.author`).login;
    return {
      id: text(one.id, `${where}.id`),
      isTrusted: typeof login === "string" && trustedActors.has(login.toLowerCase()),
      // Not submitted yet. Only its own author sees it.
      isDraft: one.state === "PENDING",
    };
  };
  const all = [...list(entry)(comments, `${at}.comments`), ...list(entry)(reviews, `${at}.reviews`)].filter(one => !one.isDraft);
  const trusted = all.filter(one => one.isTrusted).length;
  return { trusted, outsiders: all.length - trusted, digest: digest(all.map(one => one.id)) };
}

const COMMON = ["number", "state", "headRefOid", "createdAt"];
const OPEN = [...COMMON, "mergeable", "reviewDecision", "comments", "reviews", "statusCheckRollup"];
const MOST_OPEN = 200;
const RECENTLY_ENDED = 30;
/** `gh pr list` cuts the checks, comments and reviews of each pull request here. `gh pr view` has all. */
const LONGEST_LIST = 100;

const common = (value: Record<string, unknown>, at: string): Common => ({
  number: integer(1)(value.number, `${at}.number`),
  headSha: matching(/^[0-9a-f]{40,64}$/)(value.headRefOid, `${at}.headRefOid`),
  createdAt: time(value.createdAt, `${at}.createdAt`),
});

const ended: Parse<EndedPr | null> = (value, at) => {
  const one = fields(value, at);
  const state = oneOf("OPEN", "MERGED", "CLOSED")(one.state, `${at}.state`);
  // It was reopened between two calls. The next poll has it among the open ones.
  return state === "OPEN" ? null : { ...common(one, at), state };
};

type Query = { repo: string; trustedActors: ReadonlySet<string>; now: number; passWhenRequired: boolean };

const open = ({ trustedActors, now, passWhenRequired }: Query): Parse<OpenPr> => (value, at) => {
  const one = fields(value, at);
  const all = latestChecks(one.statusCheckRollup ?? [], `${at}.statusCheckRollup`);
  const checks = summarize(all, now);
  return {
    ...common(one, at), state: "OPEN", checks,
    mergeable: oneOf(...MERGEABLE)(one.mergeable, `${at}.mergeable`),
    reviewState: oneOf(...REVIEW_STATES)(one.reviewDecision || "NONE", `${at}.reviewDecision`),
    activity: summarizeActivity(one.comments, one.reviews, at, trustedActors),
    required: passWhenRequired && checks.state === "pass"
      ? { base: text(one.baseRefName, `${at}.baseRefName`), reported: new Set(all.map(check => check.context)) } : null,
  };
};

/** How many rules GitHub gives at once. */
const RULES_PAGE = 100;

/**
 * The names of the checks that a branch requires, by its branch protection and by the rulesets that apply to it. Both
 * can be read by whoever can read the repository.
 */
async function readRequired(run: Gh, repo: string, branch: string): Promise<ReadonlySet<string>> {
  const at = `${repo}: the answer of gh`;
  const ask = async (path: string) => json(await run(["api", `repos/${repo}/${path}`]), at);
  const name = encodeURIComponent(branch);
  const required = new Set<string>();

  // The rest of a branch protection takes an admin. This summary of it does not.
  const { protected: isProtected, protection } = fields(await ask(`branches/${name}`), at);
  if (isProtected !== false) {
    const checks = fields(fields(protection, `${at}.protection`).required_status_checks, `${at}.required_status_checks`);
    if (checks.enforcement_level !== "off") {
      for (const context of list(text)(checks.contexts, `${at}.contexts`)) required.add(context);
    }
  }

  for (let page = 1; ; page++) {
    const rules = list(fields)(await ask(`rules/branches/${name}?per_page=${RULES_PAGE}&page=${page}`), `${at}.rules`);
    for (const rule of rules) {
      if (rule.type !== "required_status_checks") continue;
      const { required_status_checks: checks } = fields(rule.parameters, `${at}.parameters`);
      for (const one of list(fields)(checks, `${at}.required_status_checks`)) required.add(text(one.context, `${at}.context`));
    }
    if (rules.length < RULES_PAGE) return required;
  }
}

/** Answers the question of each: what its base branch still waits for. Throws only if GitHub's limit stands in the way. The rest stays open. */
export async function askRequired(run: Gh, repo: string, prs: readonly OpenPr[]): Promise<void> {
  const bases = new Map<string, ReadonlySet<string> | { unreadable: string }>();
  for (const pr of prs) {
    if (pr.required === null || !("base" in pr.required)) continue;
    const { base, reported } = pr.required;
    let required = bases.get(base);
    if (required === undefined) {
      try {
        required = await readRequired(run, repo, base);
      } catch (error) {
        // That says nothing about this branch.
        if (isRateLimit(error)) throw error;
        required = { unreadable: error instanceof Error ? error.message : "something was thrown that is no error" };
      }
      bases.set(base, required);
    }
    pr.required = "unreadable" in required ? required
      : { total: required.size, missing: [...required].filter(one => !reported.has(one)).length };
  }
}

/** All open pull requests, those that ended lately, and each in `wasOpen`, however long ago it ended. See `askRequired` for what is left open. */
export async function readPrs(run: Gh, query: Query, wasOpen: readonly number[]): Promise<Pr[]> {
  const ask = async (args: string[], keys: string[]) =>
    json(await run([...args, "--repo", query.repo, "--json", keys.join(",")]), `${query.repo}: the answer of gh`);
  // The base is asked for only where it is used.
  const keys = query.passWhenRequired ? [...OPEN, "baseRefName"] : OPEN;
  const listed = list(fields)(await ask(["pr", "list", "--state", "open", "--limit", String(MOST_OPEN)], keys), "open");
  const opened: OpenPr[] = [];
  for (const [index, one] of listed.entries()) {
    const pr = open(query)(one, `open[${index}]`);
    const isCut = [one.statusCheckRollup, one.comments, one.reviews].some(part => Array.isArray(part) && part.length >= LONGEST_LIST);
    opened.push(isCut ? open(query)(await ask(["pr", "view", String(pr.number)], keys), `pr ${pr.number}`) : pr);
  }
  // "closed" has the merged ones too, newest first. So whatever was opened and merged since the last poll is among them.
  const over = list(ended)(await ask(["pr", "list", "--state", "closed", "--limit", String(RECENTLY_ENDED)], COMMON), "closed");
  const found = new Map<number, Pr>(opened.map(pr => [pr.number, pr]));
  for (const pr of over) if (pr !== null) found.set(pr.number, pr);
  for (const number of wasOpen.filter(one => !found.has(one))) {
    const pr = ended(await ask(["pr", "view", String(number)], COMMON), `pr ${number}`);
    if (pr !== null) found.set(number, pr);
  }
  return [...found.values()].sort((a, b) => a.number - b.number);
}

export type BrokenCommit = { sha: string; checks: Checks };
/** `broken` has the oldest first. */
export type DefaultBranch = { head: string; broken: BrokenCommit[] };

/**
 * How many commits of the default branch are watched. The older a commit, the less likely that its checks still run.
 * Always as many, so that one that was never seen cannot come into view later and be taken for news.
 */
const WATCHED = 20;
/** The history also has what merges brought in, so it is read until it has enough of the branch's own commits. */
const MOST_PAGES = 10;
const inRepo = (query: string, of = "") =>
  `query($owner:String!,$name:String!${of}){repository(owner:$owner,name:$name){${query}}}`;
const HISTORY_QUERY = inRepo(`defaultBranchRef{target{... on Commit{oid history(first:100,after:$after){
  pageInfo{hasNextPage endCursor} nodes{oid parents(first:1){nodes{oid}} statusCheckRollup{state}}}}}}`, ",$after:String");
const CHECKS_QUERY = inRepo(`object(oid:$oid){... on Commit{statusCheckRollup{contexts(first:100,after:$after){
  pageInfo{hasNextPage endCursor} nodes{__typename
    ... on CheckRun{name status conclusion startedAt completedAt checkSuite{workflowRun{workflow{name}}}}
    ... on StatusContext{context state createdAt}}}}}}`, ",$oid:GitObjectID!,$after:String");

const sha = matching(/^[0-9a-f]{40,64}$/);

type Listed = { sha: string; parent: string | null; isGreen: boolean };

const listed: Parse<Listed> = (value, at) => {
  const one = fields(value, at);
  const [parent] = list(fields)(fields(one.parents, `${at}.parents`).nodes, `${at}.parents`);
  const rollup = one.statusCheckRollup;
  return {
    sha: sha(one.oid, `${at}.oid`),
    parent: parent === undefined ? null : sha(parent.oid, `${at}.parents.oid`),
    // Without a check there is no rollup. Any word but this one can hide a failure.
    isGreen: rollup === null || fields(rollup, `${at}.statusCheckRollup`).state === "SUCCESS",
  };
};

/** As `gh pr list` has it, so that one reader does for both. Null if it was cancelled, which by itself breaks nothing. */
const context: Parse<Record<string, unknown> | null> = (value, at) => {
  const one = fields(value, at);
  if (one.__typename !== "CheckRun") return { ...one, startedAt: one.createdAt };
  if (one.conclusion === "CANCELLED") return null;
  const { workflowRun } = fields(one.checkSuite, `${at}.checkSuite`);
  const workflow = workflowRun === null ? null : fields(fields(workflowRun, `${at}.workflowRun`).workflow, `${at}.workflow`);
  return { ...one, workflowName: workflow?.name ?? "" };
};

/** The commits of the default branch itself, not in `told`, that have a failed check. */
export async function readDefaultBranch(run: Gh, repo: string, told: ReadonlySet<string>, now: number): Promise<DefaultBranch | null> {
  const [owner, name] = repo.split("/");
  const at = `${repo}: the answer of gh`;
  const ask = async (query: string, variables: Record<string, string>) => {
    const args = Object.entries({ query, owner, name, ...variables }).flatMap(([key, value]) => ["-f", `${key}=${value}`]);
    const { data } = fields(json(await run(["api", "graphql", ...args]), at), at);
    return fields(fields(data, `${at}.data`).repository, `${at}.repository`);
  };

  const bySha = new Map<string, Listed>();
  let head = "";
  let line: Listed[] = [];
  let cursor: string | null = null;
  for (let page = 0; page < MOST_PAGES && line.length < WATCHED; page++) {
    const { defaultBranchRef } = await ask(HISTORY_QUERY, cursor === null ? {} : { after: cursor });
    // An empty repository.
    if (defaultBranchRef === null) return null;
    const target = fields(fields(defaultBranchRef, at).target, `${at}.target`);
    // The later pages are of the head that the first one had, unless it moved. Then the next look has it.
    head ||= sha(target.oid, `${at}.target.oid`);
    const history = fields(target.history, `${at}.history`);
    for (const one of list(listed)(history.nodes, `${at}.history`)) bySha.set(one.sha, one);
    // By first parents only: a commit that a merge brought in had the checks of its pull request, not of this branch.
    line = [];
    for (let one = bySha.get(head); one !== undefined && line.length < WATCHED; one = bySha.get(one.parent ?? "")) line.push(one);
    const { hasNextPage, endCursor } = fields(history.pageInfo, `${at}.pageInfo`);
    if (hasNextPage !== true) break;
    cursor = text(endCursor, `${at}.endCursor`);
  }

  const broken: BrokenCommit[] = [];
  for (const commit of line.reverse()) {
    if (commit.isGreen || told.has(commit.sha)) continue;
    const found: unknown[] = [];
    let after: string | null = null;
    do {
      const { object } = await ask(CHECKS_QUERY, { oid: commit.sha, ...(after === null ? {} : { after }) });
      const rollup = fields(object, `${at}.object`).statusCheckRollup;
      if (rollup === null) break;
      const page = fields(fields(rollup, at).contexts, `${at}.contexts`);
      found.push(...list(context)(page.nodes, `${at}.contexts`).filter(one => one !== null));
      const { hasNextPage, endCursor } = fields(page.pageInfo, `${at}.pageInfo`);
      after = hasNextPage === true ? text(endCursor, `${at}.endCursor`) : null;
    } while (after !== null);
    const checks = summarize(latestChecks(found, `${at}.contexts`), now);
    if (checks.state === "fail") broken.push({ sha: commit.sha, checks });
  }
  return { head, broken };
}
