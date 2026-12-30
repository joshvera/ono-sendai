# The models of a handoff, for review

This is what has to be reviewed before `crates/ono-handoff` gets its store and `assess`. So far the crate has only types, the names of refs and fixtures, so **nothing here says that any code conforms**.

- Date: 2026-12-30
- [`specs/handoff-recovery.spock`](../../specs/handoff-recovery.spock): what a new holder may conclude. `facts::assess`
- [`specs/handoff-store.spock`](../../specs/handoff-store.spock): who may add a revision, and which items are pending. `store::Store` and `pending::rebuild`
- The head of each file has the first state, the steps, what a caller sees, the bounds and what is taken for granted
- What was probed first: [ono](2026-12-30-what-ono-answers-a-new-holder.md) and [Git](2026-12-30-git-as-a-store.md)

## Where each case is

"Control" is a model with one rule turned off. It has to break the rule that is named in its `expect`, and an error or a timeout does not count. "Witness" is a model that claims that something never happens, and is refuted.

| Case | Model | Control | Witness |
|---|---|---|---|
| A commit is written before the ref moves | `store` | `the_ref_moves_before_the_commit_is_there`, `takes_any_commit_for_a_publication` | `a_commit_can_stay_without_a_ref` |
| A stale writer against the winner, an ignored predecessor | `store` | `git_replaces_what_is_there`, `a_stale_writer_goes_on_from_the_new_tip` | `a_commit_can_stay_without_a_ref` |
| Lost replies | `store` | `does_not_look_for_the_operation` | `a_receipt_can_come_later`, `what_was_not_published_can_still_come` |
| An operation ID that is used again | `contents` | `any_contents_get_the_receipt` | `an_operation_can_be_asked_for_twice` |
| Cancelled | `recovery` | `takes_cancelled_for_not_started`, `takes_it_so_for_one_session`, `a_cancelled_prompt_is_done_twice` | `a_cancelled_prompt_was_never_typed`, `a_cancelled_prompt_ran_after_the_role_moved`, `a_cancelled_prompt_ran_after_a_person_decided`, `a_cancelled_prompt_ran_and_nobody_cancelled_it`, `a_cancelled_prompt_can_be_resolved`, `a_cancelled_prompt_can_be_proved` |
| Refused as busy | `recovery` | `trusts_every_host` | `a_prompt_can_be_refused` |
| A lost start | `contents`, `recovery` | `a_start_can_be_left_out`, `a_start_can_be_rewritten`, `an_amendment_loses_the_start`, `an_amendment_rewrites_the_start` | |
| A duplicate effect | `store`, `recovery` | `an_operation_can_take_effect_twice`, `a_cancelled_prompt_is_done_twice`, `starts_again_what_is_unknown` | |
| A false "not started" | `recovery` | `takes_not_found_for_not_started`, `takes_cancelled_for_not_started`, `ignores_what_speaks_against_it` | `a_taken_prompt_can_be_without_its_work` |
| The role moves, with an old start | `recovery`, `recovery_of_a_role_that_comes_back` | `takes_the_requested_session_for_the_holder`, `takes_answers_from_before` | `the_falsifier`, `a_role_can_come_back` |
| Delivered again | `recovery` | `lets_an_open_delivery_go` | `two_sessions_can_take_it` |
| The cache is lost | `pending` | `the_view_is_what_was_noted` | |
| Two independent items | `two_items`, `pending_of_two` | `two_items_share_a_ref`, `one_broken_item_holds_all` | `two_items_can_move_at_once`, `an_item_goes_on_beside_a_broken_one`, `an_item_goes_on_beside_a_locked_one` |
| Uncertain answers | `recovery` | `ignores_the_error_code`, `takes_a_match_in_part_for_a_start`, `takes_a_later_answer_for_an_earlier_moment` | |
| A late wake, an ended holder, other items | `recovery` | `recovers_what_the_wake_names`, `takes_an_ended_session_for_the_holder`, `holds_everything` | `the_falsifier` |
| The product does not say whether an item is over | `pending` | `takes_silence_for_over` | |
| Damage and loss | `trouble`, `pending` | `does_not_heed_the_wake`, `falls_back_to_what_is_whole`, `leaves_a_broken_item_out`, `a_broken_item_can_be_over` | `a_loss_can_be_noticed`, `another_history_can_be_noticed` |

## What to look at in the interface

- `PublishError::NotPublished` is only for now. If an earlier try was cut off, its git can still move the ref (`what_was_not_published_can_still_come`). `Stale`, `OperationReused`, `LostStart` and `ChangedStart` are final.
- Each start has two outcomes, and neither changes the other: `PromptFact` by ono, `ActionFact` by the product. "Cancelled" is unknown for every prompt. The model used to trust it for a prompt to one session. That was a mistake, and `takes_it_so_for_one_session` shows how it fails.
- The four witnesses `a_cancelled_prompt_was_never_typed` and `a_cancelled_prompt_ran_…` have the same `found`, to the last field.
- `busy` is unknown unless somebody vouches for the machine (`facts::Busy`).
- A wake has the digest of its record. With only the revision, another history of the same length would pass (`another_history_can_be_noticed`).
- The product has to say whether the work on an item is over (`ProductFacts::work`). If it does not know, the item stays pending. If the item is broken, it stays as well.

## A known limit, shown by a model

- `a_loss_that_nobody_speaks_of`: a power failure takes back the last revision, and the caller has no wake. What is left is a sound history, and is read as the latest.

## What the models leave out

- Everything beyond their bounds. They are finite, and prove nothing of longer histories, more writers or more items.
- Git itself: that a ref moves in one step, that a commit is on the disk before that, and that every kind of damage is noticed. Here they are assumptions. Drives and tests with real repositories have to support them, and cannot prove them.
- The names of refs, the bytes of records, digests, and whether a reply is about this project, session and request.
- A host that somebody vouches for, and that forgets what it typed after all, and a product whose proof is wrong.
- More than one decision by a person about the same prompt. Resend and release are one step in the model, since ono queues the prompt again after both.
- Starts that are added in a later revision, more than one start, and starts by `agents_create` or by the product.
- Progress. No model says that a request is ever answered. A lock stays until a person removes it.
- `recovery` and `store` are apart. That `assess` gets the record that `read` gave is up to the types.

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
```

The processes that `check.mjs` started were watched as well, and all that could be named were this binary. That was so for both specs, and for `check.mjs --drives-only tools/spock/drive/trial.spock`, which is the way that the drives of this crate will be run. **There is no drive of this crate yet.**

| | States | Depth |
|---|---|---|
| `store` | 83,867 | 36 |
| `contents` | 230,705 | 31 |
| `trouble` | 50,495 | 32 |
| `two_items` | 4,126,829 | 44 |
| `pending` | 32,226 | 31 |
| `pending_of_two` | 200,313 | 30 |
| `recovery` | 6,079,572 | 24 |
| `recovery_of_a_role_that_comes_back` | 6,866,636 | 23 |

These eight were checked in full. The other 56 models (27 and 29) gave the counterexample that each expects. v0.18.0, which the repository pins, gave the same results and the same numbers of states, so no model needs the newer one.
