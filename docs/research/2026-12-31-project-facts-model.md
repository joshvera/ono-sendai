# The model of how ono asks a project

What section 10 of [RFD 0016](../rfds/RFD0016-handoffs.md) says of a project's adapter, as models. There is no code yet, and this was not reviewed.

- Date: 2026-12-31. The RFD is that of `ca5f7b1`, which decides the eight points that the first version of these models (`f90d0f9`) left open. The code is that of `main` at `4268ec9`
- `Asking` in [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock): the questions of one run, which answers count, and which starts and tasks that lets go. It is there because it needs that file's rules for times
- [`specs/handoff-adapter.spock`](../../specs/handoff-adapter.spock): `Approval`, which program runs, and `Runs`, how many at a time. A spec of its own, since it is about files, a password and processes. No question and no fact is in it
- The head of each has the steps and what is taken for granted

**The rules hold within the bounds.** What the RFD does not say yet is below.

## Where each rule is

"Control" is a model with a rule turned off, which has to break the invariant that its `expect` names. The letters are those of the RFD.

| | Invariant | Control |
|---|---|---|
| a | `every_fact_is_the_answer_to_its_question` | `takes_any_line_for_the_answer`, `takes_an_early_end_for_a_missing_content` |
| a | `no_start_is_let_go_without_an_answer` | `lets_a_refusal_go_without_an_answer`, `lets_a_taken_one_go_without_an_answer`, `lets_go_by_an_answer_that_is_too_early`, `takes_unknown_for_no_evidence`, `takes_an_early_end_for_no_evidence`, `takes_a_garbled_answer_for_no_evidence`, `takes_an_answer_with_another_id_for_no_evidence`, `takes_no_program_for_no_evidence` |
| a | `no_task_is_free_beside_a_failure` | `a_failure_frees_a_task` |
| a | `what_was_not_answered_is_called_so` | `not_answered_becomes_unread` (point 3) |
| After an answer, all is as before | `no_evidence_lets_a_prompt_go` | `no_evidence_holds_a_prompt` |
| b | `a_task_leaves_only_if_it_is_called_over` | `a_time_limit_drops_the_task`. That a damaged task never leaves is `a_broken_task_can_be_over` in `handoff-store.spock` |
| c | `what_comes_too_late_counts_for_nothing` | `the_next_question_gets_the_late_answer`, with two rules off. Each is enough alone: `without_the_ids_nothing_late_counts`, `in_a_run_that_goes_on_nothing_late_counts` |
| d | `only_what_a_person_agreed_to_is_run` | `runs_the_file_at_the_path`, `runs_what_was_put_in_place_of_the_copy`, `a_request_to_onod_sets_it`, `sets_it_where_no_password_is_asked`, `runs_what_another_project_has_approved`, `approves_the_file_as_it_is_by_then`, `removes_only_the_copy`, `runs_what_was_taken_back_with_another_project` |
| d | `only_a_whole_copy_is_run` | `looks_only_when_it_is_set` |
| `remove`, a file for each project | `what_is_approved_is_what_a_person_agreed_to` | `an_agent_can_remove_it`, `one_file_for_all_projects` |
| A fixed `PATH` | `nobody_else_chooses_what_it_calls` | `takes_the_path_of_the_person` |
| The digest that is shown | `the_tools_name_the_copy_that_answered` | `names_the_copy_that_is_approved_by_then` |
| A set copy | `a_set_alone_disturbs_nothing`, `set_again_mends_a_copy` | `copies_under_one_name`, `leaves_a_copy_that_is_there` |
| e | `every_fact_has_the_time_of_its_look` | `answers_from_memory`, `numbers_the_questions`, `notes_the_time_when_the_answer_is_there`, `notes_only_the_time_of_the_question`, `hands_on_an_empty_list` |
| Later millisecond | `no_answer_is_dropped_by_the_crate`, `nothing_counts_from_the_millisecond_of_the_record` | `asks_in_the_millisecond_of_the_record`, and `an_empty_list_counts_from_that_millisecond`, which lets a start go. With its times, an empty list that is too early does not: `an_empty_list_that_is_too_early_lets_nothing_go` |
| "Unknown" goes on | `only_a_failure_ends_a_run` | `an_unknown_ends_the_run` |
| A failure ends the run | `a_failure_ends_the_run` | `goes_on_after_a_failure`. It shows only that the rule is there |
| One run for a project | `one_runs_for_a_project` | `runs_a_project_twice_at_once`, `does_not_wait_for_the_end_of_the_program` |
| No limit for the machine, and no project waits for another | `a_sound_project_gets_its_answers` | `two_places_for_the_machine`, `a_busy_project_holds_up_the_line` |
| The lock | `no_hook_waits_for_a_run` | `runs_with_the_lock` |
| Limit of a call | `no_call_takes_longer_than_its_limit` | `the_limit_counts_from_the_start_of_the_program`, `waits_for_the_output_to_close` |
| It ends with its input | `no_program_is_left_over` | `a_program_outlives_its_onod`. A duty of the program |

