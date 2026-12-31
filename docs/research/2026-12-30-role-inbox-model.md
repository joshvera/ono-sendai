# The model of a role's inbox

What [RFD 0017](../rfds/RFD0017-role-inbox.md) says of a role's inbox, as a model. There is no code yet. An earlier version was reviewed, and what changed since was not.

- Date: 2026-12-30
- [`specs/handoff-inbox.spock`](../../specs/handoff-inbox.spock). Its head has the first state, the steps, what a caller sees, the bounds and what is taken for granted
- Follows sections 2, 4, 5 and 9 of the RFD at `90e6899`. Compared with the code on `main` at `c95ed6c`. The code that is named below is the same at `90e6899`
- An earlier version, without section 9 and without what was tightened in section 2, was reviewed and approved. What it found is in the RFD now: damaged entries are put right, a digest is of all that was passed, there is an `answer`, and a role with open tasks is kept

**The rules hold within the bounds.** Two sentences of the RFD do not quite say what the rules do, and one refusal has to say more. They are under "What the RFD has to say".

## Where each rule is

"Control" is a model with one rule turned off, which has to break the invariant that its `expect` names. "Witness" is a model that claims that something never happens, and is refuted. The letters are those of the RFD's sections 4 and 9.

| | Invariant | Control |
|---|---|---|
| a | `nobody_writes_for_a_role_that_they_do_not_hold` | `believes_who_calls`, `believes_the_role_that_is_stated`, `writes_in_another_project`, `takes_an_ended_session_for_a_holder`, `takes_an_archived_session_for_a_holder`, `writes_in_an_archived_project`, `checks_first_and_commits_later` |
| a | `a_holder_writes_only_for_its_own_role` | `writes_for_the_other_role` |
| a | `a_task_is_offered_to_a_role_that_there_is` | `offers_to_a_made_up_role` |
| Rule 4 | `a_task_has_two_roles` | `offers_a_task_to_itself` |
| Rule 3 | `an_ended_session_gets_nothing` | `serves_an_ended_session` |
| b | `an_operation_has_one_effect` | `a_repeat_has_a_second_effect`, `each_kind_has_its_own_ids` |
| b | `a_repeat_gets_its_receipt` | `a_repeat_is_refused`, `a_repeat_is_refused_because_of_damage`, `a_repeat_is_refused_in_another_project`, `the_order_of_a_list_counts` |
| Rule 3 | `an_id_from_elsewhere_is_in_nobodys_way` | `a_record_uses_up_an_id`, `another_task_uses_up_an_id` |
| Rule 1 | `no_two_entries_have_one_digest` | `two_entries_share_a_digest` |
| c | `what_counts_was_stored` | `commits_before_the_entry_is_there`, `takes_a_damaged_entry_for_a_stored_one` |
| c | `what_is_damaged_shows` | `hides_what_is_damaged` |
| d | `an_inbox_shows_what_waits` | `lists_only_what_had_a_hint` |
| d | `an_inbox_shows_what_a_role_asked_for` | `hides_what_a_role_offered`, `hides_the_answers` |
| Rule 4 | `an_inbox_shows_what_was_closed_last` | `hides_what_was_closed` |
| Rule 4 | `a_newer_version_shows` | `a_result_hides_a_newer_version` |
| e | `nothing_holds_a_task` | `an_entry_alone_holds_the_task` |
| e | `one_damage_concerns_one_task` | `one_damaged_entry_fails_the_list`, `two_tasks_share_an_entry` |
| e | `no_hint_waits_for_a_person` | `a_lost_hint_waits_for_a_person` |
| Rule 4 | `every_role_concerned_gets_a_hint` | `hints_only_to_whose_turn_it_is`, `a_delivery_gives_no_hint` |
| f | `a_late_write_changes_nothing` | `ignores_the_head` |
| g | `nothing_open_is_only_said_if_it_is_so` | `says_nothing_is_open_without_a_connection` |
| h, m | `only_these_four_move_the_head` | `a_challenge_is_the_new_head`, `a_delivery_is_the_new_head` |
| h, m | `only_an_accept_takes_up_an_offer` | `an_answer_takes_up_a_newer_version` |
| h | `a_challenge_is_in_nobodys_way` | `a_challenge_makes_others_late` |
| i | `a_receipt_is_for_what_was_asked` | `any_text_gets_the_receipt`, `a_successor_gets_the_receipt`, `the_same_words_get_the_receipt`, `another_tool_gets_the_receipt`, `another_head_gets_the_receipt`, `another_target_gets_the_receipt`, `another_answer_gets_the_receipt`, `another_home_gets_the_receipt`, `takes_writes_without_a_connection`, `another_verdict_gets_the_receipt`, `another_delivery_gets_the_receipt` |
| j | `only_its_answer_ends_a_challenge` | `a_new_head_ends_every_challenge`, `anybody_answers_a_challenge`, `a_close_passes_over_a_challenge`, `answers_a_challenge_with_a_delivery` |
| Rule 4 | `only_open_challenges_are_named` | `answers_what_is_no_challenge`, `answers_a_challenge_again` |
| Rule 4 | `nothing_is_named_twice` | `takes_a_challenge_twice`, `takes_a_delivery_twice` |
| Rule 4 | `no_challenge_and_no_answer_is_questioned` | `questions_a_challenge` |
| k | `what_is_accepted_ends_by_a_result` | `a_close_takes_what_is_accepted`, `a_decline_takes_what_is_accepted` |
| h, k, m | `the_status_is_what_the_entries_say` | `an_amendment_undoes_the_accept` |
| k | `an_open_task_waits_for_one_role` | `what_came_back_waits_for_nobody` |
| k | `an_open_task_has_its_roles` | `deletes_the_role_that_a_task_is_for`, `deletes_the_role_that_offered`, `deletes_a_role_that_asks` |
| l | `a_result_is_for_the_accepted_offer` | `a_result_is_for_any_offer` |
| n | `only_these_end_a_delivery` | `a_new_head_ends_every_delivery`, `corrects_that_of_another`, `anybody_answers_a_delivery`, `answers_a_delivery_with_a_challenge` |
| n | `an_inbox_shows_what_was_delivered` | `hides_a_delivery` |
| o | `a_result_and_a_close_name_every_delivery` | `a_result_passes_over_a_delivery`, `a_close_passes_over_a_delivery` |
| Rule 3 | `only_open_deliveries_are_named` | `names_what_is_no_delivery`, `answers_a_delivery_again` |
| Rule 3 | `no_answer_is_for_both_kinds` | `answers_both_kinds_at_once` |
| Rule 3 | `a_delivery_is_for_an_offer_of_the_task` | `delivers_for_what_is_no_offer` |
| p | `only_a_session_of_the_project_delivers` | `believes_who_delivers`, `an_ended_session_delivers`, `an_archived_session_delivers`, `delivers_in_an_archived_project`, `delivers_from_another_project` |
| q | `nobody_delivers_too_often` | `counts_only_open_deliveries` |
| Rule 5 | `an_entry_is_read_if_it_is_committed` | `reads_what_only_the_store_has` |
| Rule 5 | `a_history_is_what_was_committed` | `forgets_a_closed_task` |
| Rule 5 | `nothing_is_certain_without_a_connection` | `is_certain_without_a_connection` |
| Rule 5 | `another_project_is_not_shown` | `shows_another_project` |

