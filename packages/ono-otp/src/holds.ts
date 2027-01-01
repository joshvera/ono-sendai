import type { ActiveHold, AttemptState, HostReport, Session, State } from "./contract";

export type Named = { session: string; attempt?: string; state?: AttemptState; hold?: string };

/**
 * The parts of a clear are matched apart: one can be stale while the other still holds. An attempt that
 * has changed its state since is another matter as well.
 */
export const names = (clear: Named, { key, state }: ActiveHold) => clear.session === key.session
  && ("hold" in key ? clear.hold === key.hold
    : clear.attempt === key.attempt && (clear.state === undefined || clear.state === state));

/** Whether a clear is about what a tab shows. Of an older attempt it is not, even if it names the same hold. */
export function isAbout(clear: Named, holds: readonly ActiveHold[]): boolean {
  const attempt = holds.find(({ state, key }) => state !== "held" && key.session === clear.session);
  return clear.attempt !== undefined && attempt !== undefined ? names(clear, attempt) : holds.some(hold => names(clear, hold));
}

// Apply after restoring the session directory. Ignore incoming holds for
// unknown sessions because their ownership cannot be verified. The snapshot
// only replaces stored entries known to belong to the reporting host.
export function replaceHostHolds(
  state: { sessions: ReadonlyMap<string, Pick<Session, "host">>; uncleared: State["uncleared"] },
  report: Extract<HostReport, { type: "tab_holds" }>,
): State["uncleared"] {
  const belongsToHost = (hold: State["uncleared"][number]) =>
    state.sessions.get(hold.key.session)?.host === report.host;
  return [
    ...state.uncleared.filter(hold => !belongsToHost(hold)),
    ...report.holds.filter(belongsToHost),
  ];
}
