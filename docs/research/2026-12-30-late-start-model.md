# A start that is added late

What a model says about RFD 0016, section 6, item 4: a start that was forgotten or withheld is added to a task after the fact. The model is [`specs/handoff-late-start.spock`](../../specs/handoff-late-start.spock).

- Date: 2026-12-30. On 2026-12-31 it got what a late start does to a task that is over
- **Nothing of it is built, and the spec has no drive.** It checks a design, and no code. `tools/spock` checks it like every spec, since it finds them by their name, and does not list it among the drives. Whoever builds it adds a drive, and mutants of the code
- The rules on offers and on what clears a start are those of RFD 0016 on `main` at `bdcd038`, and so is what a late start does to a task that the project called over
- **The offers are modeled only for a task that is in the inbox** (RFD 0017). For any other one the RFD wants no offer, also for an ordinary start
- A first review asked for two changes, which are made: a revision with two offers is refused whatever it brings, and the table below says when a proof clears a start. That is not reviewed again yet

## What was probed

With tests outside of the repository, against `crates/ono-handoff` and real repositories of Git. They were run again on 2026-12-31, on `main` at `7109866`, with the same answers:

| What | What the code does today |
|---|---|
| A new start against an earlier revision, or a later one | `LateStart` |
| A new start in front of an earlier one, whatever it is against | `MovedStart` |
| An earlier start is missing, or changed | `LostStart`, `ChangedStart` |
| The same prompt under another ID | `StartTwice`, or `LateStart` if it is backdated as well |
| **A forgotten start, passed off as a new one** | **It is published.** Nothing can tell |
| A record with one more field in a start or in the record, or with version 2 | This version of the crate reads nothing of the task, publishes nothing on it, and lists it as held |
| A backdated start that is written with git, with digests that fit | `Discontinuous`, so the task is held |
| Evidence that a later revision leaves out | It is published. So evidence is no lasting place for a forgotten start |
| A new agent, or an action of the project's own, that the project proves to have begun | Its hold goes. A proof from before the record was read does not count |
| A prompt with the same proof | Its hold goes if ono says that an agent took it, that it was cancelled, or that it failed with an unknown end. If it is unconfirmed, that goes only for one with delivery `turn` whose session has ended. **While it is queued, or ono does not know it, the hold stays, whatever is proved** (from the code and its tests, `crates/ono-handoff/tests/assess.rs`) |
| Any start of which the project has not answered | It is held, whatever ono says of it (from the same) |
| A task that the project calls over, with starts that are held | It is not on the list |

So the model takes the order of the checks from the code, and adds the mark to what is compared.

## The rules, and what breaks without each

Every invariant holds in the four models that are checked in full. Each control turns one rule off, and breaks the invariant that is named. The traces were read as well: in all of them the late start had really been made before it was added.

