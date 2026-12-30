# RFD 0013: the tab of a finished worker is closed after an hour

- Status: Draft, for review by another model. Nothing is built
- Date: 2026-12-30
- Models: [`specs/idle-parking.spock`](../../specs/idle-parking.spock) (one worker, its tabs, `onod` and `ono-otp`) and [`specs/idle-parking-clock.spock`](../../specs/idle-parking-clock.spock) (the hour, several workers on one host)
- Measurements: [2026-12-29-idle-parking-probes.md](../research/2026-12-29-idle-parking-probes.md)
- Builds on [RFD 0010](RFD0010-restart.md) (closing a tab at rest) and changes one sentence of [RFD 0001](RFD0001-ono-sendai-architecture.md), "Ending and reopening"
- Replaces the first design, `specs/idle-parking.spock` at `8e1e542`. Its review found seven High and eight Medium problems. Section 12 says where each is answered

## Summary

A worker that has finished keeps a tab and a process for as long as nobody closes it. This closes the tab after an hour and opens a new one on the same conversation when somebody writes to the worker again.

1. **The worker keeps its ID, its project, its role and its supervisions.** It is shown as `parked`.
2. **`onod` knows nothing of parked workers.** It gets an ordinary new session for each tab, as it does for `agents_wake` today. Only `ono-otp` knows that several tabs, one after the other, are one worker (section 1).
3. **Only a finished worker is parked**: its last turn completed, asked nothing and came from an ono prompt, somebody has read the result, and nothing runs or is scheduled.
4. **What a close would lose is a reason not to park**, or is restored, or is named here as an accepted loss (section 5).
5. **A failed resume fails the prompts that wait, tells the orchestrator role, and leaves the worker parked.**

The first version is for Claude Code only. It ships turned off.

**What it does not promise:** that a tab is never closed while a person looks at it or has typed into it. Rex cannot tell (probes, section 5). The user has accepted that.

## 1. The decision: where the stable ID lives

The review left two designs.

| | A. `onod` attaches tabs to one session | **B. `onod` gets a new session for each tab** |
|---|---|---|
| What changes in `onod` | A persisted parked state that start, reconnect, search and connect skip. An attachment number in the session, in each open and in each stored request. Four guards against a second open get an exception | One command, `agents_park`. Its sessions, guards, stored requests and closing rules stay as they are |
| What changes in `ono-otp` | Little | A worker has tabs. IDs are translated at the edge |
| `onod` restarts, or loses Rex | Ends every parked worker after two minutes unless each path has the exception | Nothing to end: the session has ended already, and that is right |
| `onod` is downgraded | The old one ends all parked workers as crashed | The old one sees ended sessions |
| An open that was cut off | "The session is in the log" no longer means "the tab opened" | Means what it always did, since the ID is new |
| A repeated or late command, hook or event of the old tab | Can hit the new tab, unless each carries the number | Names the old session, so it cannot |
| How it is tested | `onod`'s engine with real Rex, on macOS only | A pure function that drive tests replay in CI |

**B is chosen.** Its weak point is the mapping, and a mistake there shows in a drive test. The weak point of A is a list of exceptions in the part of `onod` that decides whether a process is alive, where a mistake ends a worker or runs a conversation twice, and where CI cannot look.

The price of B:

- **Two kinds of ID.** `ono ls`, `ono settle` and `ono restart` show `onod`'s session, MCP and web show the worker. The first tab of a worker has the worker's ID, so nothing changes for those that were never parked and nothing stored needs a migration. For later tabs `onod` gets the worker's ID with the open. `ono ls` shows both, and the commands take either.
- **RFD 0001 says that `ended` is final and that reopening opens a new session.** That stays true of `onod`'s sessions. In `ono-otp` a worker can outlive them.

### The mapping

`Session` in `ono-otp` gets:

| Field | What it is |
|---|---|
| `compute` | `attached`, `parking`, `parked` or `resuming`. Absent in what is stored today, and then `attached` |
| `tabs` | The `onod` session of each tab, oldest first. Absent means one, with the worker's own ID |
| `from` | The last tab that `onod` really had. The next resume names it. An open that failed never was one |
| `fresh` | This tab was opened by a resume and has not had a turn |
| `runs` | The model and effort to resume with, once somebody has chosen others in the tab |
| `finished` | The turn that makes the worker finished, and since when. Section 2 |

