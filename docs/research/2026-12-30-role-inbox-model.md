# The model of a role's inbox

What [RFD 0017](../rfds/RFD0017-role-inbox.md) says of a role's inbox, as a model. There is no code yet, and the model was not reviewed.

- Date: 2026-12-30
- [`specs/handoff-inbox.spock`](../../specs/handoff-inbox.spock). Its head has the first state, the steps, what a caller sees, the bounds and what is taken for granted
- Follows sections 2, 4 and 5 of the RFD at `6b3513b`. Compared with the code on `main` at `c95ed6c`, which is the same at `6b3513b`

**The rules hold within the bounds, with one exception: (c) is not true as it is worded.** Five more points of the RFD are open or have a price that it does not name. They are under "What the RFD has to say".

## Where each rule is

"Control" is a model with one rule turned off, which has to break the invariant that its `expect` names. "Witness" is a model that claims that something never happens, and is refuted. The letters are those of the RFD's section 4.

| | Invariant | Control |
|---|---|---|
| a | `nobody_writes_for_a_role_that_they_do_not_hold` | `believes_who_calls`, `believes_the_role_that_is_stated`, `takes_an_ended_session_for_a_holder`, `takes_an_archived_session_for_a_holder`, `writes_in_an_archived_project`, `checks_first_and_commits_later` |
| a | `a_task_is_offered_to_a_role_that_there_is` | `offers_to_a_made_up_role` |
| b | `an_operation_has_one_effect` | `a_repeat_has_a_second_effect` |
| b | `a_repeat_gets_its_receipt` | `a_repeat_is_refused` |
| c | `what_counts_had_its_text` | `commits_before_the_text_is_there`, `takes_a_damaged_text_for_stored` |
| c | `what_is_damaged_shows` | `hides_what_is_damaged` |
| d | `a_connected_read_shows_what_waits` | `lists_only_what_had_a_hint` |
| e | `nothing_holds_a_task` | `a_text_alone_holds_the_task`, the first draft's admission |
| e | `one_damage_concerns_one_task` | `one_damaged_text_fails_the_list`, `two_tasks_share_a_text` |
| f | `a_late_write_changes_nothing` | `ignores_the_head`, `a_head_is_known_by_its_words` |
| g | `nothing_open_is_only_said_if_it_is_so` | `says_nothing_is_open_without_a_connection` |
| h | `a_challenge_moves_no_head` | `a_challenge_is_the_new_head` |
| h | `a_challenge_is_in_nobodys_way` | `a_challenge_makes_others_late` |
| i | `a_receipt_is_for_what_was_asked` | `any_text_gets_the_receipt`, `a_successor_gets_the_receipt`, `the_same_words_get_the_receipt` |
| j | `only_its_answer_ends_a_challenge` | `a_new_head_ends_every_challenge`, `anybody_answers_a_challenge`, `a_close_passes_over_a_challenge` |
| k | `what_is_accepted_ends_by_a_result` | `a_close_takes_what_is_accepted`, `a_decline_takes_what_is_accepted` |
| k | `the_status_is_what_the_entries_say` | `an_amendment_undoes_the_accept` |
| k | `an_open_task_is_on_one_list` | `what_came_back_is_on_no_list` |
| Rule 6 | `no_hint_waits_for_a_person` | `a_lost_hint_waits_for_a_person` |

What the RFD wants to be reachable, and its scenarios:

| | Witness |
|---|---|
| 1 · Cold inbox | `an_inbox_can_be_cold` |
| 2 · Former holder, A → B → A | `a_former_holder_can_be_refused`, `a_refusal_is_only_for_now`, `a_new_holder_can_find_what_was_just_accepted`, `a_decline_can_cross_an_accept` |
| 3 · False name | Only the controls under (a): nothing false is ever committed |
| 4 · Crash and lost reply | `a_first_receipt_can_come_after_the_role_moved`, `a_successor_can_be_refused`, `a_text_can_be_left_over` |
| 5 · Amendment | `a_result_can_be_written_again`, `a_challenge_can_cross_an_amendment`, `an_amendment_can_cross_a_challenge`, `a_result_can_name_an_older_offer` |
| 6 · Vacant role, no connection | `an_offer_can_wait_for_a_first_holder`, `a_read_can_be_unverified` |
| 7 · Damaged text | `a_damaged_task_can_be_beside_a_sound_one` |
| 8 · Accepted | `a_task_can_go_from_hand_to_hand`, `a_close_can_be_held_up_by_a_challenge` |