What the RFD wants to be reachable, and its scenarios:

| | Witness |
|---|---|
| 1 · Cold inbox | `an_inbox_can_be_cold` |
| 2 · Former holder, A → B → A | `a_former_research_can_be_refused`, `a_former_eng_can_be_refused`, `a_refusal_is_only_for_now`, `a_new_holder_can_find_what_was_just_accepted`, `a_decline_can_cross_an_accept` |
| 3 · False name | Only the controls under (a): nothing false is ever committed |
| 4 · Crash and lost reply | `a_first_receipt_can_come_after_the_role_moved`, `a_first_receipt_can_come_after_the_project_changed`, `a_new_research_can_be_refused`, `a_new_eng_can_be_refused`, `a_changed_repeat_can_be_refused`, `an_ended_session_can_be_refused_its_receipt`, `an_entry_can_be_left_over` |
| 5 · Amendment | `a_result_can_be_written_again`, `a_challenge_can_cross_an_amendment`, `an_amendment_can_cross_a_challenge`, `a_result_can_leave_a_newer_offer_waiting` |
| 6 · Vacant role, no connection | `an_offer_can_wait_for_a_first_holder`, `a_read_can_be_unverified`, `what_was_refused_offline_can_count` |
| 7 · Damaged entry | `a_damaged_task_can_be_beside_a_sound_one`, `a_repeat_can_put_an_entry_right`, `an_entry_can_be_lost_on_the_way` |
| 8 · Accepted | `a_task_can_go_from_hand_to_hand`, `a_close_can_be_held_up_by_a_challenge` |
| Challenges and answers | `an_answer_can_leave_a_newer_offer_waiting`, `an_entry_can_answer_two_roles`, `an_answer_can_be_found_after_a_close`, `a_close_can_be_held_up_by_an_answer` |
| 9 · Work for an older version | `a_result_can_follow_a_second_accept`, as far as the inbox knows of it |
| Closed tasks | `a_closed_task_can_be_off_the_list` |
| Section 9: the worker ends, and Eng is replaced | `a_new_holder_can_find_a_delivery` |
| A delivery and a result cross | `a_result_can_be_held_up_by_a_delivery`, `a_delivery_can_cross_a_result` |
| A delivery after the result, and two workers | `a_delivery_can_be_answered_after_a_result`, `two_workers_can_deliver` |
| A correction and an answer cross | `an_answer_can_cross_a_correction` |
| The other verdict under the same ID | `the_other_verdict_can_be_refused` |
| An open challenge and an open delivery | `a_challenge_and_a_delivery_can_be_answered` |
| A delivery for an offer that is not accepted any more | `a_delivery_can_be_for_an_older_offer` |
| A lost reply to a delivery | `a_delivery_can_be_repeated` |

