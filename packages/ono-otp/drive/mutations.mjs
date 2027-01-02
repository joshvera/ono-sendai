// One broken rule each: [source file, expression that occurs once, replacement]. A file of another package has its path in packages/.
// Names follow the controls in specs/ where the design model has the same rule.
import { registerHooks } from "node:module";
import { inboxMutations } from "./inbox-mutations.mjs";

export const mutations = {
  ...inboxMutations,
  // RFD 0018 §4. Break one check at a time, including each path that removes a role.
  token_is_the_viewer: ["role-changes", 'caller === "viewer"', 'caller === "viewer" || caller === "mcp"'],
  viewer_cannot_assign: ["role-changes", "if (mayOrchestrate(draft, project, actor)) return undefined;", 'if (draft.caller !== "viewer" && mayOrchestrate(draft, project, actor)) return undefined;'],
  orchestrator_cannot_assign: ["role-changes", "if (mayOrchestrate(draft, project, actor)) return undefined;", 'if (draft.caller === "viewer") return undefined;'],
  holder_cannot_resign: ["role-changes", "to === null && holderOf", "false && holderOf"],
  holder_can_transfer: ["role-changes", "to === null && holderOf", "holderOf"],
  suspended_has_a_vote: ["role-changes", "holderOf(before, project, role)", "storedIn(before.projects.get(project)).held.get(role)"],
  suspended_is_unprotected: ["role-changes", "if (session !== undefined && session !== id)", "if ((held.has(role) && holderOf(draft.before, project.id, role) !== id) || (session !== undefined && session !== id))"],
  last_is_unprotected: ["role-changes", "[...held, ...last]", "[...held]"],
  anybody_can_promote: ["projects", "checkChange(draft, projectId, ORCHESTRATOR, id)", "undefined"],
  anybody_can_bind: ["projects", "checkChange(draft, projectId, role, targetId)", "undefined"],
  anybody_can_move: ["projects", "checkRemoval(draft, source, id)", "undefined"],
  first_failure_restores_roles: ["host", 'if (other.command.name === "agents_delete" && workerOfCommand(other) === worker) {\n            settleDeletes(draft, worker);\n            return undefined;\n          }', ""],
  anybody_can_delete: ["agents", "checkRemoval(draft, project, agentId)", "undefined"],
  anybody_can_archive: ["projects", "checkRemoval(draft, old)", "undefined"],
  anybody_can_drop_a_role: ["projects", "checkChange(draft, old.id, role, null)", "undefined"],
  // mailbox.spock
  settled_when_busy: ["host", 'const pending = busy(draft, key, state === "typing");', "taken(draft, key, null); const pending = undefined;"],
  old_orchestrator_settles: ["wakes", "recipient(draft.next, unit.mail.target) === session && unit.events.every", "unit.events.every"],
  blocked_is_not_reported: ["events", "if (heard) {", 'if (heard && heard.kind !== "blocked") {'],
  blocked_arrives_after_the_outcome: ["events", "if (event.sequence !== expected)", "if (false)"],
  orchestrator_supervises_itself: ["mailbox", "&& recipient(state, target) === source.worker", "&& false"],
  promotion_keeps_own_mail: ["roles", "dropOwnMail(draft);", ""],
  resent_event_is_not_recognized: ["events", "if (draft.next.seenEvents.has(event.id))", "if (false)"],
  closing_mid_turn_is_silent: ["signals", '!event.stranded && event.reason !== "crashed"', 'event.reason !== "crashed"'],
  ended_overtakes_failed: ["events", "if (heard) {", 'if (event.type === "ended") end(draft, worker, event);\n  if (heard) {'],
  coalescing_drops_an_outcome: ["mailbox", 'source.type !== "signal" || source.kind !== "blocked" || source.worker !== worker', 'source.type !== "signal" || source.worker !== worker'],
  vacant_project_drops_signals: ["mailbox", "const { source } = queued;", "const { source } = queued; if (recipient(draft.next, target) === null) return false;"],
  ended_orchestrator_keeps_role: ["roles", "if (found && roles.length > 0) {", "if (false) {"],
  delete_vacates_the_role: ["agents", "if (project && storedFor(project, ORCHESTRATOR) === agentId) {", "if (false) {"],
  reopening_revives_an_ended_session: ["events", "if (!session.ended) apply", "apply"],
  // delivery.spock
  attempt_id_is_reused: ["mailbox", 'attempt: draft.id("attempt")', "attempt: mail.message"],
  retry_is_a_new_attempt: ["mailbox", "let pending = draft.next.inFlight.find(", "let pending = [].find("],
  settling_frees_the_tab: ["host", "gate(draft, key.session, gateOpen);", "gate(draft, key.session, true);"],
  any_clear_is_sent: ["host", "if (!first) return { code: \"stale_clear\", key: asked };\n  const key: Clear = second ? { ...first, ...second } : first;", "const key = asked;"],
  any_clear_frees_the_tab: ["holds", ": clear.attempt === key.attempt && (clear.state === undefined || clear.state === state)", ": true"],
  unconfirmed_is_sent_again: ["mailbox", "draft.next.unresolved = [...draft.next.unresolved, pending];", "place(draft, pending.mail); return;"],
  handover_leaves_unresolved_behind: ["roles", "releaseMisdirected(draft);\n  dropOwnMail(draft);", "dropOwnMail(draft);"],
  settle_is_not_repeated: ["host", "for (const settle of draft.next.pendingSettles)", "for (const settle of [])"],
  read_message_comes_back: ["mailbox", 'action === "read" || !mail', "!mail"],
  late_prompt_is_ignored: ["mailbox", "takenLate(draft, key, turn);\n    return;", "return;"],
  late_prompt_counts_after_a_handover: ["mailbox", "if (!mail || addressee(draft.next, mail.target) !== key.session) return;", "if (!mail) return;"],
  overtaken_attempt_stays_with_a_person: ["mailbox", 'if (asked && !sameKey(asked.key, key)) draft.settle(asked.key, "release");', ""],
  late_prompt_is_not_confirmed: ["mailbox", "  confirm(draft, key);\n  const events", "  if (draft.next.inFlight.some(other => sameKey(other.key, key))) confirm(draft, key);\n  const events"],
  seen_is_not_sent: ["mailbox", "text: mail.text, ...seen", "text: mail.text"],
  closed_gate_is_taken_for_our_text: ["host", "&& !clearing && !isTold", "&& !clearing"],
  failed_clear_goes_on: ["host", "filter(other => !sameClear(other, key));", "filter(() => true);"],
  failed_clear_is_not_shown: ["host", "new Map(draft.next.failedClears).set(key.session, key.attempt)", "draft.next.failedClears"],
  refusal_never_ends: ["host", ": without(draft.next.refusals, id);", ": draft.next.refusals;"],
  // cancel.spock
  unlinked_submission_settles_on_the_next_turn_ended: ["outcomes", "turn !== null && item.turn !== turn", "turn !== null && item.turn !== null && item.turn !== turn"],
  a_replaced_turn_takes_the_new_turns_outcome: ["outcomes", "item.outcome !== null) continue;\n    if (turn !== null && item.turn !== turn) continue;", 'item.outcome !== null && item.outcome !== "unknown") continue;\n    if (turn !== null && item.turn !== turn && item.outcome !== "unknown") continue;'],
  a_link_after_the_end_is_ignored: ["outcomes", "state.endedTurns.get(key.session)?.get(turn) ?? null", "null"],
  cancel_stops_whatever_runs: ["agents", "return stop(draft, submission.key.session, submission.turn);", "return stop(draft, submission.key.session, draft.next.sessions.get(submission.key.session).activeTurn ?? submission.turn);"],
  cancel_without_a_link_guesses: ["agents", 'if (submission.status !== "delivered" || submission.turn === null) return undefined;', 'if (submission.status !== "delivered") return undefined;\n  submission.turn ??= draft.next.sessions.get(agentId).activeTurn;'],
  escape_is_pressed_twice: ["host", "if (old && (old.result === null || !mayStop(old.result))) return;", ""],
  refused_stop_is_final: ["host", 'result === null || result === "blocked" || result === "unavailable"', "result === null"],
  finished_turn_is_stopped: ["events", "draft.next.stops = turnIsOver(draft.next, worker, event.turn, draft.now);", ""],
  attempt_in_progress_is_cancelled: ["agents", "if (!mail || draft.next.inFlight.some(({ key }) => key.message === mail.message))", "if (!mail)"],
  // holds.spock
  reconnect_keeps_old_holds: ["holds", "...state.uncleared.filter(hold => !belongsToHost(hold))", "...state.uncleared"],
  snapshot_replaces_every_host: ["holds", "...state.uncleared.filter(hold => !belongsToHost(hold)),", ""],
  snapshot_claims_another_host: ["holds", "...report.holds.filter(belongsToHost)", "...report.holds"],
  setting_is_not_shown: ["host", "      } else {\n        show(draft,", "      } else {\n        if (input.state !== \"held\") show(draft,"],
  lifting_is_not_shown: ["host", 'if (input.state === "freed") {', 'if (input.state === "freed") {\n        return undefined;'],
  any_clear_lifts_the_hold: ["holds", '"hold" in key ? clear.hold === key.hold', '"hold" in key ? true'],
  hold_hides_the_attempt: ["host", '|| (other.state === "held") !== (hold.state === "held")', ""],
  ended_session_keeps_its_hold: ["tabs", "next.uncleared = next.uncleared.filter(({ key }) => isOther(key));", ""],
  // blocks.spock
  blocks_are_replaced_by_worker: ["mailbox", "if (record === undefined || source.record === record)", "if (true)"],
  second_block_waits_beside_the_first: ["events", 'case "blocked":\n      replaceBlocks(draft, worker, event.record);', 'case "blocked":'],
  unblocked_mail_stays: ["events", 'case "unblocked":\n      replaceBlocks(draft, worker, event.record);', 'case "unblocked":'],
  turn_end_leaves_the_main_block: ["events", "replaceBlocks(draft, worker, null);", ""],
  turn_end_clears_every_block: ["events", "blocks: without(session.blocks, null),", "blocks: new Map(),"],
  ended_session_leaves_blocks: ["events", "replaceBlocks(draft, worker, undefined);", ""],
  first_give_up_asks_a_person: ["wakes", "if (mine.some(id => tried.has(id)))", "if (true)"],
  told_again_with_what_is_new: ["wakes", "=> events.some(id => tried.has(id));", "=> false;"],
  released_signals_stay_told: ["wakes", "again: other.again.filter(id => !events.includes(id))", "again: other.again"],
  // specs/wake-batching.spock
  workers_are_told_one_by_one: ["compose", "of entries.slice(0, WORKERS))", "of entries.slice(0, 1))"],
  completions_crowd_out_a_failure: ["compose", ".sort((a, b) => a.rank - b.rank)", ""],
  being_counted_is_being_told: ["compose", "events: shown.flatMap(entry => entry.items.flatMap(({ events }) => events)),", "events: items.flatMap(({ events }) => events),"],
  an_answer_settles_one_worker: ["wakes", "const named = new Set(events);\n  strike", "const named = new Set(events.slice(0, 1));\n  strike"],
  a_retry_has_a_new_text: ["mailbox", "if (!open) return wakes", "return wakes"],
  news_joins_an_open_wake: ["wakes", "if (last.source.lines.some(({ eventId }) => named.has(eventId))) return false;", ""],
  a_given_up_wake_is_forgotten: ["wakes", "else draft.settle(key, \"release\");", "else {\n    draft.settle(key, \"release\");\n    strike(draft, ({ events }) => events.some(id => mine.includes(id)));\n  }"],
  a_lost_hook_wakes_without_end: ["wakes", "if (mine.some(id => tried.has(id)))", "if (false)"],
  a_moved_role_holds_up_the_rest: ["wakes", "recipient(draft.next, unit.mail.target) === session && unit.events.every", "waiting(draft.next, events).every(({ reader }) => reader === session) && unit.events.every"],
  a_wake_is_forgotten_with_its_reader: ["mailbox", "if (pending && isWake(pending)) {", "if (pending && isWake(pending) && isCurrent(draft.next, pending)) {"],
  a_late_wake_is_ignored: ["wakes", "?? state.past.find(isFor(key))?.events;", ";"],
  a_returning_holder_is_told_again: ["wakes", "for (const { session, events } of next.past.filter(({ taken }) => taken)) settle(draft, session, events);", ""],
  a_deleted_worker_has_completed: ["wakes", "=> !isMoot(state, unit) && ", "=> "],
  deleting_hides_a_failure: ["wakes", "return plainTurn !== null && (", "return ("],
  a_failed_delete_loses_a_completion: ["wakes", "&& next.sessions.get(unit.worker)?.ended !== null ", ""],
  deleting_empties_an_open_wake: ["wakes", "?.ended !== null && !unit.events.some(id => typed.has(id)));", "?.ended !== null);"],
  every_failure_wakes: ["runs", "(isLate || repeats > 0)", "false"],
  repeats_are_dropped: ["wakes", ": fold(last, source.lines, source.run);", ": fold(last, source.lines, source.run) && last;"],
  a_clean_turn_changes_nothing: ["runs", "if (runs.has(worker)) draft.next.runs = without(runs, worker);", ""],
  a_requested_failure_is_held: ["runs", "last?.outcome === outcome && !mayBePrompted", "last?.outcome === outcome"],
  a_refused_prompt_ends_a_run: ["mailbox", "if (!stillTyping) settleDoubt(draft, key.attempt);", ""],
  a_doubt_that_never_ends: ["runs", "if ([...doubts.values()].some(isOver)) {", "if (false) {"],
  a_window_opens_before_it_is_told: ["runs", "if (!window || !(isLate || repeats > 0)) return false;\n  const { told = UNEXPLAINED } = window;", "if (!(isLate || repeats > 0)) return false;\n  const { told = UNEXPLAINED } = window ?? {};"],
  a_successor_is_not_told: ["runs", "JSON.stringify([reader, worker, run])", "JSON.stringify([worker, run])"],
  a_window_outlasts_its_run: ["runs", "JSON.stringify([reader, worker, run])", "JSON.stringify([reader, worker])"],
  held_failures_wait_for_other_news: ["runs", "if ([...windows.values()].some(({ until }) => until <= draft.now)) {", "if (false) {"],
  every_completion_wakes: ["wakes", "|| isYoung(unit, draft.now);", ";"],
  a_question_gathers: ["wakes", "=> plainTurn === null ? null :", "=> plainTurn === null && mail.source.kind !== \"completed\" ? null :"],
  trouble_gathers: ["wakes", "=> plainTurn === null ? null :", "=> plainTurn === null && mail.source.kind === \"completed\" ? null :"],
  each_completion_begins_the_window_anew: ["wakes", "const combined = source.kind === \"completed\" ? join(last, source.lines) :", "const combined = source.kind === \"completed\" ? join({ ...last, createdAt: mail.createdAt }, source.lines) :"],
  an_idle_reader_has_no_alarm: ["wakes", "if (times.length) draft.wakeAt = Math.min(...times);", ""],
  a_busy_reader_is_rung_for_ever: ["alarm", "    ...stuck.deadlines(state),\n", "    ...stuck.deadlines(state),\n    ...state.mailbox.filter(({ source }) => source.type === \"signal\" && source.kind === \"completed\" && source.lines?.some(line => line.plainTurn !== null)).map(({ createdAt }) => createdAt + 60_000),\n"],
  what_no_wake_tells_rings_for_ever: ["wakes", "tellable(draft.next, session, mails).filter(unit => isYoung(unit, draft.now))", "mails.flatMap(unitsOf).filter(unit => dueAt(unit) !== null)"],
  a_held_failure_hides_a_young_completion: ["wakes", "const ends = tellable(draft.next, session, mails).filter(", "const ends = (mails.flatMap(unitsOf).every(unit => isYoung(unit, draft.now)) ? tellable(draft.next, session, mails) : []).filter("],
  the_last_reader_sets_the_alarm: ["wakes", "const times = [draft.wakeAt, ...ends].filter(at => at !== null);\n  if (times.length) draft.wakeAt = Math.min(...times);", "const times = ends.filter(at => at !== null);\n  if (times.length) draft.wakeAt = Math.max(draft.wakeAt ?? 0, Math.min(...times));"],
  an_early_alarm_is_the_last: ["alarm", "draft.wakeAt].filter(", "woken ? null : draft.wakeAt].filter("],
  a_young_completion_crowds_out_a_question: ["compose", ".sort((a, b) => a.rank - b.rank)", ".sort((a, b) => {\n    const place = ({ rank, items }: Entry) => rank === HELD && items.every(({ kind }) => kind === \"completed\") ? RANK.completed : rank;\n    return place(a) - place(b);\n  })"],
  young_completions_stay_behind: ["wakes", "    signals.push({ ...unit, isHeld: waits,", "    if (isYoung(unit, draft.now)) continue;\n    signals.push({ ...unit, isHeld: waits,"],
  due_completions_stay_behind: ["wakes", "const items = withPrompts(draft, session, signals,", "const items = withPrompts(draft, session, signals.every(({ kind }) => kind === \"completed\") ? signals : signals.filter(({ plainTurn, isHeld }) => plainTurn === null || isHeld),"],
  completions_wait_for_other_news: ["wakes", "mail.createdAt + GATHER;", "Infinity;"],
  // placement.spock
  refiling_moves_the_tab: ["projects", "const watchers =", "draft.session(id, { placement: project?.placement ?? { group: project?.name } });\n    const watchers ="],
  project_default_is_ignored: ["agents", "asked ?? project?.placement ??", "asked ??"],
  project_default_overrides_request: ["agents", "asked ?? project?.placement ??", "project?.placement ?? asked ??"],
  // role-timer.spock
  silence_is_told_again_and_again: ["silence", "if (toldSilence === since || ", "if ("],
  a_busy_worker_counts_as_silent: ["silence", "if (written > lastSign(session.silence)) draft", "if (false) draft"],
  a_loop_is_never_reported: ["silence", "Math.min(lastSign(session.silence) + limit, since + Math.max(limit, LONGEST))", "lastSign(session.silence) + limit"],
  a_late_report_counts_from_its_arrival: ["silence", "draft.now - quietSeconds * 1000", "draft.now"],
  activity_counts_as_an_event: ["silence", "{ ...session.silence, written }", "{ ...session.silence, since: written }"],
  a_write_repeats_the_notice: ["silence", "draft.session(id, { silence: { ...session.silence, written } });", "begin(draft, id);"],
  a_handover_loses_the_follow_up: ["roles", "if (old !== null) {", "if (old !== null) {\n    draft.next.timers = new Map([...draft.next.timers].filter(([, timer]) => timer.projectId !== project));"],
  an_offline_worker_counts_as_silent: ["silence", "state.hosts.get(session.host)?.online !== true || ", ""],
  a_reconnect_does_not_wait_for_the_log: ["silence", "notBefore: draft.now + LOG_WAIT", "notBefore: draft.now"],
  a_reconnect_starts_the_clock_anew: ["silence", "{ ...silence, notBefore", "{ since: draft.now, notBefore"],
  a_gap_starts_the_clock_anew: ["events", 'case "resting":', 'case "gap":\n    case "resting":'],
  an_old_silence_stays: ["silence", 'source.kind === "silent" && source.worker === worker', "false"],
  a_silence_that_nobody_got_counts_as_told: ["silence", " || recipient(state, target) === worker) return null", ") return null"],
  a_new_supervisor_is_not_told: ["roles", "...(old?.toldSilence !== undefined && { toldSilence: old.toldSilence })", "toldSilence: draft.next.sessions.get(worker)?.silence?.since"],
  a_failed_delete_hides_the_silence: ["host", "{ archived: false });\n        tell(draft, worker);\n        silence.renew(draft, worker);", "{ archived: false });"],
  one_reader_with_two_supervisions: ["silence", "mine.includes(supervision)", "mine[0] === supervision"],
  the_role_counts_as_told_with_its_new_supervision: ["roles", "toldSilence: _told, ...options", "...options"],
  a_dropped_silence_counts_as_told: ["roles", "[id, isUntold ? rest : supervision]", "[id, supervision]"],
  a_dropped_silence_was_only_the_roles: ["roles", "(named !== null && sameTarget(supervision.target, named))", "false"],
  an_open_gate_does_not_end_the_silence: ["host", "if (open) silence.over(draft, session);", ""],
  a_refused_silence_is_sent_again: ["wakes", "next.inFlight.filter(pending => !isWake(pending) || hasLeft(next, pending.mail.source.events))", "next.inFlight"],
  a_refused_timer_is_sent_after_archiving: ["timers", "source.projectId === project) forget(draft, message);", "source.projectId === project) {\n      draft.next.mailbox = draft.next.mailbox.filter(mail => mail.message !== message);\n    }"],
  firing_takes_two_commits: ["timers", "draft.next.timers = without(draft.next.timers, timer.id);", ""],
  any_alarm_fires_every_timer: ["timers", ".filter(({ dueAt }) => dueAt <= draft.now)", ""],
  a_timer_goes_with_its_orchestrator: ["roles", "releaseMisdirected(draft);\n  dropOwnMail(draft);", "releaseMisdirected(draft);\n  dropOwnMail(draft);\n  draft.next.timers = new Map();"],
  a_vacant_role_loses_the_timer: ["timers", "    place(draft, {", '    if (draft.next.projects.get(timer.projectId)?.orchestrator !== "vacant") place(draft, {'],
  cancel_forgets_the_mailbox: ["timers", "else forget(draft, id);", ""],
  cancel_takes_back_what_is_typed: ["timers", 'timer.state !== "unconfirmed" && ', ""],
  setting_again_adds_a_timer: ["timers", "const replaced = withdraw(draft, projectId, name);", "const replaced = false;"],
  an_archived_project_goes_on: ["timers", "new Map([...draft.next.timers].filter(([, { projectId }]) => projectId !== project));", "draft.next.timers;"],
  a_fired_alarm_asks_for_no_other: ["alarm", "const isNews = woken || ", "const isNews = "],
  // stuck-prompt.spock
  a_busy_worker_has_stuck_prompts: ["stuck", "  if (isInTurn(worker)) return null;\n", ""],
  a_turn_hides_an_undecided_prompt: ["stuck", 'if (isUndecided) return "unconfirmed";', 'if (isUndecided && !isInTurn(worker)) return "unconfirmed";'],
  a_stale_turn_hides_a_dead_host: ["stuck", "?.online !== true) return", "?.online !== true && !isInTurn(worker)) return"],
  a_deleted_worker_has_stuck_prompts: ["stuck", "  if (worker.archived) return null;\n", ""],
  a_new_cause_does_not_wait: ["stuck", "notBefore: isNew ? now + WAIT : old?.notBefore ?? now", "notBefore: now"],
  a_reconnect_does_not_wait_for_the_tabs: ["host", "  stuck.reconnect(draft, host.id);\n", ""],
  each_cause_has_a_clock_of_its_own: ["stuck", "(old.cause === null) === (cause === null)", "old.cause === cause"],
  nobody_looks_again: ["stuck", "if (cause === null) return since + LIMIT;", "if (cause === null) return null;"],
  a_look_does_not_count: ["stuck", "{ ...entry, since: draft.now }", "entry"],
  an_alert_that_was_read_stays_due: ["stuck", "told: [...entry.told, cause]", "told: entry.told"],
  one_cause_is_enough: ["stuck", "return told.includes(cause) || ", "return told.length > 0 || "],
  an_old_alert_stays: ["stuck", "return !entry || entry.cause !== source.cause || ", "return !entry || "],
  a_withdrawn_alert_counts_as_told: ["stuck", "told: entry.told.filter(other => other !== cause)", "told: entry.told"],
  a_dropped_alert_counts_as_told: ["roles", "  stuck.untell(draft, project, session);\n", ""],
  a_worker_asks_for_its_own_alert: ["stuck", "\n  && recipient(state, { orchestratorOf: entry.project }) !== entry.worker;", ";"],
  an_archived_project_has_stuck_prompts: ["stuck", "?.archived === false", "?.archived !== undefined"],
  // waiting-prompts.spock
  a_prompt_waits_behind_its_own_turn: ["waiting", " || refused === true);", " || true);"],
  a_refusal_outlasts_the_next_try: ["mailbox", "const { atRestIn: old, refused: _refused, ...rest } = pending;", "const { atRestIn: old, ...rest } = pending;"],
  a_refused_prompt_does_not_wait: ["waiting", " || refused === true);", ");"],
  a_reconnect_does_not_hold_up_a_notice: ["host", "  waiting.reconnect(draft, host.id);\n", ""],
  an_offline_host_counts_as_busy: ["waiting", "\n  && state.hosts.get(worker.host)?.online === true", ""],
  a_notice_comes_again_and_again: ["waiting", "if (reader === session && events.has(event))", "if (false)"],
  each_prompt_has_a_notice_of_its_own: ["waiting", "if (isSayable(worker) && isBehind", "if (mail.createdAt + LIMIT <= now && isSayable(worker) && isBehind"],
  a_silence_does_not_name_them: ["waiting", 'item.kind === "silent" ? next.sessions.get(item.worker) : undefined', "undefined"],
  a_silence_is_followed_by_a_second_notice: ["waiting", "events: [...item.events, ...eventsOf(item.worker)]", "events: item.events"],
  a_young_prompt_is_told_alone: ["waiting", " || !entries.some(({ mail }) => mail.createdAt + LIMIT <= at)", ""],
  a_notice_is_sent_between_two_turns: ["waiting", "if (isSayable(worker) && isBehind(next, worker, mail.message))", "if (isSayable(worker))"],
  a_refused_notice_is_sent_as_it_was: ["mailbox", "  else if (isWake(now) && now.mail.source.waits) wakes.writeAnew(draft, now);\n", ""],
  a_late_answer_does_not_count: ["wakes", "  remember(draft, { ...key, events: mail.source.events, again: before?.again ?? [], taken: before?.taken ?? false });\n", ""],
  a_notice_waits_for_a_signal: ["mailbox", "    ...unread(draft.next).map(({ reader }) => reader),\n", ""],
  nobody_asks_for_an_alarm: ["alarm", "    ...waiting.deadlines(state, now),\n", ""],
  what_is_due_asks_for_an_alarm: ["waiting", "\n  .filter(at => at > now);", ";"],
  a_former_holder_reads_for_the_role: ["waiting", "if (reader === session && events.has(event))", "if (events.has(event))"],
  a_decision_forgets_what_was_told: ["waiting", "const messages = new Set(open(next).map(({ message }) => message));", "const messages = new Set(next.mailbox.map(({ message }) => message));"],
  an_undecided_prompt_is_not_read_of: ["waiting", "promptsIn([...mailbox, ...unresolved.map(({ mail }) => mail)]);", "promptsIn(mailbox);"],
  an_undecided_prompt_waits: ["waiting", "\n  && !isUndecided(state, message)", ""],
  // failure-causes.spock
  a_cause_joins_a_typed_text: ["causes", "  if (namedIn(draft.next).has(eventId)) return [];\n", ""],
  a_told_failure_stays_unexplained: ["causes", "  store(draft, worker, {", "  if (false) store(draft, worker, {"],
  a_second_cause_counts: ["causes", "  forget(draft, worker.id);\n", ""],
  a_cause_goes_to_a_later_failure: ["causes", "if (unexplained?.turn !== event.turn) return;", "if (!unexplained) return;"],
  a_question_outlasts_the_next_turn: ["events", 'if (event.type === "working" || event.type === "turn_ended"', 'if (event.type === "turn_ended"'],
  a_late_cause_is_never_held: ["causes", ", isLate: true }", " }"],
  a_new_cause_is_held: ["runs", "return causes.every(({ type }) => told.includes(type));", "return true;"],
  an_unknown_cause_is_news: ["runs", "return causes.every(", "return causes.length > 0 && causes.every("],
  other_is_told_late: ["signals", 'if (cause.type === "other") return null;', 'if (cause.type === "other") return "with an error";'],
  only_the_last_cause_is_remembered: ["runs", "told: [...new Set([...before, ...kinds])]", "told: kinds"],
  another_time_is_news: ["runs", "causes.every(({ type }) => told.includes(type))", 'causes.every(cause => cause.type !== "usage_limit" && told.includes(cause.type))'],
  the_first_reset_time_stays: ["runs", "if (!known || until(cause) > until(known))", "if (!known)"],
  a_cause_in_the_middle_is_lost: ["wakes", "joined([...source.run.causes ?? [], ...run.causes ?? []])", "run.causes ?? []"],
};