`State` gets an index from tab to worker, for all tabs but the first ones.

- **In:** events, delivery answers, holds, refusals, renames, activity, host results and turn links name a tab. If it is the worker's current one, they are about the worker. If it is an older one, they are **acknowledged and otherwise ignored**. Without the acknowledgement `onod` would send them for ever.
- **Out:** assignments, names, deliveries, stops, confirmations, settles, clears, host commands, `resumedFrom` and `splitWith` name the current tab. A parked worker has none, so a connecting host is sent nothing for it. That is a saving, not a rule of its own.
- **What belongs to a tab starts anew with it:** the event sequence, the open turn, blocks, holds, refusals, stops and the count of taken renames.
- `ono-worker` checks that a host may speak for a session. It checks the tab's worker.

**Turns get the number of the tab.** `onod` names a turn `<session>:<number>`, and supervision messages show the number. After a resume the count starts again, so "turn 7" could be two turns. The seventh turn of the second tab is called `2.7`. Those of the first tab stay as they are. `agents_history` takes both forms and asks for the right tab. Reading the whole session asks for the last tab that had a turn, since a resume goes on in the same transcript file.

## 2. Finished

A worker is finished only by a record that says so. **What is not known counts as not finished.** `ono-otp` sets it when all of these hold for the last turn, in whatever order they become known:

1. It ended `completed`, with no question asked and no subagents running or unknown.
2. It took a prompt of ono's. A turn that a person typed, a cron or a mod started does not count. The link can come after the end of the turn.
3. Its result was read: the completion was taken by its reader, or that reader has fetched the turn. A quiet prompt gives no completion, so there only the fetch counts.

Any later turn, `continued`, `blocked` or `gap` removes it.

`ono-otp` also does not ask for a park if:

| | Why |
|---|---|
| The worker is adopted | The tab is a person's shell |
| It holds the orchestrator role | The role needs a tab |
| It is the target of a supervision of a worker that has not ended | It waits for that report. The review's H5 |
| It is in no project | Nobody could be told of a failed resume |
| Mail waits, is on its way or is undecided, a hold or refusal stands, or a command, settle, clear or stop has no answer yet | The mail would be overtaken, in the worst case for ever. The model has that case |
| It is archived, or its harness is not Claude Code | The others' background work is not measured, or known to be invisible (H4) |
| Its host is offline, or its `onod` does not have `park` | An older `onod` cannot parse the command and would drop the connection each time |

## 3. The hour

`parkAfterMinutes` is a setting of the project, from 5 to 1440. `null` is never. The default is 60 in the end and `null` in the first release (section 10).

- **The clock starts when the worker becomes finished**, which includes being read.
- **It starts over** at the upgrade, when the host connects, and when `onod` refuses. So nobody is due the moment that a laptop wakes up, and a tab closes only after `ono` has seen it at rest for the whole hour.
- **One park at a time for each host.** The next one starts when that one is settled, whatever came of it. On 27 December 2026, 32 closes at once stopped a machine ([`specs/many-closed.spock`](../../specs/many-closed.spock)).
- **Of those that are due the longest finished goes first.** One that is refused goes to the end, since its clock starts over.
- **Only a deadline in the future asks for an alarm.** A worker that is due but has to wait is looked at when what it waits for happens.

## 4. The park, in `onod`

`agents_park` names the tab and `after`, the last event of it that `ono-otp` had heard. `onod` holds deliveries to the tab and uses `close_at_rest` of RFD 0010: two looks, at least a second apart, the second right before the close. **Each look refuses for any of these:**

- **An event newer than `after`.** A person can have typed a whole turn that `ono-otp` has not heard of yet.
- All that stops an `ono restart`: a turn, a question, a job, a subagent, a hold, a composer that is not clearly empty, a conversation that moved to the background, no conversation or transcript, the folder or the program gone.
- The checks of section 5: schedules, added directories, a later choice of model.
- What it has to read for that is missing or unreadable.

**What comes of it:**

