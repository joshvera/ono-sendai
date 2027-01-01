// One broken rule each: [source file, expression that occurs once, replacement]. specs/pr-watch.spock, specs/pr-rate-limit.spock,
// specs/pr-retry-after.spock, specs/pr-retry-boundary.spock, specs/pr-bundles.spock and specs/run-watch.spock name them.
// The shipped source is patched as it loads. Nothing on disk changes, and a stale mutation is an error.
import { registerHooks } from "node:module";

const mutations = {
  does_not_wait_for_required: ["diff", "if (required.missing === 0) return pass;", "return pass;"],
  takes_unreadable_for_nothing_required: ["github", "required = { unreadable: error instanceof Error", "required = new Set() ?? { unreadable: error instanceof Error"],
  never_says_what_is_missing: ["diff", "const { missing, total } = required;", "if (checks.isLongOver) return null; const { missing, total } = required;"],
  never_says_it_cannot_read: ["diff", 'if ("unreadable" in required) {', 'if ("unreadable" in required) { if (checks.isLongOver) return null;'],
  tells_a_doubt_as_the_pass: ["diff", 'kind: "checks-unverified", event: named("checks-unverified"), facts', "kind, event, facts"],
  takes_a_limit_for_a_doubt: ["github", "if (isRateLimit(error)) throw error;", ""],
  holds_up_all_for_a_limit: ["watch", "const isCertain = await lookAtRequired(name, prs);", `const isCertain = await lookAtRequired(name, prs);
    if (prs.some(pr => pr.state === "OPEN" && pr.required !== null && "base" in pr.required)) return false;`],
  says_it_once_for_each_head: ["diff", 'event: named("checks-missing"), facts', 'event: "checks-missing", facts'],
  says_it_at_once: ["github", "isLongOver: isOver(PATIENCE_MS),", "isLongOver: true,"],
  misses_a_check_after_a_pass: ["diff", "if (announced.includes(event)) return null;", "if (announced.includes(event) && required === null) return null;"],
  skipped_is_not_enough: ["github", "all.map(check => check.context)", 'all.filter(check => check.verdict === "passed").map(check => check.context)'],
  sends_what_is_muted: ["diff", "wakes: wakes.filter(wake => !mute.has(wake.kind)),", "wakes,"],
  forgets_what_was_muted: ["diff", "snapshot: settle(snapshot, wakes.filter(wake => mute.has(wake.kind))),", "snapshot,"],
  tells_each_failure_while_others_run: ["diff", "!checks.isSettled &&", "!checks.isSettled && checks.running === 0 &&"],
  tells_a_failure_before_the_summary: ["diff", "!checks.isSettled &&", "checks.running > 0 &&"],
  waits_for_a_check_that_never_ends: ["diff", "now - since < PATIENCE_MS &&", ""],
  forgets_since_when_it_waits: ["diff", "? before.untoldSince : undefined", "? undefined : undefined"],
  never_starts_over: ["diff", "isFailure ? { untoldSince: undefined } : {}", "{}"],
  waits_on_while_it_is_closed: ["diff", "facts, { state: pr.state, untoldSince: undefined });", "facts, { state: pr.state });"],
  takes_less_for_quiet: ["github", "const QUIET_MS = 30_000;", "const QUIET_MS = 10_000;"],
  counts_failures_before_the_pass: ["diff", 'announced.findLast(one => one.startsWith("checks-"))?.', 'announced.findLast(one => one.startsWith("checks-fail-"))?.'],
  tells_a_failure_that_was_muted: ["diff", '&& !mute.has("checks-fail")', ""],
  tells_one_failure_of_a_head: ["diff", "announced.includes(result.event) ? null", 'announced.some(one => one === result.event || (result.kind === "checks-fail" && one.startsWith("checks-fail-"))) ? null'],
  tells_two_failures_of_a_head: ["diff", "announced.includes(result.event) ? null", 'announced.includes(result.event) || (result.kind === "checks-fail" && announced.filter(one => one.startsWith("checks-fail-")).length >= 2) ? null'],
  revives_what_was_merged: ["diff", 'if (last?.state === "MERGED") return { snapshot: last, wakes: [] };', ""],

  asks_the_others_at_once: ["watch", "for (const one of APIS) pausedUntil[one] = Math.max(pausedUntil[one], now + PAUSE_MS);", ""],
  stops_only_one_api: ["watch", "for (const one of APIS) pausedUntil[one] = Math.max(pausedUntil[one], now + PAUSE_MS);", "pausedUntil[api] = now + PAUSE_MS;"],
  asks_before_the_hour_ends: ["watch", "const { retry, reset } = await readLimits(deps.gh, api, deps.now, error);", "const retry = null, reset = null;"],
  ignores_the_hint: ["watch", "if (retry !== null) {", "if (false) {"],
  cuts_rest_short: ["watch", "const until = Math.max(retry, reset ?? 0);", "const until = retry;"],
  goes_quiet: ["watch", "return trouble(key, new Error(`GitHub Retry-After:", "return; trouble(key, new Error(`GitHub Retry-After:"],
  accepts_zero: ["github", "return until > now && Number.isFinite(new Date(until).getTime()) ? until : null;", "return Number.isFinite(new Date(until).getTime()) ? until : null;"],
  accepts_probe_zero: ["github", "return { retry: probe instanceof Limited ? retryAt(probe.retryAfter, clock()) : null, reset: null };", 'return { retry: probe instanceof Limited ? (probe.retryAfter === "0" ? clock() : retryAt(probe.retryAfter, clock())) : null, reset: null };'],
  misses_the_probe: ["github", "if (retry !== null || reset !== null) return { retry, reset };", "return { retry, reset };"],
  reports_a_zero_pause: ["watch", "return trouble(key, new Error(`GitHub's ${calls} calls of this hour are used up. What needs them is not read before ${iso(reset)}`));", "return trouble(key, new Error(`GitHub Retry-After: PR and default branch reads paused until ${iso(now)}. ${calls} calls are used up until ${iso(reset)}.`));"],
  reports_stray_rest_pause: ["watch", 'const longer = until > retry ? ` ${calls} calls are used up until ${iso(until)}.` : "";', 'const longer = until >= retry ? ` ${calls} calls are used up until ${iso(until)}.` : "";'],
  stops_both_for_one_hour: ["watch", "pausedUntil[api] = reset;", "for (const one of APIS) pausedUntil[one] = reset;"],
  cuts_the_other_hour_short: ["watch", "Math.max(pausedUntil[one], now + PAUSE_MS)", "now + PAUSE_MS"],
  asks_for_the_wrong_hour: ["github", "fields(resources[api], api);", "fields(Object.values(resources).find(one => one.remaining === 0), api);"],
  trusts_its_own_clock: ["github", "end > now ? end : end + MOST_AHEAD_MS;", "end;"],
  always_waits_as_long: ["watch", "PAUSE_MS * 2 ** times", "PAUSE_MS * 2"],
  starts_over_with_any_answer: ["watch", "refused.delete(key);", "for (const one of refused.values()) one.times = 0;"],
  waits_no_longer_than_the_others: ["watch", "PAUSE_MS * 2 ** times", "PAUSE_MS"],
  keeps_to_one_order: ["watch", "reads.sort((a, b) => refusedAt(a.keys) - refusedAt(b.keys));", ""],
  waits_longer_and_longer: ["watch", "Math.min(LONGEST_WAIT_MS, PAUSE_MS * 2 ** times)", "PAUSE_MS * 2 ** times"],
  takes_any_error_for_a_limit: ["github", "error instanceof Error && RATE_LIMIT.test(error.message);", "error instanceof Error;"],
  knows_one_name_of_the_limit: ["github", String.raw`|\babuse detection mechanism\b|\bHTTP 429\b`, ""],

  writes_it_down_afterwards: ["deliver", `      // Before it is sent. Otherwise a crash right after that would leave no trace of it.
      await deps.save(state);`, ""],
  takes_a_new_id_each_time: ["deliver", "let message = owed;", "let message = owed === undefined ? undefined : { ...owed, requestId: newRequestId() };"],
  takes_a_doubt_for_a_yes: ["deliver", `if (takeBack !== null && isCertain) {
        takeBack();`, "{"],
  takes_a_doubt_for_a_refusal: ["deliver", "error instanceof Refused && !error.isInDoubt", "true"],
  keeps_what_was_refused: ["deliver", "takeBack !== null && isCertain", "false"],
  forgets_what_is_refused_later: ["deliver", `if (takeBack !== null && isCertain) {
        takeBack();`, `if (isCertain) {
        takeBack?.();`],
  tells_the_news_first: ["deliver", "const owed = state.sending.get(projectId);", "const owed = pending.length > 0 ? undefined : state.sending.get(projectId);"],
  waits_for_news_to_send_it: ["deliver", "if (owed === undefined && pending.length === 0) return true;", "if (pending.length === 0) return true;"],
  forgets_what_had_no_room: ["deliver", "takeBack = settleIn(state, told);", "takeBack = settleIn(state, pending);"],
  passes_go_first: ["bundle", "rank(a) - rank(b)", "rank(b) - rank(a)"],
  counts_every_notice: ["deliver", "[...recent, deps.now()]", "[...recent, ...message.notices.map(() => deps.now())]"],

  follows_a_rerun: ["runs", `const path = \`/attempts/\${about.attempt}\`;
  const { at, answer } = await askFor(gh, about, path);
  integer(about.attempt, about.attempt)(answer.run_attempt, \`\${at}.run_attempt\`);`, `const path = \`/attempts/\${await latestAttempt(gh, about)}\`;
  const { at, answer } = await askFor(gh, about, path);`],
  names_the_prompt_after_the_news: ["runs", "const requestId = `run-watch:${id}`;", "const requestId = `run-watch:${id}:${news.event}`;"],
  overlooks_a_cancel: ["runs", "if (!await requests.has(id)) return true;", ""],
  forgets_before_it_is_taken: ["runs", 'let result: Receipt | "gone";', 'let result: Receipt | "gone"; await requests.remove(id);'],
  gives_up_without_a_word: ["runs", "if (missed >= patience)", "if (missed < 0)"],
  counts_every_miss: ["runs", "misses.delete(request.id);", ""],
  forgets_the_count: ["runs", "(await requests.looks())?.misses", "(readsSoFar === 0 ? null : await requests.looks())?.misses"],
  keeps_what_nobody_can_take: ["runs", "error instanceof Refused && error.isFinal", "error instanceof Refused && error.code === null"],
  tells_a_failed_job_to_all: ["runs", 'asking.filter(({ until }) => until === "failure")', "asking"],
  uses_up_the_reserve: ["runs", "left < RESERVE", "left < 0"],
  asks_about_what_has_happened: ["ask", "if (news !== null) return { attempt, facts: news.facts };", ""],
  asks_for_an_agent_that_is_gone: ["ask", "if (!await ono.isLive(wish.agentId))", "if (false)"],
};

export function breakRule(name) {
  if (!Object.hasOwn(mutations, name)) throw new Error(`unknown mutation ${name}`);
  const [file, before, after] = mutations[name];
  registerHooks({
    load(url, context, nextLoad) {
      const loaded = nextLoad(url, context);
      if (!url.endsWith(`/pr-watch/src/${file}.ts`)) return loaded;
      const source = String(loaded.source);
      if (source.split(before).length !== 2) throw new Error(`stale mutation ${name}`);
      return { ...loaded, source: source.replace(before, () => after) };
    },
  });
}