Object.assign(mutations, {
  // drive/restart.spock
  restore_takes_a_held_role: ["restart", "const back = givesBack(project, id, successor.id);", "const back = [ORCHESTRATOR];"],
  an_open_session_is_restored: ["restart", "if (!old.ended) return", "if (false) return"],
  restored_orchestrator_supervises_itself: ["restart", "unsupervise(draft, ({ worker, target }) => worker === successor.id && sameTarget(target, role));", ""],
  a_refused_role_is_told_as_restored: ["restart", "return { successor: successor?.id ?? null, role, error", 'return { successor: successor?.id ?? null, role: "new", error'],
  an_undecided_prompt_is_overlooked: ["restart", "state.unresolved.some(({ key }) => key.session === id)", "false"],
  restore_forgets_the_role: ["restart", "promote(draft, project.id, successor.id);", ""],
  a_session_without_the_role_is_restartable: ["restart", '    : role !== "same" ? "It does not hold the orchestrator or a custom worker role of its project."\n', ""],
});

Object.assign(mutations, {
  // drive/resting.spock
  one_that_goes_on_stays_ready: ["events", 'case "continued":\n      draft.session(worker, { ready: false });', 'case "continued":'],
  going_on_starts_no_clock: ["events", 'case "continued":\n      draft.session(worker, { ready: false });\n      silence.begin(draft, worker);', 'case "continued":\n      draft.session(worker, { ready: false });'],
  a_reported_rest_counts_as_work: ["events", 'case "resting":\n      silence.renew(draft, worker);', 'case "resting":\n      if (session.silence !== null || !draft.next.refusals.has(worker)) silence.begin(draft, worker);'],
  a_failed_delete_counts_as_work: ["host", "draft.session(worker, { archived: false });\n        tell(draft, worker);\n        silence.renew(draft, worker);", "draft.session(worker, { archived: false });\n        silence.begin(draft, worker);"],
  going_on_is_a_signal: ["signals", '    case "continued":\n', '    case "continued": return { kind: "completed", detail: "stopped" };\n'],
  a_cancel_at_rest_waits_for_an_answer: ["queries", 'isUnanswered && rests(state, stop) ? "unavailable" : ', ""],
  a_late_interrupt_stops_nothing: ["host", "if (turn !== undefined && ", "if (false && "],
  a_late_interrupt_stops_whatever_runs: ["host", 'state === "working" ? pending.atRestIn : undefined', 'state === "working" ? draft.next.sessions.get(key.session)?.activeTurn ?? undefined : undefined'],
  a_late_interrupt_stops_the_last_orchestrator: ["host", " && isCurrent(draft.next, pending);", ";"],
  a_repeated_attempt_forgets_the_rest: ["mailbox", " || old === turn", ""],
  an_interrupt_stops_a_turn_at_rest: ["agents", "session.activeTurn !== null && !session.ready", "session.activeTurn !== null"],
});

