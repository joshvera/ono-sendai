# The models of a handoff, for review

This is what has to be reviewed before `crates/ono-handoff` gets its store and `assess`. So far the crate has only types, the names of refs and fixtures, so **nothing here says that any code conforms**.

- Date: 2026-12-30
- [`specs/handoff-recovery.spock`](../../specs/handoff-recovery.spock): what a new holder may conclude from the answers. `facts::assess`
- [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock): which answers count, and what each proves of which moment. `facts::Observed` and `facts::assess`
- [`specs/handoff-store.spock`](../../specs/handoff-store.spock): who may add a revision, and which items are pending. `store::Store` and `pending::rebuild`
- The head of each file has the first state, the steps, what a caller sees, the bounds and what is taken for granted
- What was probed first: [ono](2026-12-30-what-ono-answers-a-new-holder.md) and [Git](2026-12-30-git-as-a-store.md)

## Where each case is

"Control" is a model with one rule turned off. It has to break the rule that is named in its `expect`, and an error or a timeout does not count. "Witness" is a model that claims that something never happens, and is refuted.

| Case | Model | Control | Witness |
|---|---|---|---|
| A commit is written before the ref moves | `store` | `the_ref_moves_before_the_commit_is_there`, `takes_any_commit_for_a_publication` | `a_commit_can_stay_without_a_ref` |
| A stale writer against the winner, an ignored predecessor | `store` | `git_replaces_what_is_there`, `a_stale_request_is_published_all_the_same`, `a_stale_writer_goes_on_from_the_new_tip` | `a_commit_can_stay_without_a_ref` |
| Lost replies, and a retry beside a git that is still at work | `store` | `does_not_look_for_the_operation` | `a_receipt_can_come_later`, `what_was_not_published_can_still_come` |
| An operation ID that is used again | `contents` | `any_contents_get_the_receipt` | `an_operation_can_be_asked_for_twice` |
| Starts that are added later | `later_starts` | `a_start_can_be_left_out`, `a_start_can_be_rewritten`, `a_start_can_be_moved`, `a_start_can_come_late` | `starts_can_be_added_later` |
| Damage and loss | `trouble`, `pending` | `does_not_heed_the_wake`, `heeds_only_one_wake`, `falls_back_to_what_is_whole`, `leaves_a_broken_item_out`, `a_broken_item_can_be_over` | `a_loss_can_be_noticed`, `another_history_can_be_noticed` |
| A late wake | `pending` | `reads_what_the_wake_names` | |
| The cache is lost | `pending` | `the_view_is_what_was_noted` | |
| Whether an item is over | `pending` | `takes_silence_for_over`, `an_old_word_counts`, `lists_what_is_over` | |
| Two independent items | `two_items`, `two_items_and_damage`, `pending_of_two` | `two_items_share_a_ref`, `one_broken_item_holds_all` | `two_items_can_move_at_once`, `an_item_goes_on_beside_a_broken_one`, `an_item_goes_on_beside_a_locked_one` |
| Cancelled | `recovery` | `takes_cancelled_for_not_started`, `takes_it_so_for_one_session`, `a_cancelled_prompt_is_done_twice`, `lets_go_what_was_cancelled` | `a_cancelled_prompt_was_never_typed`, `a_cancelled_prompt_ran_after_the_role_moved`, `a_cancelled_prompt_ran_after_a_person_decided`, `a_cancelled_prompt_ran_and_nobody_cancelled_it`, `a_cancelled_prompt_can_be_resolved`, `a_cancelled_prompt_can_be_proved` |
| `failed` with `unknown`, after a person said "read" | `recovery` | `takes_an_unknown_end_for_taken` | `an_unknown_end_was_never_taken`, `an_unknown_end_was_taken` |
| Refused as busy | `recovery` | `trusts_every_host`, `a_word_for_another_host_counts`, `lets_go_what_any_host_refused`, `lets_a_refusal_with_a_receipt_go` | `a_prompt_can_be_refused` |
| ono can still deliver it | `recovery` | `lets_go_what_is_queued`, `lets_go_what_is_unconfirmed`, `lets_go_what_is_not_linked`, `lets_go_what_is_not_found`, `lets_go_what_nobody_asked_about`, `a_proof_lets_an_open_delivery_go` | `a_prompt_that_is_not_found_can_still_come`, `two_sessions_can_take_it` |
| A false "not started", a duplicate effect | `recovery` | `takes_not_found_for_not_started`, `ignores_what_speaks_against_it`, `starts_again_what_is_unknown`; in the store `an_operation_can_take_effect_twice` | `a_taken_prompt_can_be_without_its_work` |
| A false "started" or "taken" | `recovery` | `ignores_the_error_code`, `takes_a_match_in_part_for_a_start`, `ignores_what_speaks_for_it` | |
| Evidence that contradicts itself, and no holder | `recovery` | `lets_a_contradiction_go`, `lets_go_what_is_unknown`, `goes_on_without_a_holder` | |
| The role moves, and comes back | `recovery` | | `the_falsifier`, `a_role_can_come_back` |
| Starts by `agents_create` and by the product | `recovery_without_a_prompt` | `a_create_goes_on_without_a_proof`, `a_match_in_part_proves_a_create`, `ignores_what_speaks_against_a_job` | `a_start_by_the_product_can_be_resolved`, `a_create_can_be_proved` |
| Who has the role | `who_has_the_role` | `takes_the_requested_session_for_the_holder`, `takes_an_ended_session_for_the_holder`, `looks_at_the_holder_too_early`, `takes_the_time_of_the_later_answer`, `takes_an_old_answer_for_the_holder`, `takes_an_answer_of_the_same_millisecond` | `a_holder_can_be_found`, `a_holder_can_lose_the_role_since` |
| One look, and earlier and later moments | `one_look` | `takes_an_old_look_for_a_new_one`, `takes_a_failed_look_for_a_missing_content`, `takes_what_can_change_for_the_moment_of_the_answer`, `takes_a_later_answer_for_an_earlier_moment`, `takes_an_answer_for_all_of_its_millisecond` | `a_content_can_be_found`, `a_content_can_change_since`, `a_later_moment_can_be_known` |