| | `onod` answers | `ono-otp` |
|---|---|---|
| A look refuses, or the tab went away between the looks and came back | `failed`, with the reason | `attached`, and the clock starts over |
| Rex closes the tab | `ok`, and `ended` some seconds later by the usual rules | Stays `parking` until **`ended`**. A resume before that would be refused, since the old session is still open |
| Rex does not answer, or says `not_found` | Nothing yet. It looks for the tab, as for any that is missing. Found: `failed`. Gone: `ended`, then `ok` | As above |
| The tab had ended already | `ok` | `ended` is on its way |

`not_found` is no proof of a close: Rex says it of a tab that is only being moved, and that one is still open (124 of 200 in the probes).

**A repeated park looks again from the start.** The answer to the first can be lost, and hours can lie between.

**Any `ended` while `parking` makes the worker `parked`**, also as `crashed` after a restart of `onod`, and also if a person closed the tab at that moment. Nobody is told, since nothing was lost. The exception is a turn that began after the park was asked for: then it is an ordinary end, and the supervisor hears of it as today.

**If `onod` was replaced by one without `park` meanwhile,** the command is dropped and the worker stays `parking` for up to five minutes. An older `onod` reports a missing tab within two. If it does not, the tab is there, and the worker is `attached`.

## 5. What a close loses

| What | Measured | Decision |
|---|---|---|
| Wakeups | Lost for good | **Refuse**, if the last `Stop` listed one in `session_crons`. Esc can cancel one without a hook, so a worker can be kept that could be parked |
| Crons of the session | Come back, but do not fire while the tab is closed | **Refuse**, by the same list |
| A last `Stop` without the list | | **Refuse**. `StopFailure` and `Interrupt` do not carry it, and such a turn is not finished anyway |
| Durable crons | Never listed. One whose time has passed starts a turn at the resume | **Refuse** if `<cwd>/.claude/scheduled_tasks.json` has any task, or cannot be read. The file is the folder's, so one worker's cron keeps all workers in that folder open |
| Shells, monitors, subagents, workflows | Killed | **Refuse**, as for a restart |
| Directories added with `/add-dir` | Lost | **Refuse**, if the transcript of this tab has one. Adding it again with a flag would grant access without the person |
| Model and effort chosen in the tab | Fall back to ono's flags | **Restore**, below |
| Permission mode, MCP servers on or off | Kept | Nothing to do |
| Timers and plain `$.state` of a mod | Lost, and nothing shows them | **Accepted.** `ono` cannot see them. A project that depends on one sets `parkAfterMinutes` to `null` |
| Text typed between the second look and the close | Lost | **Accepted.** Rex has no close with a condition. The gap is as short as for a paste |
| The tab's place, its scrollback and a person's view of it | Lost | **Accepted** by the user. The transcript stays, and the new tab opens in the same group |
| Anything above, in a tab that ends by itself or by ⌘W while `parking`, before `onod` has looked | Lost, and nobody is told | **Accepted.** `ono` did not close it, and the window is seconds |

### Model and effort

The `Stop` hook says which model and effort the turn ran with, also after `/model` and `/effort` in the tab, and the transcript has an entry for each of these commands. This comes from the captures of the probes (Claude Code 2.1.358, one conversation whose model and effort were changed twice in the tab) and is not in their note.

- **If the tab's transcript has such an entry before a `Stop`,** `turn_ended` carries that `Stop`'s model and effort, and `ono-otp` keeps them as `runs`. A resume uses `runs`, or `requested` if there is none.
- **If there is an entry after the last `Stop`, `onod` refuses.** It would have to read the choice from words on the screen.
- It refuses too if the effort is one that `ono` does not know.

So a worker whose model nobody touched is resumed with exactly the flags it was created with. That matters because the `Stop` hook may leave out a variant such as `[1m]`, which nobody has measured.

## 6. The resume

**Any mail for a parked worker opens a tab:** a prompt, a signal, a rest of a wake. So does `agents_wake`, which answers with the same ID. Mail or a wake that comes while `parking` waits until that is settled, and is then delivered or opens the tab. With the host offline it waits, and is reported as stuck like any other.