Object.assign(mutations, {
  // one-copy.spock
  a_turn_is_sent_twice: ["mailbox", "=> !asked && !(refused", "=> !(refused"],
  only_the_first_copy_is_alone: ["mailbox", 'mail.delivery === "turn" ? { ...rest, asked: true }', 'mail.delivery === "turn" && rest.typingSince === undefined ? { ...rest, asked: true }'],
  busy_typing_is_no_answer: ["mailbox", "refused: _refused, asked: _asked, ...rest } = pending;", "refused: _refused, ...rest } = pending;"],
  a_question_outlasts_the_connection: ["host", "  forgetAsked(draft, host.id);\n", ""],
  only_a_ready_waits_for_the_turn: ["mailbox", "for (const session of held) draft.session", "for (const session of held) if (draft.retries.has(session)) draft.session"],
  only_a_confirmation_waits_for_the_turn: ["mailbox", "for (const session of held) draft.session", "for (const session of held) if (!draft.retries.has(session)) draft.session"],
  a_refused_prompt_is_sent_before_the_answer: ["mailbox", " && !(refused && held.has(key.session))", ""],
  a_confirmation_opens_nothing: ["host", 'gate(draft, input.key.session, input.gateOpen);\n      return undefined;\n    case "turn_linked"', 'return undefined;\n    case "turn_linked"'],
});

