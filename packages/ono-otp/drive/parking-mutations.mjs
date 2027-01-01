const checksOwner = "if (args.sessionId !== undefined && conversationOwner(draft.next, resumed?.id ?? args.sessionId))";

export const parkingRules = {
  the_clock_runs_before_the_result_is_read: ["parking", "if (parkAt !== undefined)", "if (!draft.next.refusals.has(id) && parkAt !== undefined)"],
  the_clock_runs_while_the_host_is_away: ["parking", "if (parkAt !== undefined)", "if (draft.online(id) && parkAt !== undefined)"],
  the_clock_runs_while_the_setting_is_off: ["parking", "if (parkAt !== undefined)", "if (draft.next.projects.get(session.assignment.projectId)?.parkWhenDone && parkAt !== undefined)"],
  only_alarms_and_answers_look: ["parking", "if (busy.has(host)) continue;", "if (busy.has(host) || draft.next.refusals !== draft.before.refusals || draft.next.hosts !== draft.before.hosts || draft.next.projects !== draft.before.projects) continue;"],
  all_close_at_once: ["parking", "if (busy.has(host)) continue;", ""],
  the_first_worker_skips_the_queue: ["parking", "parkAt < (due.get(host)?.parkAt ?? Infinity)", "!due.has(host)"],
  an_alarm_spins: ["parking", "&& parkAt > now", ""],
  a_refusal_keeps_its_place: ["parking", ", parkAt: draft.now + RETRY", ""],
  a_refusal_is_final: ["parking", "draft.now + RETRY", "Infinity"],
  a_refused_tab_is_asked_about_at_once: ["parking", "draft.now + RETRY", "draft.now + DELAY"],

  // When a turn with trouble counts, its wake has to count as a plain completion too.
  a_worker_that_says_nothing_is_closed: ["parking", 'report?.state === "done" && report.turn === done.turn', '(!report || (report.state === "done" && report.turn === done.turn))'],
  a_worker_in_trouble_is_closed: ["parking", 'report?.state === "done" && report.turn === done.turn', 'report?.turn === done.turn'],
  an_earlier_done_counts_for_a_later_turn: ["parking", "&& report.turn === done.turn", ""],
  an_open_question_is_closed: ["events", "&& !event.asked\n      ? { turn: event.turn, prompted, read: false,", "? { turn: event.turn, prompted, read: event.asked,"],
  a_failed_turn_is_closed: ["events", 'event.outcome === "completed" && event.subagents === 0 && !event.asked\n      ? { turn: event.turn, prompted, read: false,', 'event.subagents === 0 && !event.asked\n      ? { turn: event.turn, prompted, read: event.outcome !== "completed",'],
  a_persons_work_is_closed: ["parking", "&& done.prompted", ""],
  a_persons_shell_is_closed: ["parking", "|| session.adoption !== null", ""],
  a_job_that_nobody_can_see_is_closed: ["parking", '|| session.harness !== "claude"', ""],
  a_result_that_nobody_read_is_closed: ["parking", "|| !session.done?.read", ""],
  one_of_two_readers_is_enough: ["parking", "if (next.mailbox.some(about) || next.retained.some(({ mail }) => about(mail)))", "if (false)"],
  a_prompt_in_flight_is_forgotten: ["parking", "|| state.inFlight.some(({ key }) => mine(key))", ""],
  a_lead_is_parked: ["parking", "of next.supervisions.values()", "of []"],
  the_orchestrator_is_parked: ["parking", "if (holderOf(next, project.id, ORCHESTRATOR) === id)", "if (false)"],
  a_worker_without_a_project_is_parked: ["parking", 'const project = next.projects.get(assignment.projectId ?? "")', 'const project = next.projects.get(assignment.projectId ?? "") ?? next.projects.values().next().value'],
  an_older_onod_is_asked: ["parking", '|| !draft.knows(id, "park")', ""],

  // Closing and resuming.
  a_new_tab_opens_before_the_old_one_has_ended: ["host", 'if (result.type === "failed") parking.refused(draft, worker);', 'if (result.type === "failed") parking.refused(draft, worker); else draft.session(worker, { compute: "parked" });'],
  a_crash_ends_a_parked_worker: ["parking", "&& !session.archived && finished(session)", '&& reason !== "crashed" && !session.archived && finished(session)'],
  a_new_turn_ends_as_a_park: ["parking", "&& finished(session)", ""],
  a_downgrade_undoes_a_park: ["parking", "without(draft.next.pendingHostCommands, pending.request);", "without(draft.next.pendingHostCommands, pending.request); draft.session(workerOfCommand(pending), { compute: undefined });"],
  nothing_ends_a_park_after_a_downgrade: ["parking", 'if (compute === "parking" && ![...', "if (false && ![..."],
  a_deleted_worker_is_parked: ["parking", "&& !session.archived && finished(session)", "&& finished(session)"],
  the_old_tabs_end_counts_for_the_new_one: ["tabs", 'case "event": {\n      const event = named(input.event);', 'case "event": {\n      const event = named(input.event) ?? input.event;'],
  a_park_ends_the_supervisions: ["parking", 'draft.session(id, { compute: "parked",', 'draft.next.supervisions = new Map([...draft.next.supervisions].filter(([, s]) => s.worker !== id)); draft.session(id, { compute: "parked",'],
  a_change_during_a_park_is_kept_back: ["draft", 'if (session.ended || session.compute === "parked")', 'if (session.ended || session.compute === "parking" || session.compute === "parked")'],
  a_change_during_a_resume_is_kept_back: ["draft", 'if (session.ended || session.compute === "parked")', 'if (session.ended || session.compute === "resuming" || session.compute === "parked")'],
  a_new_tab_has_no_assignment: ["parking", 'draft.send(id, { type: "assign", session: id, assignment });', ""],
  a_tab_that_never_was_is_resumed: ["host", "dropTab(draft, worker, session);", ""],
  // Carry the whole proof of completion across the change of tabs.
  a_woken_worker_is_parked_again: ["tabs", "...kept, tabs:", "...kept, lastTurn: old.lastTurn, done: old.done && { ...old.done, through: 0 }, tabs:"],
  an_early_end_ends_the_worker: ["parking", 'if (compute === "resuming" && !session.archived)', "if (false)"],
  a_typed_prompt_counts_as_failed: ["parking", 'if (compute === "resuming" && !session.archived)', 'if ((compute === "resuming" || (!compute && session.tabs && draft.next.inFlight.some(p => p.key.session === id))) && !session.archived)'],
  a_tab_that_a_person_closes_parks_the_worker: ["parking", 'if (compute === "resuming" && !session.archived)', 'if ((compute === "resuming" || (!compute && session.tabs && !session.lastTurn)) && !session.archived)'],
  a_failed_resume_is_tried_for_ever: ["parking", "for (const mail of draft.next.mailbox)", "for (const mail of [])"],
  a_question_at_the_start_costs_the_worker: ["parking", 'compute === "resuming" && event.type !== "blocked"', 'compute === "resuming"'],
  nobody_hears_of_a_failed_resume: ["parking", "}, readers);", "}, []);"],
  a_failed_resume_ends_the_worker: ["parking", "if (session.archived) {", "if (true) {"],

  // The two translations and the worker's names.
  the_answer_about_a_later_tab_is_dropped: ["host", "pending.confirmed || pending.session !== session", "pending.confirmed || workerOfCommand(pending) !== session"],
  the_answer_about_a_tab_that_never_was_is_dropped: ["host", "pending.confirmed || pending.session !== session", "pending.confirmed || !draft.next.sessions.get(workerOfCommand(pending))?.tabs?.includes(session) && pending.worker !== undefined"],
  the_web_cannot_settle_a_resumed_worker: ["tabs", 'case "settle":\n    case "clear":', 'case "settle": return input.type === "settle" && !named(input.settle) ? null : input;\n    case "clear":'],
  ono_settle_cannot_settle_a_resumed_worker: ["tabs", "return owner && tabOf(owner) === tab ? owner : undefined;", "return state.sessions.get(tab);"],
  a_parked_worker_gets_the_role: ["projects", "const needs = needsTab(session);\n  if (needs) return needs;", ""],
  a_parked_worker_leaves_its_project: ["projects", "const needs = needsTab(session);\n    if (needs) return needs;", ""],
  a_second_worker_gets_the_conversation: ["agents", checksOwner, "if (false)"],
  a_later_tabs_name_starts_a_second_worker: ["agents", "ownerOf(draft.next, args.sessionId)", "draft.next.sessions.get(args.sessionId)"],

  // Recovery across a restart, reconnect, or rollback.
  create_checks_only_the_named_worker: ["agents", checksOwner, "if (resumed && !resumed.ended)"],
  wake_sees_only_one_generation: ["agents", "conversationOwner(draft.next, agentId)",
    "[...draft.next.sessions.values()].some(s => s.resumedFrom === agentId && !s.ended)"],
  erasing_the_middle_hides_the_owner: ["tabs", "if (current.resumeRoot !== undefined) return current.resumeRoot;", ""],
  the_other_role_hears_nothing: ["parking", 's.worker === id && (!s.on', 's.worker === id && "session" in s.target && (!s.on'],
  a_split_outlives_its_tab: ["parking", "draft.session(worker, { placement: opening.placement });", ""],
  a_question_confirms_an_open: ["parking", 'compute === "resuming" && (event.type === "ready"', 'compute === "resuming" && (event.type === "blocked" || event.type === "ready"'],
  a_question_outlives_a_refused_open: ["parking", "if (session.blocks.size) replaceBlocks(draft, id, undefined);", ""],
  an_old_question_survives_reload: ["upgrade", "state.mailbox.filter(mail => isStanding(state, mail))", "state.mailbox"],
  a_late_clear_brings_the_composer_back: ["host", '"attempt" in key && session && hasTab(session)', '"attempt" in key && session'],
  last_turn_alone_is_enough: ["parking", " && done.through === sequence", ""],

  // Additional faults from RFD 0014 section 13.
  only_one_prompt_fails: ["parking", 'draft.submission(mail, { status: "failed", reason });', 'draft.submission(mail, { status: "failed", reason }); break;'],
  a_failed_resume_erases_the_worker: ["host", "parking.failed(draft, target, request, result.reason);", "neverThere(draft, worker);"],
  no_answer_to_an_old_event: ["tabs", 'return [{ type: "ack_event", session: input.event.session, id: input.event.id }];', "return [];"],
  holds_name_the_worker: ["tabs", "holds: all(input.holds, keyed)", "holds: input.holds"],
  replay_opens_another_tab: ["host", "understands(host, command.command)) draft.effects.push(command);", 'understands(host, command.command)) draft.effects.push({ ...command, session: _worker ?? command.session });'],
};