1. `ono-otp` makes a new tab ID, sends the **assignment as it is now**, and then the open, with `resumedFrom: from`, `runs`, the worker's label and its ID.
2. A worker that was opened beside another one goes into the project's group if that neighbour has no tab now.
3. `onod` refuses if **a running process has the conversation**: a person can have run `claude --resume` by hand. It looks through `sessions/<pid>.json` in Claude Code's directory, as it does for a conversation in the background.
4. The worker is `attached` once the new tab says `ready`. Then the mail goes in, in order.

**Why it needs no text in the open:** a prompt there would be a second way to deliver, with its own doubts.

**A question at the start.** If the trust in the folder was withdrawn, or Claude Code asks how to resume an old conversation, the tab waits for a person and sends no hook. That is no failure: the tab is open and a person can answer. After five minutes the role hears `[Supervision: stuck]` with the new cause `starting`. The mail stays queued.

## 7. A resume that fails

It has failed if `onod` answers `failed`, or if the new tab ends before it has had a turn.

- **Every prompt that waits gets the new status `failed`**, with the reason: "could not reopen the worker: `/work/x` is not a directory". Nothing was typed, so sending it again is safe.
- **Signals that wait go to the project's role**, as they do when their reader has ended.
- **The role is told once**, also for a wake: `[Supervision: failed] 🔥 builder (mac:4f1c…)`, "could not be reopened: …", with the IDs of the prompts.
- **The worker stays parked**, with its role and supervisions. The next prompt tries again. Nothing tries by itself.

If the new tab had a turn, its end is an ordinary end.

## 8. Everything else that can happen to a worker without a tab

| | `parking` | `parked` | `resuming` |
|---|---|---|---|
| `agents_prompt` `followUp`, `steer`, `interrupt` | Waits | Resumes | Waits |
| `agents_prompt` with `delivery: "turn"` | Refused: "the worker is parked: send it as a followUp, or wake it first" | Same | Same, "is being reopened" |
| `agents_wake` | Remembered | Resumes | Nothing to do |
| `agents_create` with its `sessionId` | Refused: it would run the conversation twice | Same | Same |
| `agents_configure` | Refused, "wake it first" | Same | Same |
| `projects_orchestrate` | Refused, "wake it first" | Same | Same, until it is `attached` |
| `agents_cancel` of a queued prompt | Takes it back | Takes it back | Takes it back. The tab opens all the same |
| `agents_supervise`, both ways | Allowed | Allowed. A signal for it resumes it | Allowed |
| `agents_update`, `projects_move`, `projects_role`, new instructions | Also sent to the tab, since the park can be refused | Stored. The resume brings them | Sent after the open |
| Archiving the project | Allowed. Mail still resumes it, as it reaches an open worker today | Same | Same |
| `agents_delete` | Once the park is settled | **At once, also with the host offline** | Once the open is answered. Then the new tab is closed |

**An erase reaches every tab.** Today erasing an ended session only removes it from `ono-otp`. For a worker with more than one tab, `onod` is told to erase each. If the host is offline, that waits for it.

The orchestrator role cannot end up with a worker that has no tab: the holder is never parked, and nobody without a tab gets the role.

## 9. What people see

- `status` is `parked`, `parking` or `resuming`, in MCP and in the web. Today a parked worker would be shown as `idle`.
- `waitsOn` for a queued prompt is `parking` or `resuming`. `resuming` has the reason if the host is offline.
- `agents_submission` has the state `failed` with the code `not_reopened` and the reason.
- The web shows parked workers folded under the project, with "Wake".
- `parkAfterMinutes` is in `projects_get`, `projects_create` and `projects_update`.

## 10. Versions and rollback

`onod` announces `park`, and so does `ono-worker`. `onod` sends the new field of `turn_ended` only to a worker that does.

| `ono-worker` | `onod` | |
|---|---|---|
| new | old | Never parks on that host |
| old | new | `onod` is never asked |
| new | downgraded while workers are parked | Nothing is lost: it sees ended sessions. A resume works as an open does with that version. Model and effort need the feature `effort`, as today |
| **downgraded while workers are parked** | any | **It would show them as idle and queue their mail for ever.** So before that, set `parkAfterMinutes` to `null` and wake or delete those that are parked |