## What the RFD has to say

Each has a history in the model. None of these is decided here.

1. **An answer can hold up a close too.** Eng declines, Research asks why, and then writes a close that names its own challenge. Before the close counts, Eng answers. The close names a challenge that is no longer open, and is refused, although the head is the same (`a_close_can_be_held_up_by_an_answer`). (h) says "except a close after a challenge", and rule 4 calls a challenge the only thing that can hold up a write. The refusal itself is right: Research should see the answer first. Only the two sentences are too narrow.
2. **"No connection" says nothing about an earlier attempt.** The write was committed, the reply was lost, the connection broke, and the repeat is refused. The entry counts (`what_was_refused_offline_can_count`). The refusal has to say that this is not known, or an agent writes the same again under a new ID. For a challenge that is a second one.
3. **The operation ID has to stay in the digest.** Two challenges with the same words to the same entry are otherwise one entry in the store, with one name, and an answer to one is an answer to both (`two_entries_share_a_digest`). The RFD has it so. It is easy to leave out, since the ID is looked up on its own.

Where the RFD is silent, the model has the choice that seemed to be meant:

- The check of the project comes before that of the role, and both after the operation ID. If the session has left the project it has no role there either (`refile` in `projects.ts`), so the order of these two only changes what the refusal says.
- A write that names a challenge which is addressed to another role is refused as a whole.
- Ended sessions are refused by `onod`. If the end comes while `ono-otp` is asked, the operation ID is still looked up first, and what was not committed is refused for the role.
- Whoever delivers while it holds a role is noted with that role, and anybody else as a worker. That decides nothing but whether the home role gets a hint.
- "The ten tasks closed last" are counted for each role, among those in which it had a part.

## What was compared with the code

| Taken for granted | Where |
|---|---|
| `ono-otp` takes one input after the other, and stores the state before a reply leaves | `Machine.apply` in `ono-worker/src/machine.ts` |
| What a replaced connection still says is dropped. So a call that is made again cannot be overtaken by its earlier self. Otherwise one that was refused could still count later | `webSocketMessage` and `#connect` in `account.ts` |
| Only a worker's current tab stands for it | `#workerOn` in `account.ts`, `workerOf` in `tabs.ts` |
| A session has one role at most in a project. **Not so any more since [RFD 0018](../rfds/RFD0018-who-holds-a-role.md)**: roles compose, and the model has that with `ROLES_COMPOSE` | `promote` in `roles.ts`, `assignRole` in `projects.ts` |
| After the end of its session, the orchestrator's role is vacant and a custom role still names it. Since RFD 0018 both are vacant, which the model has in it | `end` in `roles.ts` |
| A session that is being deleted is archived first, also with a custom role, and is live again if that fails | `remove` in `agents.ts`, `hostResult` in `host.ts` |
| A session that goes to another project loses its role in the same step, a custom one as well | `refile` in `projects.ts` |
| Archiving a project leaves its roles as they are | `update` in `projects.ts` |

Two things that the implementation should know:

- `applyRolePatch` refuses to delete a role only if it is bound. That it is kept for open tasks is new, and has to be looked at in the same step as the deletion.
- `ono-handoff` answers for no task if Git's list of packed refs is damaged. For the inbox that would be damage to every entry at once. The order still comes from `ono-otp`, so each task is listed, as damaged. The model has one damaged entry at a time.

## What the model leaves out

- Everything beyond its bounds. It is finite, and proves nothing of more sessions, roles, tasks or entries. `inbox` shows one or two closed tasks there, and not ten. A session delivers twice at most, and not ten times.
- How `onod` tells agents and processes apart, and all of the RFD's section 3. A caller is the main agent itself or it is not. The RFD wants a spec and a drive of their own for the word of the hooks and the origin of a conversation.
- That a new start names the accepted offer (RFD 0016, section 9). It changes nothing in the inbox, and belongs to the model of the records. So the chain from a result to the offer that was worked on is not here either, and scenario 9 shows only that the result has to name the second version.
- Git, the bytes of an entry, and that what is stored survives a failure of power. That a damaged object has to be replaced, and not only written again, is for the store's own tests.
- Requests with a field too many or too few.
- The handoff record of RFD 0016, except its operation IDs, and whether work was started. `Accepted` says who took up which version, and nothing more. So `a_task_can_go_from_hand_to_hand` shows scenario 8 only as far as the inbox knows of it.
- A second slow call. `ono-otp` takes one input after the other, so a slow call can only notice what was committed before it.
- Roles in the other project. It has one offer, which was simply made.
- How many entries are kept, and that anything ever happens.

