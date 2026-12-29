import type { Config, HostWatch, Repo } from "#pr-watch/config";
import { deliverer, remember } from "#pr-watch/deliver";
import type { DeliverDeps, Pending } from "#pr-watch/deliver";
import { baseline, broken, diff } from "#pr-watch/diff";
import { isRateLimit, readDefaultBranch, readPrs, readReset } from "#pr-watch/github";
import type { DefaultBranch, Gh, Pr } from "#pr-watch/github";
import { SILENT_AFTER, silent } from "#pr-watch/heartbeat";
import type { State } from "#pr-watch/state";

/** Stands where a repository would. None can have this name. */
const HOST_WATCH = "host-watch";
/** If GitHub has refused a read and it is not known until when, it is asked nothing for this long. */
const PAUSE_MS = 5 * 60_000;
/** What was refused waits twice as long, and twice as long again each time, but not longer than this. */
const LONGEST_WAIT_MS = 40 * 60_000;

export type Deps = DeliverDeps & {
  gh: Gh;
  /** When the file was last touched, in seconds since 1970, or null if there is none. */
  heartbeat(path: string): Promise<number | null>;
  /** For a person. */
  say(line: string): void;
};

/** The state is changed in place, and saved before anything is logged. */
export function watcher(
  config: Pick<Config, "repos" | "maxWakesPerHour" | "hostWatch">, state: State, deps: Deps, limits: Parameters<typeof deliverer>[3] = {},
) {
  const deliver = deliverer(config, state, deps, limits);
  /** By repository, so that an hour without a network is one line. */
  const troubles = new Map<string, string>();
  /** The heartbeat of host-watch at the last look, and whether it was too old then. */
  let lastBeat: { beat: number | null; wasOld: boolean } | undefined;
  /** Until when GitHub is asked nothing, in ms since 1970. specs/pr-rate-limit.spock has the rules. */
  let pausedUntil = 0;
  /** What was refused since it was last answered: how often, and until when it waits. That is after the pause, so that the others go first. */
  const refused = new Map<string, { times: number; until: number }>();

  function trouble(repo: string, error: unknown): void {
    const message = error instanceof Error ? error.message : "something was thrown that is no error";
    if (troubles.get(repo) !== message) deps.say(`${repo}: ${message}`);
    troubles.set(repo, message);
  }

  const mayRead = (key: string): boolean => deps.now() >= Math.max(pausedUntil, refused.get(key)?.until ?? 0);

  function answered(key: string): void {
    refused.delete(key);
    troubles.delete(key);
  }

  async function failed(key: string, error: unknown): Promise<void> {
    if (!isRateLimit(error)) return trouble(key, error);
    const now = deps.now();
    const reset = await readReset(deps.gh, now);
    if (reset === null) {
      const times = (refused.get(key)?.times ?? 0) + 1;
      refused.set(key, { times, until: now + Math.min(LONGEST_WAIT_MS, PAUSE_MS * 2 ** times) });
    }
    pausedUntil = reset ?? now + PAUSE_MS;
    const next = new Date(Math.max(pausedUntil, refused.get(key)?.until ?? 0)).toISOString();
    trouble(key, new Error(`GitHub's rate limit is reached. This is read again after ${next}, and nothing before ${new Date(pausedUntil).toISOString()}`));
  }

  // Each look adds what is news and has not been told. It is false if there was trouble.

  async function lookAtHostWatch(hostWatch: HostWatch, pending: Pending[]): Promise<boolean> {
    let beat: number | null;
    try {
      beat = await deps.heartbeat(hostWatch.heartbeat);
    } catch (error) {
      trouble(HOST_WATCH, error);
      return false;
    }
    const now = deps.now();
    const wasOld = lastBeat?.beat === beat && lastBeat.wasOld;
    const since = state.missingSince ?? now;
    const isOld = now - (beat === null ? since : beat * 1_000) > SILENT_AFTER;
    lastBeat = { beat, wasOld: isOld };
    const missingSince = beat === null ? since : null;
    // Once it beats again, what was told about its silence does not count any more.
    const silence = beat !== null && !isOld ? null : state.silence;
    if (missingSince !== state.missingSince || silence !== state.silence) {
      state.missingSince = missingSince;
      state.silence = silence;
      await deps.save(state);
    }
    troubles.delete(HOST_WATCH);
    if (!isOld) return true;
    // A file that is removed after it was told to be old is no news.
    const isTold = state.silence !== null && (beat === null || beat === state.silence);
    // Right after the machine slept the file is old, though all is well. So it has to be old at two looks in a row.
    if (wasOld && !isTold) pending.push({ ...silent(beat, since, now), repo: HOST_WATCH, about: "host-watch", silence: beat ?? 0 });
    return true;
  }

  async function lookAtDefaultBranch(name: string, repo: Repo, pending: Pending[]): Promise<boolean> {
    // Opting in again later starts from a new baseline.
    if (!repo.defaultBranch) {
      state.told.delete(name);
      return true;
    }
    const key = `${name} default branch`;
    if (!mayRead(key)) return false;
    const told = state.told.get(name);
    let branch: DefaultBranch | null;
    try {
      branch = await readDefaultBranch(deps.gh, name, new Set(told), deps.now());
    } catch (error) {
      await failed(key, error);
      return false;
    }
    answered(key);
    if (branch === null) return true;
    if (told === undefined) {
      remember(state, name, branch.broken.map(({ sha }) => sha));
      await deps.save(state);
      deps.say(`${name}: baseline of the default branch, failed commits: ${branch.broken.length}, nobody is woken`);
      return true;
    }
    for (const commit of branch.broken) {
      pending.push({ ...broken(name, branch.head, commit), repo: name, about: "branch", headSha: commit.sha });
    }
    return true;
  }

  async function look(name: string, repo: Repo, pending: Pending[]): Promise<boolean> {
    if (!mayRead(name)) return false;
    const now = deps.now();
    const known = state.repos.get(name);
    const wasOpen = [...known?.prs ?? []].filter(([, { state }]) => state === "OPEN").map(([number]) => number);
    let prs: Pr[];
    try {
      const { trustedActors, passWhenRequired } = repo;
      prs = await readPrs(deps.gh, { repo: name, trustedActors, now, passWhenRequired }, wasOpen);
    } catch (error) {
      await failed(name, error);
      return false;
    }
    answered(name);
    const isBlind = lookAtRequired(name, prs);
    if (known === undefined) {
      const open = prs.filter(pr => pr.state === "OPEN");
      state.repos.set(name, { baselinedAt: now, prs: new Map(open.map(pr => [pr.number, baseline(name, pr, now)])) });
      await deps.save(state);
      deps.say(`${name}: baseline of ${open.length} open pull requests, nobody is woken`);
      return !isBlind;
    }
    for (const pr of prs) {
      const last = known.prs.get(pr.number) ?? null;
      if (last === null && pr.createdAt < known.baselinedAt) {
        // It had ended before the baseline. If it is open now, somebody reopened it.
        if (pr.state === "OPEN") known.prs.set(pr.number, baseline(name, pr, now));
        continue;
      }
      const { snapshot, wakes } = diff(name, last, pr, now, repo.mute);
      known.prs.set(pr.number, snapshot);
      pending.push(...wakes.map((wake): Pending => ({ ...wake, repo: name, about: "pull", pr: pr.number })));
    }
    await deps.save(state);
    return !isBlind;
  }

  /** Says once if what a base branch requires cannot be read. True while it cannot. */
  function lookAtRequired(name: string, prs: readonly Pr[]): boolean {
    const key = `${name} required checks`;
    const asked = prs.flatMap(pr => pr.state === "OPEN" && pr.required !== null ? [pr.required] : []);
    const failed = asked.find(one => "unreadable" in one);
    if (failed !== undefined) {
      const why = `cannot read what a base branch requires, so a pass waits until it can, and after 30 minutes that is told: ${failed.unreadable}`;
      trouble(key, new Error(why));
      return true;
    }
    // With nothing to ask about, nothing is known to be better.
    if (asked.length > 0) troubles.delete(key);
    return false;
  }

  return {
    /** Looks at everything once, one project after the other, and sends each of them one message at most. False if there was trouble. */
    async poll(): Promise<boolean> {
      const { hostWatch, repos } = config;
      let isFine = true;
      const watched = [...hostWatch === null ? [] : [hostWatch.projectId], ...[...repos.values()].map(repo => repo.projectId)];
      // Also those that the configuration no longer has, for as long as a message is owed to them.
      for (const projectId of new Set([...watched, ...state.sending.keys()])) {
        const pending: Pending[] = [];
        if (hostWatch?.projectId === projectId) isFine = await lookAtHostWatch(hostWatch, pending) && isFine;
        for (const [name, repo] of repos) {
          if (repo.projectId !== projectId) continue;
          // Trouble with one does not stop the other, nor the message about what could be read.
          isFine = await lookAtDefaultBranch(name, repo, pending) && isFine;
          isFine = await look(name, repo, pending) && isFine;
        }
        const key = `project ${projectId}`;
        if (await deliver(projectId, pending, error => trouble(key, error))) troubles.delete(key);
        else isFine = false;
      }
      return isFine;
    },
  };
}