Order: `ono-worker` with the setting at `null`, then `onod` on each machine, then 60 minutes for one project for some days, then 60 as the default.

## 11. What the models check

`specs/idle-parking.spock` keeps three things apart: what really is (the processes, what the agent did last and has running, the folder, a process that a person started), what `onod` has recorded, and what `ono-otp` believes. Events reach `ono-otp` late, answers can be lost, and `onod` can restart or be downgraded at any step. Rex can close a tab without saying so, or not close it.

**What was lost is worked out from what really is, when Rex closes the tab.** It does not look at the rules. So a rule that is missing shows as a lost job or question, and not as a difference between two copies of the same condition.

| Model | States | |
|---|---|---|
| `whatever_it_did` | 348,337 | Every way that the last turn can have ended, with everything that can be running, for all kinds of workers |
| `whatever_comes_between` | 1,152,600 | Three mishaps between a park, a resume and a delete, with edits, promotion, wake and downgrade |
| `two_mails_and_a_helper` | 1,251,450 | Two mails, and a worker that waits for a helper's report |
| `whatever_waits_is_settled` | 472,710 | Liveness. Rex is not assumed to answer a close |
| `three_finished_workers`, `each_gets_its_turn` | 1,767 and 458 | The clock, and that each gets its turn although others are always refused |

**Each rule has a negative control.** What happens without it:

| Rule | Control | What goes wrong |
|---|---|---|
| Not if it asked, failed, or a person talked to it | `a_question_is_no_rest`, `a_failure_counts_as_finished`, `a_person_talked_to_it` | The question, the failure or the person's work is closed |
| Only once read | `nobody_has_read_it` | The tab closes before anybody saw the result |
| Not while a helper works | `a_lead_is_parked` | A lead is closed in the middle of its task |
| Not while mail waits | `a_park_gets_ahead_of_the_mail` | The mail never gets in |
| Not the orchestrator, not adopted, only Claude Code | `the_orchestrator_is_parked`, `an_adopted_agent_is_parked`, `a_harness_nobody_measured` | A role without a tab, a closed shell, a killed job |
| Only with the feature | `an_old_onod_is_asked` | An `onod` gets what it cannot parse |
| `after` | `a_turn_came_and_went` | A person's whole turn, unnoticed |
| The screen | `a_draft_is_not_seen`, `a_turn_is_not_seen` (without `after` too) | A draft or a running turn |
| Jobs, wakeups, durable crons, directories, a later model, the folder | `a_job_is_not_seen`, `a_wakeup_is_not_seen`, `a_durable_cron_is_not_seen`, `an_added_directory_is_not_seen`, `a_later_model_is_not_seen`, `the_folder_was_gone` | Each of them |
| Two looks, and new ones for a repeated park | `one_look_is_enough`, `a_repeated_park_does_not_look` | A draft |
| `not_found` is no close | `not_found_counts_as_closed` | Two processes on one conversation |
| An unanswered close is settled | `an_unanswered_close_lasts` | `parking` for ever |
| Any end of a park is a park, unless there was a turn | `a_restart_ends_a_parked_worker`, `a_new_turn_ends_as_a_park` | The worker is gone. Or a cut turn that nobody hears of |
| A downgrade waits, but not for ever | `a_downgrade_ends_a_parked_worker`, `a_downgrade_lasts` | The worker is gone, or `parking` for ever |
| Parked only at `ended` | `an_answer_counts_as_the_end` | The first prompt fails for no reason |
| Old tabs are told apart | `the_old_tab_ends_the_worker` | An open tab that belongs to nobody |
| Role and supervision stay | `a_park_drops_the_role_binding`, `a_park_drops_the_supervision` | A prompt without its role's instructions, a result that nobody hears of |
| Resume with the newest assignment and model | `the_old_assignment_comes_back`, `the_first_model_comes_back` | The old ones |
| Resume for any mail, and a wake is remembered | `only_prompts_resume`, `a_wake_is_forgotten` | It waits for ever |
| Not beside a process by hand | `two_processes_have_it` | Two processes on one conversation |
| `from` is a tab that was | `it_resumes_from_a_tab_that_never_was` | After one failure each further prompt fails too |
| A failure is final for what waits, is told, and ends nobody | `a_failed_resume_tries_for_ever`, `nobody_hears_of_a_failure`, `a_failed_resume_ends_the_worker`, `an_early_end_ends_the_worker` | As named |
| A question at the start is told | `nobody_hears_of_a_question` | The prompt waits, and nobody knows |
| Delete waits for the open, erase reaches every tab | `a_delete_does_not_wait`, `an_erase_forgets_older_tabs` | A tab that belongs to nobody, data that stays |
| No role without a tab | `a_parked_worker_gets_the_role` | The project's mail goes nowhere |
| The clock (second spec) | `all_are_due_after_the_upgrade`, `all_are_due_after_a_reconnect`, `all_close_at_once`, `an_alarm_spins`, `a_refusal_keeps_its_place`, `nobody_looks_for_the_next` | As named |