Object.assign(mutations, {
  // role-instructions.spock
  a_handover_leaves_the_text: ["roles", "    tell(draft, old);\n", '    draft.assign(old, { role: "worker" });\n'],
  a_promotion_brings_no_text: ["roles", "  tell(draft, session);\n  if (old !== null) {", '  draft.assign(session, { role: "orchestrator" });\n  if (old !== null) {'],
  a_move_brings_no_text: ["projects", "draft.assign(id, assignmentFor(project, []));", 'draft.assign(id, { ...assignmentFor(project, []), instructions: project?.instructions ?? "" });'],
  a_wake_brings_no_text: ["agents", "{ ...assignmentFor(project, []), revision: 0 }", '{ ...assignmentFor(project, []), instructions: project?.instructions ?? "", revision: 0 }'],
  every_edit_is_told_to_all: ["roles", "!isToldAlready(assignment, next)", "true"],
  an_edit_takes_everybody_for_a_worker: ["projects", "if (assignment.projectId === projectId) tell(draft, id);", "if (assignment.projectId === projectId) draft.assign(id, assignmentFor(patched, []));"],
  everybody_gets_both_texts: ["assignment", '(role === "orchestrator" ? orchestratorInstructions : workerInstructions) ?? ""', '[orchestratorInstructions, workerInstructions].filter(Boolean).join(" ")'],
  a_step_sends_every_assignment: ["draft", 'this.effects.findIndex(sent => sent.type === "assign" && sent.session === id)', "-1"],
  a_moved_orchestrator_keeps_its_role: ["projects", "draft.assign(id, assignmentFor(project, []));", "draft.assign(id, assignmentFor(project, project && old !== null && holderOf(draft.next, old, ORCHESTRATOR) === id ? [ORCHESTRATOR] : []));"],
  a_connection_brings_no_assignment: ["host", 'draft.effects.push({ type: "assign", session: id, assignment });', ""],
  // custom-worker-roles.spock
  custom_transfer_forgets_old_holder: ["projects", "    tell(draft, stored);\n", "    if (targetId === null) tell(draft, stored);\n"],
  custom_promote_takes_role: ["roles", "given(found, [ORCHESTRATOR], session)", "given(stripped(found, session), [ORCHESTRATOR], session)"],
  custom_only_one_role_told: ["assignment", "inOrder(roles).filter(role => role !== ORCHESTRATOR)", "inOrder(roles).filter(role => role !== ORCHESTRATOR).slice(0, 1)"],
  custom_move_keeps_role: ["projects", "      strip(draft, old, id);\n", ""],
  custom_delete_bound_allowed: ["projects", "      if (holder !== null) {\n        const why", "      if (false) {\n        const why"],
  custom_expected_ignored: ["projects", 'if (expectedSession !== undefined && current !== expectedSession) {', 'if (false && expectedSession !== undefined && current !== expectedSession) {'],
  custom_erase_keeps_binding: ["host", "if (project) setProject(draft, stripped(project, session));", ""],
  custom_restart_drops_role: ["restart", "if (back.length === 0) return undefined;", "if (!back.includes(ORCHESTRATOR)) return undefined;"],
  custom_self_reassign_emits: ["projects", "if (current === targetId) return undefined;", "if (current === targetId) {\n      draft.assign(targetId, {});\n      return undefined;\n    }"],
  // queued-reason.spock
  a_delivered_prompt_still_waits: ["queued", 'if (state.submissions.get(message)?.status !== "queued") return null;', ""],
  a_vacant_role_is_not_said: ["queued", 'if (!session) return { reason: "vacant" };', 'if (!session) return { reason: "nothing_known" };'],
  an_offline_host_is_not_said: ["queued", 'if (state.hosts.get(session.host)?.online !== true) return { reason: "host_offline" };', ""],
  a_refused_attempt_is_on_its_way: ["queued", "key.session === session.id && refused !== true", "key.session === session.id"],
  an_attempt_in_another_tab_is_on_its_way: ["queued", "key.session === session.id && refused !== true", "refused !== true"],
  a_turn_is_not_said: ["queued", "if (behind) return", "if (false) return"],
  an_attempt_in_another_tab_hides_the_turn: ["waiting", " || key.session !== worker.id", ""],
  an_unconfirmed_delivery_is_not_said: ["queued", "state.unresolved.some(({ key }) => key.session === session.id)", "false"],
  an_unconfirmed_delivery_into_another_tab_is_said: ["queued", "state.unresolved.some(({ key }) => key.session === session.id)", "state.unresolved.length > 0"],
  an_unanswered_decision_is_not_said: ["queued", "state.pendingSettles.some(key => key.session === session.id)", "false"],
  a_decision_about_another_tab_is_said: ["queued", "state.pendingSettles.some(key => key.session === session.id)", "state.pendingSettles.length > 0"],
  a_hold_is_not_said: ["queued", "if (hold) return", "if (false) return"],
  a_hold_of_another_tab_is_said: ["queued", "state.uncleared.find(({ key }) => key.session === session.id)", "state.uncleared[0]"],
  a_composer_is_not_said: ["queued", 'if (state.refusals.has(session.id)) return { reason: "composer" };', ""],
  a_composer_of_another_tab_is_said: ["queued", "state.refusals.has(session.id)", "state.refusals.size > 0"],
  a_new_tab_is_not_said: ["queued", 'if (tabStatus(session) === "starting") return { reason: "starting" };', ""],
});