## What the RFD has to say

Each has a history in the model. Where the RFD is silent, the model has the choice that is named here, and **none of these is decided**.

1. **(c) cannot hold as it is worded.** `onod` stores the text, it is damaged, and `ono-otp` commits, since it knows nothing of texts (`a_text_can_be_lost_on_the_way`). What does hold is that the text was whole when `onod` asked for the commit. The invariant says that.
2. **A text that is there can be damaged, and rule 2 says that creating it again succeeds.** The text is stored, the call is cut, the text is damaged, the same call is made again. If `onod` takes "it is there" for "it is stored", an entry counts that never had a text (`takes_a_damaged_text_for_stored`). So the model has it look, and refuse. That has two prices:
   - An entry was committed, the reply was lost, and the text is damaged. The repeat is refused and gets no first receipt, against rule 3 (`damage_can_hide_a_receipt`).
   - A write that nobody has can not be sent again as it is (`a_damaged_text_can_be_in_the_way`).

   If storing the same text again put a damaged one right, neither would happen, and the task would be whole again (`repairs`). The RFD says that a text is only ever created.
3. **"Digest" has to be of the whole write**: task, kind, head, the entries that it names, and the words. If it is of the words alone,
   - an amendment under a used ID gets the receipt of the first offer (`the_same_words_get_the_receipt`)
   - one damaged text concerns two tasks (`two_tasks_share_a_text`)
   - and if a head is known by its digest, a write against the first of two offers with the same words counts after the second (`a_head_is_known_by_its_words`). With a digest of the whole write that is safe (`heads_by_digest`), and so is a place in the order.
4. **Rule 1 lists too little for `ono-otp` to keep.** The checks also need the two roles of the task, the entry that a challenge questions, the challenges that an entry answers, and the offer that a result names. The model has them all in the entry.
5. **A role can not answer a challenge without doing something else.**
   - Eng accepts, Research amends, and then asks why Eng accepted. Eng can answer only with an accept, which takes up the newer version, or with a result (`an_answer_can_take_up_a_newer_version`).
   - The result has come, and Eng questions the offer. Research can answer only with a new offer, which opens the task again, or close (`an_answer_can_open_the_task_again`).
   - The role that asked gets no hint of the answer, and nothing is on its list (`an_answer_can_go_unheard`). It is the same with an accept.
6. **An accepted task can be nobody's.** Eng accepts, the role becomes vacant, and somebody deletes it from the project, which `applyRolePatch` allows. The task is on the list of a role that nobody can be given, and Research cannot close it (`an_accepted_task_can_be_nobodys`). It goes on once a role of that name is defined again.

Smaller ones, where the model has a choice that seemed to be meant:

- An entry that names a challenge which is addressed to another role is refused, and not taken without that answer.
- A result can name a version that nobody accepted (`a_result_can_name_what_nobody_accepted`).
- A new offer to a role that the project does not define is refused. Rule 2 speaks only of the writer's role.
- "You do not have the role" is only for now. The very same call counts once the session has the role again and the head is the same (`a_refusal_is_only_for_now`).
- A damaged text does not stop anybody from writing on that task. In `ono-handoff`, damage does.

## What was compared with the code