The controls that break a rule with nearly the same words (`lets_go_what_is_unknown`, `lets_go_what_was_cancelled`, `lets_a_contradiction_go`, `lets_a_refusal_with_a_receipt_go`, `goes_on_without_a_holder`, `lists_what_is_over`), show only that the rule is there. They show no harm that would come without it.

## What to look at in the interface

- `PublishError::NotPublished` is only for now. If an earlier try of the same request was cut off, its git can still move the ref, also after a second try had a git of its own that failed (`what_was_not_published_can_still_come`). `Stale`, `OperationReused` and the four about starts are final.
- Each start has two outcomes, and neither changes the other: `PromptFact` by ono, `ActionFact` by the product. "Cancelled" is unknown for every prompt, and so is "failed" with "unknown".
- Whether a start holds its item is a third question. A prompt holds it until ono says something that excludes another delivery, whatever the product has proved. "Not found" excludes nothing.
- The witnesses `a_cancelled_prompt_was_never_typed` and `a_cancelled_prompt_ran_…` have the same `found`, to the last field. So do `an_unknown_end_was_never_taken` and `an_unknown_end_was_taken`.
- `busy` is unknown unless somebody vouches for the machine that this very prompt went to (`facts::Busy`).
- A fact has a span and no moment. For the holder it is that of the answer about the project, and not of the later one.
- A wake has the digest of its record. With only the revision, another history of the same length would pass (`another_history_can_be_noticed`). A reader heeds every wake that it has: after a loss, an old one can be the only one that shows it.
- The product has to say whether the work on an item is over (`ProductFacts::work`). If it does not know, or said it before the list was begun, the item stays pending. If the item is broken, it stays as well.

## Rules that nobody has decided yet

For each, the models have the strictest one that is safe.

1. **A start with a proof is still held while ono can deliver the prompt, or nobody can tell.** Otherwise the new holder can get a second copy just after it was told that nothing is left to clear up (`a_proof_lets_an_open_delivery_go`). The price: with an agent that was erased, or that ended while the prompt was unconfirmed, it is held for good (`a_proved_start_can_stay_held_once_a_is_erased`, `a_proved_start_can_stay_held_once_a_has_ended`).
2. **A start by `agents_create` is cleared only by a proof that it was started.** The price: one that never opened an agent is held for good (`a_create_can_stay_held`), unless ono shows its key.
3. **A new start is against the revision that brings it, and all earlier ones come before it, unchanged and in their order.** The price: a start that somebody forgot to note cannot be noted later as what it was.
4. **"Busy" is vouched for once for each start.** For each machine would do as well, if a record named the machine.
5. **`not_linked` holds, even with a proof.** ono does not send such a prompt again. The only harm that the models show in letting it go is a copy that was sent to another session before (`lets_go_what_is_not_linked`), and that can be so after "taken" as well. But this reply can still change, and "taken" cannot.
6. **"Failed" with "unknown" is always unknown**, also if ono's text has an `[ono record]` line, which it has only for a linked turn. If ono said so in its answer, this could be "taken".
7. **An answer that was asked for in the millisecond in which the record was read does not count.** The price: a caller that is so fast asks again.

