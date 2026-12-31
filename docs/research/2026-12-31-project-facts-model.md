# The model of how ono asks a project

What section 10 of [RFD 0016](../rfds/RFD0016-handoffs.md) says of a project's adapter, as models. There is no code yet, and this was not reviewed.

- Date: 2026-12-31. The RFD and the code are those of `main` at `4268ec9`
- `Asking` in [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock): the questions of one run, which answers count, and which starts and tasks that lets go. It is there because it needs that file's rules for times
- [`specs/handoff-adapter.spock`](../../specs/handoff-adapter.spock): `Approval`, which program runs, and `Runs`, how many at a time. A spec of its own, since it is about files, a password and processes. No question and no fact is in it
- The head of each has the steps and what is taken for granted

**The rules hold within the bounds, with one hole that the RFD leaves open:** a failed adapter can let a task go that a working one would hold. It is point 1 below.

## Where each rule is

"Control" is a model with a rule turned off, which has to break the invariant that its `expect` names. The letters are those of the RFD.

| | Invariant | Control |
|---|---|---|
| a | `every_fact_is_the_answer_to_its_question` | `takes_any_line_for_the_answer`, `takes_an_early_end_for_a_missing_content` |
| a | `no_start_is_let_go_without_an_answer` | `lets_a_refusal_go_without_an_answer`, `not_answered_becomes_unread`, `takes_unknown_for_no_evidence`, `takes_an_early_end_for_no_evidence`, `takes_a_garbled_answer_for_no_evidence`, `takes_an_answer_with_another_id_for_no_evidence`, `takes_no_program_for_no_evidence` |
| a | `an_empty_list_lets_a_refusal_go` | `an_empty_list_holds_a_refusal` |
| b | `a_task_leaves_only_if_it_is_called_over` | `a_time_limit_drops_the_task`. That a damaged task never leaves is `a_broken_task_can_be_over` in `handoff-store.spock` |
| c | `what_comes_too_late_counts_for_nothing` | `the_next_question_gets_the_late_answer`, with two rules off (point 5) |
| d | `only_what_a_person_agreed_to_is_run` | `runs_the_file_at_the_path`, `runs_what_was_put_in_place_of_the_copy`, `a_request_to_onod_sets_it`, `sets_it_where_no_password_is_asked`, `runs_what_another_project_has_approved`, `approves_the_file_as_it_is_by_then` |
| d | `only_a_whole_copy_is_run` | `looks_only_when_it_is_set` |
| e | `every_fact_has_the_time_of_its_look` | `answers_from_memory`, `numbers_the_questions`, `notes_the_time_when_the_answer_is_there`, `notes_only_the_time_of_the_question` |
| Later millisecond | `no_answer_is_dropped_by_the_crate`, `nothing_counts_from_the_millisecond_of_the_record` | `asks_in_the_millisecond_of_the_record`, `an_empty_list_counts_from_that_millisecond` |
| "Unknown" goes on | `only_a_failure_ends_a_run` | `an_unknown_ends_the_run` |
| A failure ends the run | `a_failure_ends_the_run` | `goes_on_after_a_failure`. It shows only that the rule is there |
| A set copy | `a_set_alone_disturbs_nothing`, `set_again_mends_a_copy` | `copies_under_one_name`, `leaves_a_copy_that_is_there` |
| How many | `one_runs_for_a_project`, `two_run_on_the_machine` | `runs_a_project_twice_at_once`, `does_not_wait_for_the_end_of_the_processes`, `runs_as_many_as_are_asked_for` |
| The lock | `no_hook_waits_for_a_run` | `runs_with_the_lock` |
| Limit of a call | `no_call_takes_longer_than_its_limit` | `the_limit_counts_from_the_start_of_the_program` |
| One broken adapter | `a_sound_project_gets_its_answers` | `a_busy_project_holds_up_the_line` |

Witnesses, each of which claims that something never happens and is refuted: `a_refusal_can_be_let_go`, `a_refusal_can_wait_for_an_answer`, `a_task_can_leave`, `an_answer_can_come_too_late`, `a_question_can_be_answered_twice`, `an_answer_can_follow_an_unknown`, `a_fact_can_be_beside_a_failure`, `a_program_can_run`, `an_earlier_build_can_go_on_answering`, `an_approved_copy_can_be_damaged`, `two_can_run_at_once`, `a_call_can_run_out_of_time_in_the_line`, `a_hook_can_be_answered_beside_a_run`. Those that are about a point below are named there.

## What the RFD has to say

None of these is decided here. The first three are about the crate as it is, and were tried with a test that is not kept.