Object.assign(mutations, {
  // custom-worker-roles.spock, `role_holder`: who holds a role
  ended_custom_holder_stays: ["holders", "    held: drop(held, (_role, holder) => holder === session),\n    last: new Map([...last, ...", "    held: drop(held, (role, holder) => holder === session && role === ORCHESTRATOR),\n    last: new Map([...last, ..."],
  last_holder_is_the_current_one: ["holders", "  const holder = project ? storedFor(project, role) : null;\n", "  const holder = project ? storedFor(project, role) : null;\n  if (project && holder === null) return storedIn(project).last.get(role) ?? null;\n"],
  restart_goes_by_what_it_was: ["restart", "const back = givesBack(project, id, successor.id);", 'const back = old.assignment.role === "orchestrator" ? [ORCHESTRATOR] : givesBack(project, id, successor.id).filter(role => role !== ORCHESTRATOR);'],
  a_restart_gives_one_role_back: ["restart", "const back = givesBack(project, id, successor.id);", "const back = givesBack(project, id, successor.id).slice(0, 1);"],
  a_restart_gives_more_than_fits: ["restart", "  whatFits(project, rolesStoredFor(project, successor), rolesLastOf(project, old));", "  rolesLastOf(project, old);"],
  // Those that have to go by what is stored, and ask who holds the role
  end_asks_who_holds_it: ["roles", "const roles = rolesStoredFor(found, id);", "const roles = rolesOf(draft.before, draft.before.sessions.get(id) ?? draft.next.sessions.get(id));"],
  move_asks_who_holds_it: ["projects", "      strip(draft, old, id);\n", "      if (storedIn(draft.next.projects.get(old)).last.size || [...storedIn(draft.next.projects.get(old)).held.keys()].some(role => holderOf(draft.before, old, role) === id)) strip(draft, old, id);\n"],
  removal_asks_who_holds_it: ["projects", "    next = cleared(project, role);\n    if (stored", "    if (stored !== null && current === null) return undefined;\n    next = cleared(project, role);\n    if (stored"],
  role_deletion_asks_who_holds_it: ["projects", "const holder = storedFor(project, role);", "const holder = holderOf(state, project.id, role);"],
  session_deletion_asks_who_holds_it: ["agents", "if (project && storedFor(project, ORCHESTRATOR) === agentId) {", "if (project && holderOf(draft.next, project.id, ORCHESTRATOR) === agentId) {"],
  erase_leaves_the_last_holder: ["host", "if (project) setProject(draft, stripped(project, session));", ""],
  a_failed_open_loses_the_roles: ["host", "setProject(draft, givenBack(project, roles, before.id));", "return;"],
  a_failed_open_gives_one_back: ["host", "givenBack(project, roles, before.id)", "givenBack(project, roles.slice(0, 1), before.id)"],
  move_takes_only_one_role: ["holders", "  return withRoles(project, { held: drop(held, isIts), last: drop(last, isIts) });", "  const first = [...held].findLast(([, holder]) => holder === session)?.[0];\n  return withRoles(project, { held: drop(held, role => role === first), last: drop(last, isIts) });"],
  a_given_role_keeps_its_last_holder: ["holders", "last: drop(last, role => names.includes(role)),", "last,"],
  a_deleted_role_keeps_its_last_holder: ["projects", "next = cleared(next, role);", ""],
  // What suspends a role, and who is told of it
  an_archived_project_has_holders: ["holders", '  if (project.archived) return "the project is archived";\n', ""],
  a_closing_session_holds_roles: ["holders", "session && !session.ended && session.archived ?", "false ?"],
  archiving_tells_nobody: ["projects", "if (assignment.projectId === projectId) tell(draft, id);", "if (assignment.projectId === projectId && patched.archived === old.archived) tell(draft, id);"],
  deleting_tells_nobody: ["agents", "  tell(draft, agentId);\n", ""],
  a_failed_deletion_tells_nobody: ["host", "        tell(draft, worker);\n", ""],
  a_new_holder_alone_is_told: ["projects", "    tell(draft, stored);\n", ""],
  an_orchestrator_is_told_no_other_role: ["assignment", "inOrder(roles).filter(role => role !== ORCHESTRATOR)", "inOrder(roles).filter(role => !roles.includes(ORCHESTRATOR))"],
  // Who answers by what is stored, and has to ask
  mail_goes_by_what_is_stored: ["draft", 'if ("orchestratorOf" in target) return holderOf(state, target.orchestratorOf, ORCHESTRATOR);', 'if ("orchestratorOf" in target) return storedFor(state.projects.get(target.orchestratorOf), ORCHESTRATOR);'],
  a_prompt_goes_by_what_is_stored: ["agents", "holderOf(draft.next, project, ORCHESTRATOR) === agentId", "storedFor(draft.next.projects.get(project), ORCHESTRATOR) === agentId"],
  projects_get_shows_what_is_stored: ["queries", "project: shown(state, found)", "project: found"],
  // How long it is
  a_role_is_given_without_room: ["projects", ": checkRoom(project, role, targetId));", ": undefined);"],
  a_lead_is_given_without_room: ["projects", "?? checkRoom(project, ORCHESTRATOR, id, lead) ?? checkFormer(project);", "?? checkFormer(project);"],
  a_text_grows_over_a_holder: ["projects", "if (roles.length < 2 || fitsFor(project, roles)) continue;", "continue;"],
  // The upgrade
  an_ended_holder_is_not_moved: ["upgrade", "  for (const [role, id] of held) if (hasEnded(id)) lastNow.set(role, id);\n", ""],
  a_stale_last_holder_is_kept: ["upgrade", "isDefined(project, role) && hasEnded(id)", "true"],
  an_upgrade_tells_nobody: ["upgrade", "const sessions = each(state.sessions, session => toldAnew(settled, session));", "const sessions = state.sessions;"],
  an_upgrade_keeps_more_than_fits: ["upgrade", "whatFits(project, [], roles).map(", "roles.map("],
});