| Invariant | Control | What happens in it |
|---|---|---|
| `a_late_start_stays_and_keeps_its_mark` | `a_later_version_can_drop_the_mark` | The next revision has the same start without the mark |
| | `a_late_start_can_be_left_out` | The next revision does not have it |
| | `a_reader_looks_only_at_the_tip` | Somebody leaves it out with git, and the reader takes that for sound |
| `a_claim_stays_as_it_was_made` | `a_later_version_can_change_the_claim` | "Nobody says" becomes "revision 1" |
| `no_start_gets_a_mark_later` | `a_later_version_can_add_the_mark` | An ordinary start is called late |
| `no_late_start_is_put_before_an_earlier_one` | `a_late_start_can_be_put_before_earlier_ones` | It is inserted before the start of revision 1. The same rule protects `earlier_starts_keep_their_order` |
| `no_start_is_backdated_in_silence` | `a_start_can_be_backdated_in_silence` | Revision 2 brings a start "against revision 1", without a mark |
| `a_mark_names_the_revision_that_added_it` | `a_marked_start_can_be_backdated` | The same, with a mark |
| `no_attempt_is_there_twice` | `an_attempt_can_be_added_twice` | One attempt under two IDs |
| `a_claim_is_about_an_earlier_revision` | `a_claim_can_be_about_its_own_revision` | A late start claims the revision that adds it |
| `a_forgotten_start_can_be_added` | `claims_have_to_be_in_order` | A start that is on record keeps an older one out |
| | `a_late_start_needs_an_offer` | A revision without an offer is refused |
| `what_is_uncertain_is_shown_so` | `guesses_what_nobody_said` | "Nobody says" is shown as the revision before |
| `what_is_shown_as_known_is_so` | `takes_the_revision_that_added_it_for_the_truth`, `takes_a_claim_for_the_truth` | A wrong revision is shown as known |
| `what_is_not_settled_is_held` | `the_mark_clears_a_hold` | It is late, not settled, and not held |
| `what_is_settled_is_not_held` | `a_late_start_is_held_for_good` | It is held although it is known what became of it. An unknown origin as a hold would do the same |
| `the_offer_of_a_late_start_stays_unknown`, `no_wrong_offer_is_shown` | `takes_the_offer_of_the_revision_that_adds_it` | It was made while offer 1 was named, and is shown under offer 2 |
| | `a_mixed_revision_gives_its_offer_to_both` | The same, beside an ordinary start that is for offer 2 |
| | `takes_the_offer_of_the_claim` | The claim is wrong, and so is the offer of the revision that it names |
| | `takes_a_proof_that_it_ran_for_its_offer` | That it ran is proved, and is taken for a proof of what it ran for |
| | `takes_the_offer_of_the_revision_that_tells_of_it` | It is only told of in evidence, and gets the offer of that revision |
| `no_revision_names_two_offers` | `a_late_start_can_come_with_two_offers` | A revision brings only a late start, and names both. The control checks the narrower `no_late_start_comes_with_two_offers` |
| `each_ordinary_start_has_its_offer` | `a_new_start_can_come_without_one_offer`, `a_late_start_hides_the_offer_of_an_ordinary_one` | An ordinary start without an offer |

`what_is_shown_as_known_is_so`, `no_wrong_offer_is_shown` and `each_ordinary_start_has_its_offer` are checked only where writers say what is late. The controls for offers break the narrower `no_offer_is_taken_for_another`, which counts only a mix-up of two offers.

One more invariant rests on the project, and on no rule of the code: `no_start_leaves_the_list_by_an_older_decision`. The project's adapter promises to say "over" only if the decision took in every start of the record that it was asked about. It goes by all starts, and not by marks. So it also puts a task back on the list if a forgotten start was added without its mark. ono cannot check the promise, so there is no control for it. What a broken one does is limit 8.

What can happen, each shown by a witness: a mark goes through a later revision; a late start is cleared; it holds a task that was clear; it puts a task back on the list that the project had called over; a first revision has one; two are late; a revision brings a late start and names no offer; one revision brings both kinds, for different offers; a late start was made under another offer than its revision names; evidence tells of an attempt; a backdated start, a new one without its offer, and a write past the tools are refused.

## Limits: counterexamples that no rule here prevents

1. **A forgotten start can pass for a new one** (`a_late_start_can_pass_for_a_new_one`). Whoever adds it without the mark gets a receipt. It is then taken for one that was made against the revision that brings it, and for the offer that this one names, and both are wrong. The store sees only the record, and only the writer knows when it was made. What `ono` knows of a prompt, such as when it was sent, could show some of these. That was not probed.
2. **That cannot be put right in the record.** An ordinary start gets no mark later, since no start is ever changed. What is learned goes into the evidence, which a later revision can leave out.
3. **A claim can be wrong** (`a_claim_can_be_wrong`), and it stays as it was made.
4. **A mark can be wrong** (`a_new_start_can_be_marked_as_late`). It costs the start its known offer, and clears nothing.
5. **The order is that of the record, and not of what happened** (`the_order_can_differ_from_what_happened`).
6. **Until it is added, a forgotten start holds nothing** (`a_forgotten_start_can_run_while_nothing_is_held`).
7. **If the project calls the work over with a late start on record, that start can be held and on no list** (`a_held_late_start_can_be_missing_from_the_list`). That is the rule for every start, and the project's right.
8. **A broken promise hides a late start** (`an_older_decision_can_hide_a_late_start`). Revision 1 has one start, and another attempt is made that nobody puts on record. The project decides that the work is over. Then revision 2 adds the forgotten one as late, and the adapter still says "over", by the decision from before. The start is held, and the task is on no list. Nothing in ono can notice that.