const reopensLast = [
  ["transition", "parking.resume(draft);", ""],
  ["transition", "parking.check(draft);\n  if (input.type", "parking.resume(draft);\n  parking.check(draft);\n  if (input.type"],
];
const keepsTheComposer = ["parking", "forgetComposer(draft, id);", ""];

/** Of specs/idle-parking-upkeep.spock. One rule can take more than one change. */
export const upkeepRules = {
  a_turn_during_a_park_has_no_clock: [["silence", "tabStatus({ ...session, archived: false })", "(session.compute ?? tabStatus({ ...session, archived: false }))"]],
  a_park_hides_a_turn: [["queries", 'const status = tabStatus(worker);\n  return status === "input_required"', 'const status = sessionStatus(worker);\n  return status === "input_required"']],
  a_failed_resume_waits_for_the_next_input: reopensLast,
  a_failed_prompt_is_still_stuck: reopensLast,
  a_closed_tab_leaves_its_composer: [keepsTheComposer],
  a_late_report_shuts_a_tab_that_is_gone: [["host", "refused === draft.next.refusals.has(id) || !session || !hasTab(session)", "refused === draft.next.refusals.has(id) || !session || session.ended"]],
  a_new_tab_is_stuck_at_the_old_composer: [...reopensLast, keepsTheComposer],
};