## What a drive will need

- **The real `ono-otp`** (`transition`), with a new input for a commit that has its answer in the same step, and a query for the order. The driver plays the rest with the real commands: `projects_role`, `projects_orchestrate`, `projects_move`, `projects_update` (also to delete a role), `agents_delete` and the end of a session.
- **The real store**, on a repository for each walk. The driver changes or removes one object or ref, and a repeat has to put it right.
- **The real `onod`**, or the part of it that identifies, stores and asks. It has to be held at three places: before the entry is stored, after that, and between the commit and the reply. A real process as the caller, and one beside it, for `TheCaller`.
- The connection cut and made again through the real `account.ts`, so that a replaced socket is in it.
- To compare after each step: `Told` with the answer of the tool, `inbox`, `read_entry` and `read_task` with those of `inbox` and `read`, the hints, and the order in `ono-otp` with `entries`. A place in the model stands for a digest, and an operation's number for a string.
- Three roles, sessions without a role, a second project on the same machine, and lists of challenges and of deliveries in another order and with one twice.
- Narrower walks. Most walks through everything are over before anything is refused.
- Mutants for (a), (b), (c), (i) and (j) at least, and for (n), (o), (p) and (q) once there are deliveries. For (i) one for each field. The second effect of (b) shows only with a challenge, an answer or a delivery: for all other tools the head already refuses it.

## The Spock that checked it

| | |
|---|---|
| Source | `leostera/spock`, `main` at `2d8944f8b17f8a73e1452d1d0aaf399a62b6b33a`, a fresh clone without changes. It calls itself 0.21.0 |
| Toolchain | rustc 1.100.1 (`20ddd0171`), `aarch64-apple-darwin` |
| Build | `heavy run --memory 8 --cores 2 -- cargo build --release -p spock-cli --locked -j 2`, in its own `target` |
| SHA-256 of the binary | `80f7c21554e06f61b015183e2f96954ae4a44d8bf7824c73ed61ceadfcba7132`. Another build may give another one |

```sh
export SPOCK_BIN=/path/to/spock/target/release/spock SPOCK_MAX_MEMORY=16G
test "$(node tools/spock/ensure-spock.mjs)" = "$SPOCK_BIN" && shasum -a 256 "$SPOCK_BIN"
heavy run --memory 16 --cores 2 -- node tools/spock/check.mjs specs/handoff-inbox.spock
```

| | States | Depth |
|---|---|---|
| `agreement` | 1,112 | 6 |
| `longer` | 7,656 | 7 |
| `three_roles` | 16,093 | 8 |
| `crossing` | 11,614 | 11 |
| `operations` | 28,300 | 12 |
| `repeats` | 41,016 | 12 |
| `lists` | 29,896 | 14 |
| `wrong_names` | 7,341 | 11 |
| `families` | 30,690 | 15 |
| `either_offers` | 23,690 | 11 |
| `holders` | 75,900 | 15 |
| `archives` | 34,920 | 14 |
| `projects` | 32,079 | 16 |
| `roles_that_go` | 16,053 | 13 |
| `roles_that_go_meanwhile` | 33,225 | 16 |
| `damage` | 52,068 | 18 |
| `left_overs` | 5,122 | 14 |
| `reading` | 13,922 | 10 |
| `closing` | 178 | 7 |
| `offline` | 27,997 | 13 |
| `two_projects` | 6,685 | 11 |
| `deliveries` | 3,215 | 6 |
| `too_many` | 3,270 | 6 |
| `both_kinds` | 1,156 | 7 |
| `delivers_meanwhile` | 13,879 | 11 |
| `deliverers` | 7,418 | 11 |
| `deliveries_after_a_change` | 5,809 | 9 |
| `deliverers_archived` | 29,728 | 14 |
| `deliverers_elsewhere` | 23,102 | 16 |
| `delivers_again` | 38,761 | 12 |

These 30 were checked in full. The other 130 models, 89 controls and 41 witnesses, gave the counterexample that each expects. v0.18.0, which the repository pins, gave the same results and the same numbers, so CI needs no newer one. The whole file takes about a minute with two cores, and less than 1 GB.

What a witness shows was read in its history, and not only in its name. Seven first showed something else: for example, the "former holder" had never had the role that the refused write needed. They ask for more now.
