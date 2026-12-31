# The model of when a handoff record counts

[Section 9 of RFD 0016](../rfds/RFD0016-handoffs.md#9-amendment-when-a-record-counts) as a model: [`specs/handoff-record-commit.spock`](../../specs/handoff-record-commit.spock). What was probed first, what each rule and control showed, and every counterexample.

- Date: 2026-12-30, finished on 2026-12-31
- It follows section 9 as on `main` at `bdcd038`. That text has the check of the offer in step 5, and what this model found in the wording: a refusal is only for now, the operation is compared too, and (d), (e) and (i) say what they leave out
- There is no code of section 9 yet, so nothing here is held to any

## Probed first

What the model takes from what is there today, asked of the real `GitStore` with real repositories and of the real `ono-otp`. The probes were throwaway programs outside the repository.

| What the model assumes | What was seen |
|---|---|
| A request can be stored beside the tasks | A ref outside `refs/ono-handoff/v1/` was made once. It moved no tip, and `tasks()` did not list it. **To make it again fails with 128**, as for every ref, so "stored already" has to be looked up |
| To finish twice changes nothing | The same request got the same receipt, and one that came after a later revision got its own receipt and left the tip where it was |
| A revision that is lost comes back as it was | With the ref set back by one, the same request gave the same position again |
| Two behind is not finished | With the ref set back by two, the later request was refused as `Lost` |
| A wake is not enough | With a wake of revision 2, `read` gave revision 3 |
| The crate does not check the owner | A second revision with another owner was published |
| The digest of a record says nothing of the operation | The same contents by another operation gave the same digest at another position. A read with a wake of the first one passed. The first request was then `Stale`, and one that continued it `Diverged` |
| A lock stops writes and no reads | `publish` said `NotPublished`, and `read` still gave the tip |
| A commit is one step | `transition` in `ono-otp` is pure. A refused input gave no state, and `Store.commit` in `ono-worker` writes a state in one transaction (read, not probed) |
| "Holds the role" is more than the binding | A role that the project defines still named its session after that had ended, and after it was archived. The bindings of an archived project stayed too. The orchestrator's role became vacant |
| A successor is another session | After `restart` the role was held by a session with another ID |

## What holds

Every run below visited all states of its model, and all rules held in each. The offers and rule (l) have models of their own, further down. Two rules are not in the section: the local ref never goes back, and nobody is sent back to step 2 twice unless `ono-otp` went back.

| Model | What it adds | States | Depth |
|---|---|---|---|
| `records` | A healthy day, without late commits | 2,004,974 | 49 |
| `late_commits` | A commit that arrives when its caller is gone. No readers | 3,475,991 | 50 |
| `late_commits_and_two_readers` | The same with two readers, and one ID | 184,442 | 43 |
| `with_a_former_holder_that_ends` | A session ends | 692,919 | 45 |
| `offline` | The connection goes and comes | 344,986 | 44 |
| `locks` | A lock stays in the store | 200,052 | 43 |
| `two_roles` | A second role | 719,101 | 42 |
| `two_texts` | The same operation with another text | 368,610 | 41 |
| `two_tabs` | A session goes on in another tab | 266,386 | 39 |
| `three_revisions` | A third revision | 2,205,425 | 51 |
| `three_callers` | A third caller | 1,002,774 | 45 |
| `the_head_goes_back` | `ono-otp` goes back | 1,346,334 | 54 |
| `the_store_goes_back` | The store goes back, by one or two | 506,472 | 44 |
| `a_request_is_lost` | A stored request is lost | 1,008,891 | 50 |
| `written_past_the_tools` | Somebody writes past the tools | 593,613 | 43 |
| `two_tasks` | Two tasks, of one revision | 1,409,276 | 48 |
| `two_tasks_and_trouble` | The same, and somebody writes past the tools | 696,672 | 42 |

A model has two sessions, two callers and two revisions if it does not say otherwise. `records`, `late_commits` and `three_revisions` have two IDs for the operations of each session, the others one. The bounds that keep them small are in the spec: how many calls only read, how many stored requests lie about, and how many commits are under way for nobody.

- **`records` with a late commit and two readers together was not finished.** It ran out of 16 GB after 9.1 million states and 39 steps, with nothing broken up to there. That was before the rules were made stricter (below), and was not run again. `late_commits` and `late_commits_and_two_readers` have the two parts, the second with one ID only.
- Each kind of trouble happens once in a run, and in a model of its own. Only `both_go_back` has two.
- "Try again, three times at most" and "not verified after the second look" are one step here: a call may give up at any time. So nothing here says that a call ever ends.

## What each control breaks

One rule is off in each. The control fails for the rule in the second column. Then the other rules were checked against the same control, one by one if any of them broke, and the last column has those that break too. That was a run of its own, and is not in the spec.

| Control | Breaks | In steps | Breaks as well |
|---|---|---|---|
| `checks_the_role_before_the_commit` | (a) | 8 | nothing |
| `takes_an_ended_session_for_the_holder` | (a) | 8 | nothing |
| `commits_before_the_request_is_durable` | (b) | 7 | (k) |
| `publishes_before_the_commit` | (c) | 5 | (k) |
| `takes_the_head_for_a_wake` | (c), a read shows only the head | 4 | (e), sent back twice |
| `compares_only_the_records` | (c), a read shows only the head | 11 | (e) |
| `reads_without_the_head` | (d) | 10 | (c), a read shows only the head |
| `answers_after_the_commit` | (e) | 7 | nothing |
| `a_successor_gets_the_receipt` | (e) | 12 | (c), a read shows only the head |
| `judges_without_comparing` | (e) | 5 | sent back twice |
| `judges_by_a_new_look` | (e) | 5 | nothing |
| `finishes_with_a_new_request` | (f) | 12 | (c), (k) |
| `one_held_task_fails_the_list` | (g) | 4 | nothing |
| `commits_on_any_head` | (h) | 13 | (c), (d), (k) |
| `takes_the_owner_of_the_request` | (i) | 15 | nothing |
| `calls_an_unverified_read_empty` | (j) | 2 | (c), a read shows only the head, (d) |
| `does_not_ask_for_the_head_again` | (k) | 11 | nothing |
| `deletes_a_request_that_is_not_the_head` | (k) | 19 | nothing |
| `a_late_finish_holds_the_task` | (k) | 24 | the ref never goes back |
| `a_lock_holds_the_task` | (k) | 8 | nothing |
| `a_late_finish_moves_the_ref_back` | the ref never goes back | 16 | nothing |

All pairs were run to the end. For the other rules, `commits_on_any_head` had one ID, no vacant role and no request left over, since the full bounds do not end in a minute.

`a_late_finish_moves_the_ref_back` is not among the mutants of the section. It is the same rule as in `a_late_finish_holds_the_task`, seen at the step itself.

`compares_only_the_records` shows why revision and record are not enough to compare the store with the head, and the operation is needed too. Somebody can write the same record past the tools with another operation, and **the digest of the record is the same then**, as the probe shows.

### Rules after a fault

A review found that four rules were switched off for the rest of a run once something had gone wrong. They are narrower now:

| Rule | What it leaves out |
|---|---|
| (c), the store has only what was committed | A task where somebody wrote past the tools, or where `ono-otp` went back |
| (e) | Nothing. A receipt is held against what this very call has found in its last look at the store, or has put there |
| (f) | For the store, a task where somebody wrote past the tools. For the head, nothing |
| Sent back twice | A run in which `ono-otp` went back |

All models hold with that. To see that the rules work after a fault, four controls were run again outside the spec, and only what broke after the fault was counted. Each broke its rule there:

| A rule off | After the store went back | After a request was lost | After `ono-otp` went back |
|---|---|---|---|
| `ANSWERS_ONCE_IT_IS_IN_THE_STORE`, (e) | 18 steps | 8 steps | 14 steps |
| `COMMITS_BEFORE_IT_PUBLISHES`, (c) | 11 steps | 7 steps | left out |
| `FINISHES_THE_SAME_REQUEST`, (f) | 14 steps | 13 steps | 13 steps |
| `COMPARES_BEFORE_IT_JUDGES`, sent back twice | 18 steps | 17 steps | left out |

## More than holds

Five claims that are too strong. Each is a model in the spec that has to fail, so that nobody makes the claim later.

1. **"A receipt is for a record that is in the store now"** (`a_receipt_for_what_has_just_been_lost`, 13 steps). A call reads the store and finds its record. The store loses it. The call answers with a receipt. No order of the steps avoids that. (e) read like this claim. It now says "that this call has read in the store or put there", as the rule in the spec does. The next call mends the loss (`a_loss_is_mended`) or holds the task (`a_loss_is_noticed`).
2. **"The owner of a task never changes, whatever happens"** (`another_owner_after_ono_went_back`, 16 steps). Two sessions, or one with two roles, have both passed step 4 for a first revision. The one of the lead is committed and published. `ono-otp` goes back to no head. Then the other commit arrives, finds no head, and the critic owns the task. The store has the lead's record, so the next call finds the task held. (i) had no exception. It now says "as long as `ono-otp` does not forget its head".
3. **"What was refused at step 5 is never committed"** (`a_refused_request_can_still_come`, 13 steps, and `a_refused_start_can_still_come`, 15 steps, for the offer). The same request is under way twice. The first is refused, and **the caller is told so and sends nothing more**. The role comes back, or the offer is accepted, and the second arrives and is committed. (a) and (l) hold, since all is right at that step. The section had only the case in which the answer is lost and the caller sends the request again. It now has this one too: a call that still waits can get the receipt, though another call of the same request was told "refused".
4. **"A read misses nothing, even if both sides lose the same record"** (`both_go_back`, 13 steps). This contradicts nothing: the section says that one side at most goes back in a run, and that (d) and (e) do not cover both. The model confirms that the limit is needed.
5. **(d) without its exception** (`a_read_misses_what_ono_forgot`, 11 steps). A record is committed, a read begins, `ono-otp` forgets the record before step 6, and the read says that there is nothing. The section has the exception, "a record that `ono-otp` forgot before it was in the store", and now adds that it holds for a read that was under way by then, which is this case. `ono_goes_back_before_the_record_is_stored` is the other side of it: the writer still gets its receipt.

So 1 to 3 were gaps in the wording, and 4 and 5 are limits that it had. No counterexample was found to the steps of the section themselves.

## What can be reached

A rule that never meets its case proves nothing. Each line is a claim that this never happens, and the shortest run that refutes it.

| Witness | In steps |
|---|---|
| `a_new_holder_is_shown_everything` | 19 |
| `there_can_be_nothing` | 3 |
| `a_last_revision_gets_its_receipt` | 23 |
| `cut_after_the_request_is_stored` | 6 |
| `cut_after_the_commit` | 8 |
| `a_receipt_comes_after_others_went_on` | 18 |
| `a_successor_finishes` | 12 |
| `two_finish_at_once` | 15 |
| `a_former_holder_is_refused_after_step_4` | 6 |
| `a_role_comes_back` | 24 |
| `a_commit_finds_another_head` | 13 |
| `a_commit_arrives_beside_another_write` | 9 |
| `a_commit_is_repeated` | 13 |
| `a_reader_finishes_what_others_continued` | 20 |
| `an_id_is_used_by_two_sessions` | 16 |
| `one_commit_between_two_looks` | 12 |
| `two_commits_between_two_looks` | 18 |
| `a_receipt_reaches_another_tab` | 13 |
| `a_request_names_another_owner` | 14 |
| `a_loss_is_mended` | 21 |
| `a_loss_is_noticed` | 17 |
| `a_repeat_is_held_after_ono_went_back` | 13 |
| `ono_goes_back_before_the_record_is_stored` | 9 |
| `a_record_past_the_tools_is_noticed` | 5 |
| `somebody_writes_between_steps_2_and_3` | 4 |
| `a_read_stays_unverified_offline` | 3 |
| `a_commit_waits_for_the_store` | 8 |
| `a_task_goes_on_beside_a_held_one` | 9 |

## Step 5 also checks the offer

A record brings no new ordinary start, or one that names an offer, or one that names none. The inbox of a task changes at any time by steps of its own: a first offer, a newer version that leaves or clears the accepted one, an acceptance, the end. If `ono-otp` goes back, the inbox goes back with the head, and only then.

**Rule (l)**: a committed record that brings a start names the offer that was accepted at that step, or none if the task was not in the inbox, and none is committed for a closed task. It held in all states of these, with all other rules:

| Model | What it has | States | Depth |
|---|---|---|---|
| `offers` | One session, one revision, two versions, late commits | 2,067,086 | 48 |
| `offers_and_two_sessions` | Two sessions, one revision, one version | 1,027,830 | 37 |
| `offers_and_two_revisions` | One session with one call at a time, two revisions, two versions, late commits | 519,047 | 34 |
| `offers_and_ono_goes_back` | One session, one revision, two versions, and `ono-otp` goes back | 3,105,134 | 42 |

| Control or witness | What it shows | In steps |
|---|---|---|
| `looks_at_the_inbox_before_the_commit` | Control: breaks (l) | 8 |
| `takes_any_offer_that_was_accepted_once` | Control: breaks (l) | 10 |
| `a_start_is_refused_for_a_first_offer` | Between the steps 4 and 5 the task is offered for the first time | 8 |
| `a_start_is_refused_for_a_newer_offer` | The same, and a newer version is accepted | 10 |
| `a_start_is_refused_for_a_closed_task` | The same, and the task is closed | 9 |
| `a_repeat_comes_after_a_newer_offer` | A repeat gets its first receipt, although a newer version is accepted | 16 |
| `a_refused_start_gets_its_receipt_later` | Refused while its version waits, the answer lost, the version accepted, committed once | 19 |
| `a_head_does_not_fit_twice` | Step 5 finds another head a second time | 26 |

The two controls break (l) and no other rule: each of the others was checked against them, in all states.

- **An answer "refused" for the offer is only for now, like the one for the role** (claim 3 above). In `a_refused_start_gets_its_receipt_later` the request is refused while its version only waits, and nobody hears of it. Then the version is accepted, and the same request is committed once. That is what the section says.
- **"Not verified, since the head did not fit a second time" needs `ono-otp` to go back.** With other writers alone, a lost request, a store that went back or a record past the tools, no call came there. So "once" costs nothing on a healthy day.
- **(l) is not "no offer is started twice".** Two operations, one after the other, can both name the offer that is accepted. The section does not claim more, and neither does the model.
- Not in it: late starts, a reference to an offer in a record without a start, and what the refusal tells the caller. Two versions of an offer at most, one session in three of the four models, and no reader beside them. Two sessions with two versions were checked once outside the spec, without late commits: 7,279,005 states, and every rule held as it was before the review. With late commits that did not fit into 16 GB, and neither did two callers with two revisions, or `ono-otp` going back with a late commit.

## The versions of Spock

- `tools/spock/ensure-spock.mjs` takes the release v0.18.0. The brief asked for `9784224fdf4fd72933bd4075d03534c3e40c3e04`, which calls itself 0.21.0 and is 1041 commits further. The pin of the repository was not changed.
- Both checked the same file and gave the same outcome for all 84 models. For the 21 that are checked in full, states and depth were the same too.
- `node tools/spock/check.mjs specs/handoff-record-commit.spock` checks all models. **It has no drive to run**, and says nothing of that: a drive runs only for a file that `tools/spock/discover.mjs` names.

## Not in the model

- Whether a call ever ends, and how often it tries again
- What is inside `publish` and inside the transition of `ono-otp`, and damage that Git can see
- What a former holder does with a receipt that it got in time
- How `onod` finds the caller's tab
- An archived project, which is for a commit the same as a session that has ended
- Two kinds of trouble in one run, but for `both_go_back`