Object.assign(mutations, {
  // custom-worker-roles.spock, `role_texts`: whether all that a session is told fits
  texts_beside_another_role_are_not_checked: ["projects", ": checkRoom(project, role, targetId));", ": undefined);"],
  the_leads_text_is_not_checked_beside_another: ["projects", "?? checkRoom(project, ORCHESTRATOR, id, lead) ?? checkFormer(project);", "?? checkFormer(project);"],
  the_former_orchestrator_is_not_checked: ["projects", "?? checkRoom(project, ORCHESTRATOR, id, lead) ?? checkFormer(project);", "?? checkRoom(project, ORCHESTRATOR, id, lead);"],
  a_longer_text_is_not_checked: ["projects", "if (roles.length < 2 || fitsFor(project, roles)) continue;", "continue;"],
  a_longer_text_overlooks_the_suspended: ["projects", "if (roles.length < 2 || fitsFor(project, roles)) continue;", "if (suspension(project, state.sessions.get(session)) !== null || roles.length < 2 || fitsFor(project, roles)) continue;"],
  a_restart_gives_all_of_three: ["restart", "  whatFits(project, rolesStoredFor(project, successor), rolesLastOf(project, old));", "  rolesLastOf(project, old);"],
  an_upgrade_leaves_what_is_too_long: ["upgrade", "whatFits(project, [], roles).map(", "roles.map("],
  an_upgrade_leaves_a_stranger: ["upgrade", "if (isMember(session) && session?.ended === null && isDefined(project, role)) wanted", "if (session?.ended === null && isDefined(project, role)) wanted"],
  an_upgrade_leaves_the_ended_alone: ["upgrade", "  for (const [role, id] of held) if (hasEnded(id)) lastNow.set(role, id);\n", ""],
});

Object.assign(mutations, {
  // drive/reports.spock
  a_report_goes_to_the_open_turn: ["events", "report: { turn: event.turn,", "report: { turn: session.activeTurn ?? event.turn,"],
  the_next_turn_clears_the_report: ["events", "draft.session(worker, { ready: false, activeTurn: id, activeSince: sequence });", "draft.session(worker, { ready: false, activeTurn: id, activeSince: sequence, report: undefined });"],
  the_first_report_stays: ["events", "report: { turn: event.turn, state: event.state, summary: event.summary, at: draft.now }", "report: session.report ?? { turn: event.turn, state: event.state, summary: event.summary, at: draft.now }"],
  a_bad_report_is_malformed: ["ono-worker/src/protocol", 'return { type: "unblocked", record: "ono-worker/reported" };', "throw new Malformed(`${at} must be a report`);"],
  a_list_shows_reports: ["ono-mcp/src/agents", "page.items.map(wireAgent)", "page.items.map(session => ({ ...wireAgent(session), ...(session.report && { report: wireReport(session.report) }) }))"],
  a_bad_report_is_kept: ["ono-worker/src/protocol", "UNSAFE.test(line) || ", ""],
  an_ended_session_forgets_its_report: ["events", 'case "ended":\n      replaceBlocks(draft, worker, undefined);', 'case "ended":\n      draft.session(worker, { report: undefined });\n      replaceBlocks(draft, worker, undefined);'],
  a_woken_agent_has_the_old_report: ["agents", "placement, resumedFrom: agentId, requested }, project,", "placement, resumedFrom: agentId, requested, report: old.report }, project,"],
  a_report_is_a_sign_of_life: ["events", "report: { turn: event.turn, state: event.state, summary: event.summary, at: draft.now } });", "report: { turn: event.turn, state: event.state, summary: event.summary, at: draft.now } });\n    silence.begin(draft, worker);"],
  a_report_counts_as_a_turn: ["events", '|| type === "continued";', '|| type === "continued" || type === "reported";'],
  a_report_wakes_the_supervisor: ["events", "at: draft.now } });", 'at: draft.now } });\n    signal(draft, session, { kind: "completed", detail: event.summary, eventId: id, record: null, plainTurn: null, run: null, counts: false });'],
});