| Taken for granted | Where |
|---|---|
| `ono-otp` takes one input after the other, and stores the state before a reply leaves | `Machine.apply` in `ono-worker/src/machine.ts` |
| What a replaced connection still says is dropped. So a call that is made again cannot be overtaken by its earlier self. Otherwise one that was refused could still count later | `webSocketMessage` and `#connect` in `account.ts` |
| Only a worker's current tab stands for it | `#workerOn` in `account.ts`, `workerOf` in `tabs.ts` |
| A session has one role at most in a project | `promote` in `roles.ts`, `assignRole` in `projects.ts` |
| After the end of its session, the orchestrator's role is vacant and a custom role still names it | `end` in `roles.ts` |
| A session that is being deleted is archived first, also with a custom role, and is live again if that fails | `remove` in `agents.ts`, `hostResult` in `host.ts` |
| Archiving a project leaves its roles as they are | `update` in `projects.ts` |

Three things that the implementation should know:

- **A hint must not be an ordinary wake.** `giveUp` in `wakes.ts` puts a wake that was given up on twice into `unresolved`. That is the control `a_lost_hint_waits_for_a_person`.
- `whose` in `report.rs` refuses a caller whose session has ended. With that rule a session never gets its receipt after its end, though rule 3 allows it. The model allows it too.
- `ono-handoff` answers for no task if Git's list of packed refs is damaged. For the inbox that would be damage to every text at once. The order still comes from `ono-otp`, so each task is listed, as damaged. The model has one damaged text at a time.

## What the model leaves out

- Everything beyond its bounds. It is finite, and proves nothing of more sessions, tasks or entries.
- How `onod` tells processes apart, and all of the RFD's section 3. A caller is the agent itself or it is not.
- Git, the bytes of a text, and that what is stored survives a failure of power.
- The handoff record of RFD 0016, and whether work was started. `Accepted` says who took up which version, and nothing more. So `a_task_can_go_from_hand_to_hand` shows scenario 8 only as far as the inbox knows of it. That the new holder asks first, and holds the task if a question stays open, is not checked here.
- `handoff_read`, which gives one entry to any session of the project.
- A second slow call. `ono-otp` takes one input after the other, so a slow call can only notice what was committed before it.
- The same task name in two projects. A call has to name the project. If `ono-otp` took the project from the session, a repeat after the session was moved would be a new offer in the other one.
- How many entries are kept, and that anything ever happens.

## What a drive will need

- **The real `ono-otp`** (`transition`), with a new input for a commit that has its answer in the same step, and a query for the order. The driver plays the roles with the real commands: `projects_role`, `projects_orchestrate`, `projects_update`, `agents_delete` and the end of a session.
- **The real store**, on a repository for each walk. The driver removes or changes one object or ref.
- **The real `onod`**, or the part of it that identifies, stores and asks. It has to be held at three places: before the text is stored, after that, and between the commit and the reply. A real process as the caller, below a tab's root process and beside it, for `TheCaller`.
- The connection cut and made again through the real `account.ts`, so that a replaced socket is in it.
- To compare after each step: `Told` with the answer of the tool, `read` with that of `handoff_open`, and the order in `ono-otp` with `entries`. An operation's number stands for a string, and a place for whatever names an entry.
- Narrower walks. Most walks through everything are over before anything is refused.
- Mutants for (a), (b), (c) and (j) at least. The one for (b) shows only with a challenge: for all other kinds the head already refuses the second effect.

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
| `agreement` | 6,415 | 7 |
| `crossing` | 171,723 | 15 |
| `operations` | 204,892 | 12 |
| `either_offers` | 22,308 | 12 |
| `holders` | 67,732 | 15 |
| `archives` | 34,584 | 14 |
| `roles_that_go` | 29,975 | 17 |
| `damage` | 156,240 | 19 |
| `repairs` | 141,180 | 18 |
| `left_overs` | 4,834 | 14 |
| `reading` | 12,656 | 10 |
| `heads_by_digest` | 11,043 | 12 |

These 12 were checked in full, with nothing left unchecked. The other 57 models, 32 controls and 25 witnesses, gave the counterexample that each expects, and each of these histories was read. v0.18.0, which the repository pins, gave the same results and the same numbers, so CI needs no newer one. The whole file takes about 15 seconds and less than 1 GB.

`crossing` had one challenge at first. Then `a_repeat_has_a_second_effect` held, since a challenge is the only write that the head does not stop from counting twice, and there was no room for a second one.