Witnesses, each of which claims that something never happens and is refuted: `a_refusal_can_be_let_go`, `a_refusal_can_wait_for_an_answer`, `an_unknown_can_hold_a_taken_prompt` (the price of the stricter rule), `a_task_can_leave`, `an_answer_can_come_too_late`, `a_question_can_be_answered_twice`, `an_answer_can_follow_an_unknown`, `a_fact_can_be_beside_a_failure`, `a_program_can_run`, `a_copy_can_be_replaced_during_its_run`, `a_run_can_go_on_after_a_remove`, `an_earlier_build_can_go_on_answering`, `an_approved_copy_can_be_damaged`, `three_can_run_at_once`, `a_call_can_run_out_of_time_in_the_line`, `a_hook_can_be_answered_beside_a_run`, `an_orphan_can_be_beside_the_next_run`.

## What the RFD has to say

None of these is decided here.

1. **What does an empty list mean from a project that links the crate?** `onod` now hands on a "no evidence" with times. `ProductFacts::start` still says "empty if it has none", and that has no time. By "a look that counts" it would have to hold, and every such project would have to return a "no evidence" with its times. If it goes on counting, the crate cannot tell one that is too early. The models have only the way through `onod`.
2. **`remove` does not stop a run that is under way.** Its answers still count, since its copy was approved when it began (`a_run_can_go_on_after_a_remove`). "Then nothing is answered for this project" is true only of the calls after that.
3. **"Not answered" that becomes "unread" lets nothing go any more**, since both hold (`unread_holds_as_well`). The mutant breaks only the reason that the tools name. To let a start go, it takes the second fault as well (`not_answered_becomes_unread_and_is_let_go`). A drive that looks only at the holds will not notice the first one alone.
4. **After a new start of `onod`, two programs can run for one project for a moment**, also if both end with their input (`an_orphan_can_be_beside_the_next_run`). It does no harm by the RFD's own reasons. "One run at a time" is what one `onod` sees to.

## What was tried with the crate

By a test that is not kept, against `assess` as it is on `main`:

| Prompt | Evidence | Held today |
|---|---|---|
| Taken | Started, and not started | Yes |
| Taken | Only `Unread` | No |
| Refused | Started | Yes |
| Refused | Only `Unread`, or one that is too early | No |
| Refused | An empty list | No, and it gets the time of the record |

The second and fourth row are what the stricter rule changes. No code has it yet.

## What the models leave out

- Everything beyond the bounds: two questions, or three in `asking_three_questions`, and two lines from the program, for one call; two projects with two builds, and one command for each at a time; three calls.
- Whether what a program says is true. Only when it looked, and for which question. That it only reads, and that it takes a locator for a name, are promises of whoever writes it.
- A match in part, `agents_create` and starts by the product. Their rules are in `handoff-recovery.spock` and do not change.
- The five seconds for one question, and how long anything takes. In `Asking`, a limit can come at any time.
- The form of the lines, the environment but for the `PATH`, open files, the error output, the folder, the time of an approval, and `ono-offer` references, for which the project is not asked.
- That nobody exchanges a copy between the look and the start. The RFD says that a hostile process can (`a_copy_can_be_exchanged_after_the_look`).
- Drives. There is nothing to drive yet.

## How they were checked

With Spock v0.18.0, which `tools/spock/ensure-spock.mjs` pins:

```sh
SPOCK_MAX_MEMORY=16G heavy run --memory 16 -- node tools/spock/check.mjs specs/handoff-adapter.spock specs/handoff-answers.spock
```

Of the 77 new models, 11 are checked in full, 48 are controls and 18 are witnesses. The 25 that were in `handoff-answers.spock` before have the same results and numbers of states. Its 13 drives against the crate pass as before.

| | States | Depth |
|---|---|---|
| `approval` | 711,504 | 26 |
| `runs` | 135,864 | 20 |
| `runs_that_all_answer` | 26,736 | 14 |
| `runs_of_which_two_hang` | 205,920 | 20 |
| `runs_and_a_new_onod` | 711,504 | 20 |
| `asking` | 604,328 | 11 |
| `asking_three_questions` | 1,827,500 | 12 |
| `unread_holds_as_well` | 604,328 | 11 |
| `an_empty_list_that_is_too_early_lets_nothing_go` | 1,242,388 | 11 |
| `without_the_ids_nothing_late_counts` | 1,652,786 | 11 |
| `in_a_run_that_goes_on_nothing_late_counts` | 1,161,716 | 11 |