Object.assign(mutations, {
  // specs/report-status.spock
  a_detail_has_the_report: ["roles", "lines: [{ eventId, detail, plainTurn, ...(report && { report }) }]", "lines: [{ eventId, detail: report ? `${detail}; worker says ${report.state}: ${JSON.stringify(report.summary)}` : detail, plainTurn }]"],
  a_wake_reads_the_report_anew: ["wakes", "return mails.flatMap(unitsOf).filter(", "return mails.flatMap(unitsOf).map(unit => unit.report ? { ...unit, report: state.sessions.get(unit.worker)?.report ?? unit.report } : unit).filter("],
  trouble_is_a_plain_completion: ["events", "&& !event.asked && !isTrouble(report);", "&& !event.asked;"],
  done_is_no_plain_completion: ["events", "&& !isTrouble(report);", "&& !report;"],
  a_quiet_turn_hides_trouble: ["events", "const heard = plain && origin?.quiet ?", "const heard = origin?.quiet && event.type === \"turn_ended\" && event.outcome === \"completed\" && event.subagents === 0 && !event.asked ?"],
  a_supervision_mutes_trouble: ["roles", "(isTrouble(heard.report) || (on ?? [kind]).includes(kind))", "(on ?? [kind]).includes(kind)"],
  done_passes_every_supervision: ["roles", "(isTrouble(heard.report) || (on", "(heard.report !== undefined || (on"],
  a_report_is_told_with_its_subagents: ["signals", 'const isTold = event.type === "resting" ||', 'const isTold = event.type === "resting" || event.type === "subagents_ended" ||'],
  a_report_is_told_with_a_failure: ["signals", '(event.type === "turn_ended" && event.outcome === "completed");\n  return isTold', 'event.type === "turn_ended";\n  return isTold'],
  a_report_is_told_with_a_crash: ["signals", "  return isTold && report?.turn === event.turn ?", "  return report && (event.type === \"ended\" || (isTold && report.turn === event.turn)) ?"],
  a_rest_is_told_without_its_report: ["signals", 'const isTold = event.type === "resting" || ', "const isTold = "],
  a_later_turn_is_told_with_the_report: ["signals", "isTold && report?.turn === event.turn ?", "isTold && report ?"],
  trouble_is_told_as_a_failure: ["events", "signal(draft, session, { ...heard,", "signal(draft, session, { ...heard, ...(isTrouble(report) && { kind: \"failed\" }),"],
  a_report_can_open_a_block: ["signals", '.replaceAll("<", "\\\\u003c")', ""],
  reports_take_the_room_of_signals: ["compose", "chosen => render(chosen, all, isAgain).length <= ROOM", "chosen => render(chosen, all, isAgain, new Set(chosen.flatMap(({ items: own }) => own))).length <= ROOM"],
  reports_go_beyond_the_room: ["compose", "if (fits(next)) told = next;", "told = next;"],
  a_missing_report_is_not_mentioned: ["compose", "text: missing ?", "text: false ?"],
  missing_reports_are_always_mentioned: ["compose", "text: missing ?", "text: true ?"],
  good_news_goes_before_trouble: ["compose", "[...all.filter(isUrgent), ...all.filter(item => !isUrgent(item))]", "[...all.filter(item => !isUrgent(item)), ...all.filter(isUrgent)]"],
  later_reports_go_first: ["compose", "[...all.filter(isUrgent), ...all.filter(item => !isUrgent(item))]", "[...all.filter(isUrgent).reverse(), ...all.filter(item => !isUrgent(item)).reverse()]"],
  trouble_has_the_place_of_a_failure: ["compose", "const rankOf = ({ kind, isHeld }: Item) => isHeld ?", "const rankOf = ({ kind, isHeld, report }: Item) => isTrouble(report) ? RANK.failed : isHeld ?"],
  trouble_waits_with_young_completions: ["wakes", "const isYoung = (unit: Unit, now: number) =>", "const isYoung = (unit: Unit, now: number) => (unit.report !== undefined && unit.report.state !== \"done\" && unit.mail.createdAt + GATHER > now) ||"],
});