Five witnesses show that the models get that far: a worker comes back with its new role text and its chosen model, is parked twice by `ono`, is deleted while it resumes, gets a prompt after a failed resume, and is parked although `onod` was downgraded.

**The five mutants that the first design did not notice** are all caught: a wake dropped during a park, a restart that ends a parked worker, an erase that does nothing, an end that drops the role, a turn during the park.

**Rules without a control of their own:** that `onod` holds deliveries during the looks (nothing is sent while `parking`, so this is a second line), and that a delete waits for a park to settle (without it the delete simply happens a step later).

**What they leave out:** the names of turns, the neighbour of a split, workers in no project, and `delivery: "turn"`. Signals that wait at a failed resume count as failed and told there, and go to the role here. The drive tests and plain tests of section 13 have these.

**What they assume:** nobody types between the second look and the close. `onod` ends only tabs that are gone, opens one at most once per request and types a prompt at most once ([`closing`](../../specs/closing.spock), [`open`](../../specs/open.spock), [`delivery`](../../specs/delivery.spock)). Turns end, a draft is sent or cleared, and hosts come back.

**What the work on them changed:** an edit of the assignment during a park that is then refused was lost, so it is sent to the tab as well. A tab that went away between the two looks left the park without an answer. After a downgrade, a worker whose tab had gone could get the role.

## 12. The review's findings

| | Answer |
|---|---|
| H1 restart ends parked sessions | Section 1: `onod` has nothing open |
| H2 the resume is refused | Section 1: a new session, so all guards stay |
| H3 a close without an answer | Section 4: settled by looking. ⌘W during a park means parked |
| H4 idle is not finished | Sections 2 and 5, Claude Code only |
| H5 a parked lead | Section 2, and any mail resumes (section 6) |
| H6 workers that cannot be resumed | Section 4 for before, section 7 for after. The neighbour in section 6 |
| H7 failure is not told, role stranded | Sections 7 and 8 |
| M1 model and effort | Section 5 |
| M2 the clock | Section 3 |
| M3 resumed by hand | Section 6 |
| M4 the tab vanishes under a person | Accepted by the user. Two looks and held deliveries in section 4 |
| M5 `delivery: "turn"` | Section 8 |
| M6 weak controls | Section 11 |
| M7 no replay | Cut. It is a lane of its own, for ended sessions as well |
| M8 feature, move, archive, handover, RFD 0001, status | Sections 8 to 10. RFD 0001 has a note |

## 13. Implementation

| Lane | What | After |
|---|---|---|
| 1. Wire | Types and parsers on both sides: `agents_park` with `after`, the worker's ID in the open, `runs_with` in `turn_ended`, the feature `park`, the status `failed`. Nothing uses them | This RFD's review |
| 2. Tabs in `ono-otp` | The mapping, `2.7` as a turn's name, translation at every edge, the checks in `ono-worker`. No behaviour changes, since every worker has one tab | 1 |
| 3. Park and resume in `ono-otp` | Finished, states, resume, failure, sections 7 and 8, erase for every tab | 2 |
| 4. The clock | Setting, one at a time, alarms | 3 |
| 5. `onod` | `session_crons`, model and effort from `Stop`, reading the transcript, `scheduled_tasks.json`, `agents_park` through `close_at_rest`, the check for a process by hand, `ono ls` with both IDs | 1, beside 2 to 4 |
| 6. MCP and web | Section 9 | 3 |
| 7. Rollout | Section 10, and end-to-end tests with the real thing | all |

