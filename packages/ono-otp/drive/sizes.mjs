// One entry for each model of specs/wake-batching.spock that is driven, with its constants. room is how many workers fit in a wake.
const all = {
  workers: 2, events: 1, room: 2, named: 0,
  blocks: true, vacancies: false, handovers: true, givingUp: true, splits: false, repeats: false, deletes: false, questions: false, clock: null,
};
const threeWorkers = { ...all, workers: 3 };
const repeated = { ...all, workers: 1, events: 4, blocks: false, vacancies: true, givingUp: false, repeats: true };
/** With a clock. A window has two ticks. */
const gathering = { ...all, events: 2, handovers: false, givingUp: false, questions: true, clock: { horizon: 5, window: 2 } };

export const sizes = {
  wake_batching: all,
  no_room_for_all: { ...all, room: 1 },
  three_workers_given_up: { ...threeWorkers, handovers: false },
  three_workers_handed_over: { ...threeWorkers, givingUp: false, vacancies: true },
  news_during_a_wake: { ...all, workers: 1, events: 2 },
  workers_keep_their_order: { ...all, events: 3, room: 1, handovers: false, givingUp: false, splits: true },
  repeated_failures: repeated,
  repeated_failures_given_up: { ...repeated, events: 3, handovers: false, givingUp: true },
  repeated_failures_of_two: { ...repeated, workers: 2, events: 3, handovers: false },
  named_supervisors: { ...all, blocks: false, named: 1 },
  deleted_workers: { ...all, workers: 1, events: 2, handovers: false, deletes: true },
  completions_gather: gathering,
  completions_gather_without_room: { ...gathering, room: 1 },
  completions_gather_despite_faults: { ...gathering, workers: 1, givingUp: true, deletes: true },
  completions_gather_beside_repeats: {
    ...gathering, workers: 1, events: 4, blocks: false, questions: false, repeats: true, clock: { horizon: 3, window: 2 },
  },
  // The same models, but every turn has a report, and none asks a question: trouble has its place.
  completions_gather_with_reports: { ...gathering, reports: true },
  completions_gather_with_reports_and_no_room: { ...gathering, room: 1, reports: true },
  completions_gather_with_reports_and_faults: { ...gathering, workers: 1, givingUp: true, deletes: true, reports: true },
  completions_gather_with_reports_for_two: { ...gathering, events: 1, blocks: false, named: 1, handovers: true, reports: true },
  completions_gather_for_two_readers: { ...gathering, events: 1, blocks: false, named: 1, handovers: true },
};

const silence = {
  horizon: 4, limit: 2, sets: 0, hasWorker: true, hasSecond: false, hasNamed: false, hasTrouble: true, hasOther: false, givesUp: 0,
  hasActivity: false, tickMinutes: 15,
};

// LONGEST is three hours, three ticks here and six in silent_follow_up.
const activity = { ...silence, hasActivity: true, tickMinutes: 60 };

/** The same for the driven models of specs/role-timer.spock. */
export const alarms = {
  driven_silence: silence,
  driven_activity: activity,
  written_activity: activity,
  silent_follow_up: { ...activity, horizon: 8, limit: 1, sets: 1, hasSecond: true, hasTrouble: false, tickMinutes: 30 },
  driven_timers: { ...silence, sets: 3, hasWorker: false, hasSecond: true, hasOther: true, givesUp: 1 },
  driven_together: { ...silence, horizon: 2, limit: 1, sets: 1 },
  driven_supervisions: { ...silence, horizon: 3, hasNamed: true, hasTrouble: false },
  delivered_silence: { ...silence, horizon: 3, limit: 1 },
  delivered_timers: { ...silence, sets: 2, hasWorker: false, hasSecond: true, hasOther: true, givesUp: 1 },
  delivered_supervisions: { ...silence, horizon: 2, limit: 1, hasNamed: true, hasTrouble: false },
};

const stuck = { horizon: 4, limit: 2, hasTrouble: true, hasRoles: false, hasOther: false, givesUp: 0 };
const roles = { ...stuck, horizon: 3, limit: 1, hasRoles: true };

/** The same for the driven models of specs/stuck-prompt.spock. */
export const prompts = {
  driven_prompt: stuck,
  driven_roles: roles,
  driven_alarm: { ...stuck, horizon: 3, hasOther: true, givesUp: 1 },
  reported_prompt: stuck,
  reported_to_roles: roles,
};

const waiting = {
  horizon: 4, limit: 2, hasTrouble: true, hasRoles: false, hasDoubt: false, hasNews: false, hasSilence: true, hasSecondTries: true,
};
const waitingRoles = { ...waiting, horizon: 2, limit: 1, hasTrouble: false, hasRoles: true, hasSecondTries: false };
const waitingInDoubt = { ...waiting, horizon: 3, hasTrouble: false, hasDoubt: true, hasNews: true };

/** The same for the driven models of specs/waiting-prompts.spock. */
export const waits = {
  waiting_prompts: waiting,
  // As next_to_a_notice there.
  told_waiting: { ...waiting, isDirect: true },
  told_without_a_silence: { ...waiting, hasSilence: false, isDirect: true },
  told_to_roles: { ...waitingRoles, hasSilence: false, hasSecondTries: true, isDirect: true },
  told_in_doubt: { ...waitingInDoubt, hasNews: false, hasSilence: false, isDirect: true },
  waiting_prompts_and_roles: waitingRoles,
  late_answers_and_roles: { ...waitingRoles, hasSilence: false, hasSecondTries: true },
  waiting_prompts_with_trouble_and_roles: { ...waitingRoles, horizon: 1, hasTrouble: true, hasSilence: false },
  waiting_prompts_in_doubt: waitingInDoubt,
  waiting_prompts_in_doubt_and_trouble: { ...waitingInDoubt, horizon: 2, limit: 1, hasTrouble: true, hasNews: false },
};

/** The same for the driven models of specs/failure-causes.spock. */
export const failures = {
  driven_causes: { turns: 3, handovers: false, times: false },
  driven_handovers: { turns: 3, handovers: true, times: false },
  driven_times: { turns: 3, handovers: false, times: true },
  held_causes: { turns: 3, handovers: false, times: false },
  held_times: { turns: 3, handovers: false, times: true },
};

const queued = { hasTrouble: true, hasHolds: true, hasOwn: true, hasDoubt: true };

/** The driven models of specs/queued-reason.spock. */
export const reasons = {
  queued_reason: queued,
  queued_reason_while_the_role_moves: { ...queued, hasTrouble: false, hasHolds: false, hasOwn: false },
};