Object.assign(mutations, {
  // specs/role-change-otp.spock (part 1: deletes)
  shipped: [
    [
      "host",
      '        // A successful archive also keeps the session suspended until its end, and archived until no other delete is open.\n        if (target.ended && command.args.mode === "erase") {\n          erase(draft, worker);\n        } else {\n          draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(request, { ...pending, confirmed: true });\n        }\n        settleDeletes(draft, worker);',
      '        // A successful archive also keeps the session suspended until its end.\n        if (!target.ended) {\n          draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(request, { ...pending, confirmed: true });\n        } else if (command.args.mode === "erase") erase(draft, worker);',
    ],
    [
      "host",
      "  if (!deletes.some(({ confirmed }) => !confirmed) || deletes.some(({ confirmed }) => confirmed)) return;",
      "  return;",
    ],
    [
      "host",
      'export function eraseEnded(draft: Draft, session: string): void {\n  const erases = deletesOf(draft, session).some(({ confirmed, command }) => confirmed && command.args.mode === "erase");\n  if (erases) erase(draft, session);\n  settleDeletes(draft, session);\n}',
      'export function eraseEnded(draft: Draft, session: string): void {\n  for (const pending of draft.next.pendingHostCommands.values()) {\n    if (workerOfCommand(pending) !== session || pending.command.name !== "agents_delete") continue;\n    if (pending.confirmed) {\n      draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, pending.request);\n      if (pending.command.args.mode === "erase") erase(draft, session);\n    }\n  }\n}',
    ],
    [
      "agents",
      '  if (session.ended) {\n    if (mode === "erase") {\n      erase(draft, agentId);\n      settleDeletes(draft, agentId);\n    } else archiveEnded(draft, session, request);\n    return undefined;\n  }',
      '  if (session.ended) {\n    if (mode === "erase") erase(draft, agentId);\n    else draft.session(agentId, { archived: true });\n    return undefined;\n  }',
    ],
  ],
  forgets_at_end: [
    "host",
    "  if (erases) erase(draft, session);\n  settleDeletes(draft, session);",
    "  if (erases) erase(draft, session);\n  for (const pending of deletesOf(draft, session)) if (pending.confirmed) draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, pending.request);",
  ],
  forgets_after_end: [
    "host",
    "        } else {\n          draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(request, { ...pending, confirmed: true });\n        }",
    "        } else if (!target.ended) {\n          draft.next.pendingHostCommands = new Map(draft.next.pendingHostCommands).set(request, { ...pending, confirmed: true });\n        }",
  ],
  forgets_by_hand: [
    "host",
    "  if (!deletes.some(({ confirmed }) => !confirmed) || deletes.some(({ confirmed }) => confirmed)) return;",
    "  return;",
  ],
  second_answer_counts: [
    "host",
    "if (!pending || pending.confirmed || pending.session !== session) return undefined;",
    'if (!pending || (pending.confirmed && result.type === "ok") || pending.session !== session) return undefined;',
  ],
  first_failure_restores: [
    "host",
    'if (other.command.name === "agents_delete" && workerOfCommand(other) === worker) {',
    'if (other.command.name === "agents_delete" && workerOfCommand(other) === worker && other.confirmed) {',
  ],
  never_restores: [
    "host",
    "        draft.session(worker, { archived: false });",
    "        void worker;",
  ],
  never_restores_ended: [
    "host",
    "        draft.session(worker, { archived: false });",
    "        if (!draft.next.sessions.get(worker)?.ended) draft.session(worker, { archived: false });",
  ],
  erases_unconfirmed: [
    "host",
    'confirmed && command.args.mode === "erase"',
    'command.args.mode === "erase"',
  ],
  archive_erases: [
    "host",
    'confirmed && command.args.mode === "erase"',
    "confirmed",
  ],
  loses_erase: [
    "host",
    'if (target.ended && command.args.mode === "erase") {',
    'if (false && target.ended && command.args.mode === "erase") {',
  ],
  archive_strips_last: [
    "host",
    "  draft.session(session.id, { archived: true });",
    '  draft.session(session.id, { archived: true });\n  const p = draft.next.projects.get(session.assignment.projectId ?? "");\n  if (p) setProject(draft, stripped(p, session.id));',
  ],
  certain_lingers: [
    "host",
    "    if (pending.confirmed) draft.next.pendingHostCommands = without(draft.next.pendingHostCommands, pending.request);",
    "    void pending;",
  ],
  // specs/role-change-otp.spock (part 2: account)
  account_holder_can_transfer: ["role-changes", "to === null && holderOf", "holderOf"],
  suspended_has_say: [
    "role-changes",
    "holderOf(before, project, ORCHESTRATOR)",
    "(project !== null && before.projects.has(project) ? storedIn(before.projects.get(project)!).held.get(ORCHESTRATOR) : null)",
  ],
  restoring_has_say: [
    "projects",
    "const denied = checkChange(draft, old.id, role, null);",
    "const denied = checkChange({ ...draft, before: { ...draft.before, projects: new Map(draft.before.projects).set(old.id, patched) } }, old.id, role, null);",
  ],
  account_anybody_can_drop_a_role: ["projects", "checkChange(draft, old.id, role, null)", "undefined"],
  anybody_can_adopt_an_orchestrator: ["adoption", "if (orchestrator) {", "if (orchestrator && known) {"],
  anybody_can_retry_an_adoption: ["adoption", "if (orchestrator) {", "if (orchestrator && !known) {"],
  anybody_can_create_with_a_holder: [
    "projects",
    "const denied = checkRemoval(draft, source, id);",
    "const denied = projectId !== null && !draft.before.projects.has(projectId) ? undefined : checkRemoval(draft, source, id);",
  ],
  anybody_can_erase_a_last_holder: ["agents", 'if (project && (!session.ended || mode === "erase")) {', "if (project && !session.ended) {"],
  account_last_is_unprotected: ["role-changes", "[...held, ...last]", "[...held]"],
  old_tab_speaks: [
    "role-changes",
    "workerOf(before, caller.tab)",
    "(before.sessions.get(caller.tab) ?? [...before.sessions.values()].find(({ tabs }) => tabs?.includes(caller.tab)))",
  ],
  other_host_speaks: ["role-changes", "actor && actor.host === caller.host && !actor.ended", "actor && !actor.ended"],
  holder_cannot_leave: ["role-changes", "to === null && holderOf", "false && holderOf"],
  ended_archive_needs_say: ["agents", 'if (project && (!session.ended || mode === "erase")) {', "if (project) {"],
  // Refusal with mutated state: allowed entries in a mixed batch leak into `draft.before` even though `refile` returns `forbidden` (`verdict = Torn`).
  partial_batch: [
    "projects",
    `  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const needs = needsTab(session);
    if (needs) return needs;
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    if (old !== null) {
      const source = draft.before.projects.get(old);
      if (!source) return notFound("project", old);
      const denied = checkRemoval(draft, source, id);
      if (denied) return denied;
    }
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    draft.assign(id, assignmentFor(project, []));
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      strip(draft, old, id);
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;`,
    `  let refused: Refusal;
  let moved = false;
  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const needs = needsTab(session);
    if (needs) return needs;
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    if (old !== null) {
      const source = draft.before.projects.get(old);
      if (!source) return notFound("project", old);
      const denied = checkRemoval(draft, source, id);
      if (denied) { refused ??= denied; continue; }
    }
    moved = true;
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    draft.assign(id, assignmentFor(project, []));
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      strip(draft, old, id);
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  if (refused) {
    if (moved) {
      for (const [sid, s] of draft.next.sessions) (draft.before.sessions as Map<string, typeof s>).set(sid, s);
      for (const [pid, p] of draft.next.projects) (draft.before.projects as Map<string, typeof p>).set(pid, p);
    }
    return refused;
  }
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;`,
  ],
  // Accepted subset: skips denied entries in a mixed batch and commits the allowed subset with `Accepted` (`verdict = Wronged`, not `Torn`).
  partial_batch_accepted: [
    "projects",
    `  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const needs = needsTab(session);
    if (needs) return needs;
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    if (old !== null) {
      const source = draft.before.projects.get(old);
      if (!source) return notFound("project", old);
      const denied = checkRemoval(draft, source, id);
      if (denied) return denied;
    }
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    draft.assign(id, assignmentFor(project, []));
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      strip(draft, old, id);
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;`,
    `  let refused: Refusal;
  let moved = false;
  for (const id of sessions) {
    const session = draft.next.sessions.get(id);
    if (!session) return notFound("session", id);
    const needs = needsTab(session);
    if (needs) return needs;
    const old = session.assignment.projectId;
    if (old === projectId) continue;
    if (old !== null) {
      const source = draft.before.projects.get(old);
      if (!source) return notFound("project", old);
      const denied = checkRemoval(draft, source, id);
      if (denied) { refused ??= denied; continue; }
    }
    moved = true;
    const watchers = [...draft.next.supervisions.values()].filter(({ worker }) => worker === id);
    draft.assign(id, assignmentFor(project, []));
    if (old !== null) {
      const role = { orchestratorOf: old };
      unsupervise(draft, ({ worker, target }) => worker === id && sameTarget(target, role));
      strip(draft, old, id);
    }
    const explicit = watchers.length > 0 && watchers.every(({ target }) => "session" in target);
    if (projectId !== null && !session.ended && !explicit) superviseByRole(draft, id, projectId);
  }
  if (refused && !moved) return refused;
  releaseMisdirected(draft);
  draft.next.revision += 1;
  return undefined;`,
  ],
  any_target: [
    [
      "projects",
      'if (session.assignment.projectId !== projectId) return { code: "not_a_member" };',
      'if (false && session.assignment.projectId !== projectId) return { code: "not_a_member" };',
    ],
    [
      "projects",
      'if (member !== projectId && member !== null) return { code: "session_in_other_project" };',
      'if (false && member !== projectId && member !== null) return { code: "session_in_other_project" };',
    ],
  ],
  deletes_the_lead: [
    "agents",
    "if (project && storedFor(project, ORCHESTRATOR) === agentId) {",
    "if (false && project && storedFor(project, ORCHESTRATOR) === agentId) {",
  ],
});

export function breakRule(name) {
  const mutation = mutations[name];
  if (!mutation) throw new Error(`unknown mutation ${name}`);
  if (Array.isArray(mutation[0])) {
    for (const entry of mutation) patch(name, entry);
  } else {
    patch(name, mutation);
  }
}

/** The spec's wakes have room for one worker or two, and a mailbox of eight would take too many steps to fill. */
export const limitWorkers = room => patch("room", ["compose", "const WORKERS = 8;", `const WORKERS = ${room};`]);

/** For waiting.mjs: no prompt is stuck, so nothing else speaks of prompts or asks for an alarm. */
export const quietStuck = () => patch("no alerts", ["stuck", "if (since === null) return null;", "return null;"]);

/** Patch the shipped source as it loads. Nothing on disk changes, and a stale mutation is an error. */
export function patch(name, [file, before, after]) {
  registerHooks({
    load(url, context, nextLoad) {
      const loaded = nextLoad(url, context);
      if (!url.endsWith(file.includes("/") ? `/packages/${file}.ts` : `/ono-otp/src/${file}.ts`)) return loaded;
      const source = String(loaded.source);
      if (source.split(before).length !== 2) throw new Error(`stale mutation ${name}`);
      return { ...loaded, source: source.replace(before, () => after) };
    },
  });
}