1. **A failure can let a contradiction go.** ono says that an agent took a prompt, and the project has evidence for "started" and for "not started". `is_clear` holds that. If the adapter then fails at this very question, after it has vouched for the texts, the evidence is not there, "taken" alone clears the start, and the task has no hold at all (`a_failure_can_let_a_contradiction_go`, `a_task_can_be_free_beside_a_failure`). The RFD's reason for the stricter rule, that nobody knows whether there is such evidence, is as good for "taken" as for "refused". If "not answered" holds both, the hole is closed (`asking_and_holding_what_was_taken`). The price: a taken prompt is held for as long as the adapter calls its start "unknown".
2. **`Unread` clears a refused prompt too.** Today `is_clear` lets it go if the only evidence is `Unread`, or was asked for too early. The RFD's rule names only the new word. It would be safer the other way round: a refused prompt is cleared only by a look that counts.
3. **An empty list has no time.** "The crate counts nothing from the same millisecond" is not true of it: `action` calls it `NoEvidence` whenever it was asked for, and gives it the time of the record. So only `onod` can keep that rule, or it hands on one `NoEvidence` with the times of the question in place of an empty list. That needs point 2, since a `NoEvidence` that is too early is `Unread`.
4. **"The approved copy" in (b) is the one that was approved when the run began.** A person can set another one meanwhile (`a_copy_can_be_replaced_during_its_run`). So `status` and `pending` have to show the digest of the copy that answered, and not the one that is approved by then.
5. **(c) has two rules behind it, and each is enough**: the ID, and that a failure ends the run (`without_the_ids_nothing_late_counts`, `in_a_run_that_goes_on_nothing_late_counts`). A mutant of the code with one fault will not break (c). Without the check of the ID, (a) breaks.
6. **"One broken adapter concerns its project only" is true of one.** Two that hang take both places, and a third project can run out of time (`two_broken_programs_can_cost_a_third_project_its_answers`). It also needs a rule that the RFD does not have: a call that waits for its own project holds up nobody behind it.
7. **An adapter can outlive its `onod`.** launchd ends what is in the process group of `onod`, by its manual, and the adapter has one of its own. The next `onod` knows nothing of it, and starts a second one for the project (`a_program_can_outlive_its_onod`). If a run ended with its `onod`, that would not be so (`runs_that_end_with_their_onod`). The crate's function can end when its input does. Another program may not.
8. **What if `sudo` asks for nothing?** Then an agent can approve its own program (`sets_it_where_no_password_is_asked`). "Like the other approvals" does not settle it: `ono settle` and `ono restart` refuse there, and `ono link` does not look.

Not in the models, and found while reading:

- **There is no way to take an approval back**, only to set another one.
- **"When it was approved"** is to be shown, and the file has only the project and the digest.
- **One file for all projects or one for each?** `ono` works out the whole text before the password. With one file, two commands at once can put back the earlier digest of the other project.
- **The `PATH`** is in `config.json`, which a process of the user without a sandbox can write, and `ono link --no-sudo` stores it without a password. An adapter that calls `git` by its name runs what that `PATH` leads to.
- **A child that starts a session of its own** is not in the group that `onod` ends. It can also keep the output open, so `onod` must not wait for the end of that.
- **"In which the record was read"** is really when the caller began: `Latest::read_at` is the `now` that it passes. For `onod` that makes no difference, since each question has something from the record in it.
- **"A line that nobody asked for"** is noticed only if `onod` looks before its next question. Otherwise it is an answer with another ID, and after the last question nobody sees it. The models allow both. Answers from before it still count.

The other claims about today's code are right: the lock, the three and five seconds, the bare `PATH`, and what `action` and `is_clear` do.

## What the models leave out

- Everything beyond the bounds: two questions, or three in `asking_three_questions`, and two lines from the program, for one call; two projects with two builds; three calls.
- Whether what a program says is true. Only when it looked, and for which question. That it only reads, and that it takes a locator for a name, are promises of whoever writes it.
- A match in part, `agents_create` and starts by the product. Their rules are in `handoff-recovery.spock` and do not change.
- The five seconds for one question, and how long anything takes. In `Asking`, a limit can come at any time.
- The form of the lines, the environment, open files, the error output, the folder, and `ono-offer` references, for which the project is not asked.
- That nobody exchanges a copy between the look and the start. The RFD says that a hostile process can (`a_copy_can_be_exchanged_after_the_look`).
- Drives. There is nothing to drive yet.

## How they were checked

With Spock v0.18.0, which `tools/spock/ensure-spock.mjs` pins:

```sh
SPOCK_MAX_MEMORY=16G heavy run --memory 16 -- node tools/spock/check.mjs specs/handoff-adapter.spock specs/handoff-answers.spock
```

Of the 64 new models, 10 are checked in full, 35 are controls and 19 are witnesses. The 25 that were in `handoff-answers.spock` before have the same results and numbers of states. Its 13 drives against the crate pass as before.

| | States | Depth |
|---|---|---|
| `asking` | 607,044 | 11 |
| `asking_three_questions` | 1,856,540 | 12 |
| `asking_and_holding_what_was_taken` | 607,044 | 11 |
| `without_the_ids_nothing_late_counts` | 1,655,502 | 11 |
| `in_a_run_that_goes_on_nothing_late_counts` | 1,195,044 | 11 |
| `approval` | 81,000 | 21 |
| `runs` | 33,390 | 20 |
| `runs_that_all_answer` | 6,588 | 14 |
| `runs_of_which_two_hang` | 52,308 | 20 |
| `runs_that_end_with_their_onod` | 100,452 | 17 |