## Known limits, each shown by a model

- `a_loss_that_nobody_speaks_of`: a power failure takes back the last revision, and the caller has no wake. What is left is a sound history, and is read as the latest.
- `a_lost_record_can_come_back`: the same record is published again by another operation, and no wake tells the two apart. Nothing is lost by it.
- `a_second_copy_can_come_after_that`: ono sent the prompt to A and to B, and B has it. The answer is "taken", or "failed" with "unknown" once B has ended, and the copy for A can still be typed. No reply shows that there were two.

## What the models leave out

- Everything beyond their bounds. They are finite, and prove nothing of longer histories, more writers or more items.
- Git itself: that a ref moves in one step, that a commit is on the disk before that, and that every kind of damage is noticed. Here they are assumptions. Drives and tests with real repositories have to support them, and cannot prove them.
- The names of refs, the bytes of records, digests, and whether a reply is about this project, session and request.
- A host that somebody vouches for, and that forgets what it typed after all, and a product whose proof is wrong.
- That one agent takes the same prompt twice. After a person resends an unconfirmed one, both copies can be in its tab. In `recovery`, it has taken it or not.
- More than one start in `recovery`. What ono says of one prompt says nothing of another.
- That the host opens at most one agent for one `agents_create`. onod keeps one outcome for each request (`crates/onod/src/opens.rs`). That was read, and not probed.
- Progress. No model says that a request is ever answered. A lock stays until a person removes it.
- The three specs are apart. That `assess` gets the record that `read` gave, and counts only the answers that may count, is up to the types and to tests.

## The Spock that checked them

| | |
|---|---|
| Source | `leostera/spock`, `main` at `e23f24f6808c62a36e631e4aa897f4a9a6b78700`, a fresh clone without changes. It calls itself 0.21.0 |
| Toolchain | rustc 1.100.1 (`20ddd0171`), cargo 1.100.1, `aarch64-apple-darwin` |
| Build | `cargo build --release -p spock-cli --locked` |
| SHA-256 of the binary | `dd63073e7779423deb82f8500dbe2cc40fd9b1bd5af3f42cbd04769369d8a575`. Another build may give another one |

`ensure-spock.mjs` takes the released v0.18.0 without a word if `SPOCK_BIN` leads nowhere, so ask it first:

```sh
export SPOCK_BIN=/path/to/spock/target/release/spock SPOCK_MAX_MEMORY=16G
test "$(node tools/spock/ensure-spock.mjs)" = "$SPOCK_BIN" && shasum -a 256 "$SPOCK_BIN"
node tools/spock/check.mjs specs/handoff-store.spock
node tools/spock/check.mjs specs/handoff-recovery.spock
node tools/spock/check.mjs specs/handoff-answers.spock
```

While `check.mjs` ran, the running processes were looked at as well, and they were this binary. **There is no drive of this crate yet.**

| | States | Depth |
|---|---|---|
| `recovery` | 5,795,914 | 28 |
| `recovery_without_a_prompt` | 48 | 4 |
| `who_has_the_role` | 5,434,673 | 15 |
| `one_look` | 103,281 | 12 |
| `store` | 1,204,932 | 56 |
| `contents` | 2,097,823 | 48 |
| `later_starts` | 1,093,218 | 44 |
| `trouble` | 1,353,860 | 58 |
| `two_items` | 5,230,945 | 53 |
| `two_items_and_damage` | 6,049,243 | 54 |
| `pending` | 1,087,240 | 30 |
| `pending_of_two` | 1,323,288 | 33 |

These twelve were checked in full. The other 99 models (47 in `recovery`, 16 in `answers`, 36 in `store`) gave the counterexample that each expects. v0.18.0, which the repository pins, gave the same results and the same numbers of states, so no model needs the newer one.