## To decide, or to look at when it is built

- Decided since, in RFD 0016: a late start can bring a task back to the list that the project called over, until somebody confirms in the project that the work is over. `record` says in its answer that the project has to look again. That sentence is not in the model.
- **`Whole::offer_behind` takes the offer of the revision in `against`**, for every start. That is right as long as there is no mark. For a late start it would be what the control `takes_the_offer_of_the_revision_that_adds_it` shows, so it has to answer "unknown" for one as soon as there is a mark.
- A claim cannot say "before there was any record". The model has only "nobody says" for that.
- A late prompt needs its session and its request, as every prompt does. If nobody knows the request any more, the crate has no way to put it on record, and it can only go into the evidence.
- **A record with a mark is held by every reader that is older.** That is safe. But all programs that read a store have to be new before the first mark is written.
- The rule on offers is for the tool `record`, and not for the store. So a record that is written with the library alone can have an ordinary start without an offer, which then has to be shown as unknown.

## What the model leaves out

- Whether something may be attempted. The model permits and forbids nothing, so it cannot show that an unknown origin does neither.
- Stale writers, operation IDs, crashes and lost replies, which are in [`handoff-store.spock`](../../specs/handoff-store.spock), and which answers settle a start, which is in [`handoff-recovery.spock`](../../specs/handoff-recovery.spock). Here that is one fact, and it stays. So the model does not say when a proof is enough for a late prompt.
- Whether an offer was accepted, and which one a session really worked on. In the model an attempt is for what the latest revision names when it is made. It could be for an older one, so even a claim that is right would not prove the offer.
- `ono-otp`'s head for each task (RFD 0016, section 9).
- That two starts are the same attempt is known here. In the crate it is so if they have the same session and request, key or receipt.
- A task that is not in the inbox, or is closed there.
- More than its bounds: see the table. No revision brings two ordinary starts at once, or two late ones.

## The runs

| Model | Bounds | States | Depth |
|---|---|---|---|
| `late_starts` | 2 attempts, 4 revisions, 1 offer | 123,813 | 10 |
| `writers_who_say_what_is_late` | 3 attempts, 3 revisions, 1 offer | 177,763 | 11 |
| `past_the_tools` | 2 attempts, 3 revisions, 1 offer, 1 write past the tools | 285,219 | 9 |
| `two_offers` | 2 attempts, 3 revisions, 2 offers | 231,706 | 9 |

- The other 45 models, 25 controls and 20 witnesses, gave the counterexample that each expects.
- Checked with `leostera/spock` at `9784224fdf4fd72933bd4075d03534c3e40c3e04`, which calls itself 0.21.0, and with v0.18.0. **The repository pins v0.18.0** (`tools/spock/ensure-spock.mjs`), and that was not changed. Both gave the same results and the same numbers of states.
- The first version of the spec, without the project's decision and the refusal of two offers, was checked once with larger bounds, which take too long for every run of CI: with 3 attempts and 4 revisions, `late_starts` has 1,258,324 states (only with `9784224`) and `writers_who_say_what_is_late` 843,828. All of its invariants held there as well. That was not repeated for this version.
- `spock lint` says that the symmetry of `Offer` does nothing where there is one offer. Its search for steps that never happen was stopped after 5,000 states, so it says nothing of those.