Lanes 2, 3 and 5 are about persistence and concurrency, and each needs a review of its own.

### Drive tests

- **`specs/idle-parking.spock` against the real `transition`** of `ono-otp`, for `whatever_comes_between` and `two_mails_and_a_helper`. The driver plays `onod` and Rex. It has to be added to the list in `tools/spock/discover.mjs`.
- **`specs/idle-parking-clock.spock` against the real `transition`** with a fake clock and three workers.
- **`crates/onod/drive/park.spock` against the real log and engine**, with a fake Rex as in `many_closed.rs`: each reason to refuse, a turn or a draft between the looks, a repeated park, a restart and a lost Rex at each step, all answers of `block.close`.
- **Plain tests:** each row of section 8, acknowledging events of an old tab, a repeated and a late host result, a link after the end of the turn, a quiet prompt, the upgrade of stored state, the parsers, history by `7` and `2.7`.

### Mutants

Each has to diverge from its drive.

| Where | Mutants |
|---|---|
| `ono-otp`, park | Any `ended` ends the worker. A crash during a park ends it. `ok` counts as parked. The end drops the role binding. The end drops the supervisions. `asked` is ignored. An unread result is ignored. A supervision target is parked. Mail that waits is ignored |
| `ono-otp`, resume | Only prompts resume. A wake during a park is dropped. The open names the failed tab. `requested` instead of `runs`. The assignment of the last tab instead of today's. Only the first waiting prompt fails. The role is not told. A failed resume erases the worker, as `neverThere` does today |
| `ono-otp`, tabs | An event of an old tab counts for the new one. It is not acknowledged. An erase reaches only the last tab. A delete does not wait for the open |
| `ono-otp`, clock | The clock does not start over at a reconnect, or after a refusal. Two at once. A deadline in the past. Nobody looks for the next |
| `onod` | One look. `after` is ignored. Crons are ignored. A missing list counts as none. The durable file is ignored. `/add-dir` is ignored. `not_found` counts as closed. A repeated park closes without a look. The process by hand is not looked for |

### End to end, on macOS with real Rex and Claude Code

CI cannot run these. They run before lane 5 lands, and again for lane 7.

1. Park and resume once with a real Claude Code: conversation, model, effort, role text and history before and after.
2. ⌘W, a move and a cut connection during a park.
3. A split: the neighbour goes on, and a worker whose neighbour is parked comes back in the group.
4. A wakeup, a cron, a durable cron, `/add-dir` and `/model` after the last turn: refused, each with its reason.
5. The folder is removed after the park: the prompt fails, and the orchestrator hears of it.
6. `claude --resume` by hand, then a prompt.
7. Trust withdrawn, then a prompt: `stuck` with `starting`, and the prompt goes in after the answer.
8. `onod` restarts between the close and `ended`.

## 14. Open risks

- **Resuming with a subscription is not measured.** Claude Code documents questions about old and large conversations there. They lead to section 6, "a question at the start". If they come often, parking costs more than it saves. Lane 7 has to find out before the default changes.
- **A real hour, and a real day, are not measured.** The probes closed and resumed within minutes.
- **Three sources are not documented:** `scheduled_tasks.json`, `sessions/<pid>.json` and the transcript's entries for commands. A new version can change them. A file that cannot be read stops a park. One that can be read but names things differently does not, so the fourth end-to-end test has to run for each new version of Claude Code.
- **Whether `Stop` names variants such as `[1m]`** matters only for a worker whose model somebody changed in the tab.
- **A durable cron can be made by another session in the folder after the park.** It then runs there, and a missed one can start a turn at the resume.
- **A person can start `claude --resume` between `onod`'s check and the open.** Then two processes have the conversation.

## 15. Not included

Codex, Antigravity and Pi. Resuming through `projects_orchestrate`. Skipping replay. Knowing whether a person looks at a tab. Trying a failed resume again by itself.
