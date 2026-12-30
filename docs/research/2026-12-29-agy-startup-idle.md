# `agy` says `idle` while it starts

Measured on 2026-12-29 with `agy` 1.6.5, Rex 1.1.0-preview.4 and macOS: 40 starts in tabs of a Rex session made for this, with the real service, the installed hooks and Gemini Helium (Low). 30 of them had a launch prompt.
Up to four ran at a time. Times are Rex's own `updated_at`, and for hooks the moment at which a second hook, in the folder of the test, began to run. The model of the fix is [`specs/agy-start.spock`](../../specs/agy-start.spock). It is not built yet.

## What went wrong

Orchestrators were told `turn 1 was interrupted` of `agy` workers that nobody had touched.

**The cause.** `agy` says `idle` between taking its launch prompt and sending it to the model. `onod` reads `idle` in an open turn as a turn that was interrupted, and opens the gate (`crates/ono-harnesses/src/status.rs`). When `agy` goes on, that is a second turn.

## What `agy` says

| | Status | Meanwhile in `agy`'s log |
|---|---|---|
| 1 | `working`, in 22 of 29 starts | it loads. No prompt has been looked at |
| 2 | `idle` | `HandleUserInput called`, within 20 ms |
| 3 | `working` | `Sending user message`, from 140 ms after to 30 ms before |
| 4 | | `SessionStart` hook, then `PreInvocation`. After a resume only `PreInvocation` |
| 5 | `done` | `Stop` hook just before |

This is for the 29 starts with a launch prompt that asked no question.

| Time | Starts | Shortest | Median | Longest |
|---|---|---|---|---|
| Stray `idle` to the next `working` | 29 | 232 ms | 632 ms | 1233 ms |
| the same, if `working` came first | 22 | 232 ms | 601 ms | 750 ms |
| the same, if `idle` came first | 7 | 1099 ms | 1217 ms | 1233 ms |
| That `working` to the first hook | 24 | 86 ms | 107 ms | 214 ms |
| Stray `idle` to the first hook | 24 | 529 ms | 739 ms | 1354 ms |
| A report on its way from Rex | 29 | 0 ms | 0 ms | 7 ms |

**The hook always came after the stray `idle`, and after the `working` that follows it** (24 of 24). Four starts were stopped before any hook, and in one the test's own hook was not set up.

**Other starts agree.** On 30 December 849 logs of other `agy` agents on this machine (1.6.2 to 1.6.6) had an input. Three things follow from them and from `onod`'s own files:

- **From the input to the send:** median 0.55 s, 99% within 1.58 s, longest 2.15 s, however late the input came. In the 71 starts since `onod` passes `--add-dir` in linked worktrees the longest was 1.79 s. Five logs have lines that are cut off, so they prove nothing.
  In one, on 28 December, `agy` began to create the conversation and never did, while its service answered other requests with errors. It said no more of that prompt. The next input came 48 seconds later.
- **From the start to the input:** 6.2 s at most, except in 18 launches that took 12 to 534 s. All of those ran in folders that `onod` had not marked as trusted, and their logs show nothing until the input, so `agy` was probably asking about the folder. None of the 294 in marked folders took over 3 s.
- **How often `idle` comes too early:** 703 agents had one prompt, which came within 3 s. 567 of them have exactly the events of one stray `idle` (473 with `working` first, 94 with `idle` first). A second stray `idle` would add three events.
  43 had a reconnect during the turn, and 82 have one event more than usual. Eleven are other cases. For 64 of the 82 the count alone does not rule out an `idle`-first start with two stray ones,
  but 62 of those 64 ran for over 10 minutes, and most `idle`-first agents did not. So the extra event belongs to long turns. In the 29 starts above there was always one.

## Cases

| Case | Runs | What `agy` does |
|---|---|---|
| Esc while it loads, or in the stray `idle` | 4 | nothing. The prompt is sent all the same |
| Ctrl+D twice, around the send | 1 | nothing |
| Esc 2 to 65 ms after the second `working` | 3 | `idle` after about 30 ms, and **no hook ever** |
| Ctrl+C in the same place | 1 | the same |
| Esc while the first hook runs, or after it | 2 | `idle` after about 30 ms |
| Text and Enter in the stray `idle` | 1 | `agy` keeps it, and sends it when the first prompt is done. Both ran under one `working` and one `done` |
| No launch prompt, new or resumed | 5 | `working`, `idle`, and nothing more |
| No launch prompt, text and Enter while it loads | 3 | the text is not sent |
| No launch prompt, text and Enter just after the first `idle` | 2 | it is sent about a second later |
| Folder not trusted | 1 | `working`, `blocked:permission` |
| The same with a private home and a model that ran locally, and the question answered | 2 | `blocked`, `idle`, and with a launch prompt `working` 15 ms later |

After an Esc `agy` often says `idle` once more within 0.6 s, with a new `updated_at` and the title of the conversation.

## What that does in `onod`

- **`working` first:** `working`, `turn_ended { interrupted }`, `ready`, `working`, `turn_ended { completed }`, `ready`. These are the six events that the review counted for the workers in question.
- **`idle` first:** `ready`, `working`, `turn_ended { completed }`, `ready`. That is the count of the worker that was not reported. Nothing false is said, but **the gate is open for more than a second while `agy` starts**.
- **No launch prompt:** `working`, `turn_ended { interrupted }`, `ready`. This is false as well, and no `working` or hook ever takes it back.
- **A prompt that is typed into the open gate** runs in the turn of the launch prompt. `ono` then has one turn for two tasks.

The events follow from the reports and the status table, and the counts in `onod`'s files agree (above).

## The proposed fix

`onod` remembers on disk how it opened an `agy` tab, until the start is over: with a launch prompt, or without one.

| `agy` was opened | Report | What `onod` makes of it |
|---|---|---|
| with a prompt | `idle` | nothing. The turn stays as it is |
| | `working` after an `idle` | the start is over. The turn goes on, or begins if none is open |
| | `done`, `error` | the start is over. The turn ends as `completed` or `errored`, also if no `working` was seen |
| | the first `working`, `blocked`, or its status is taken away | as today, and the start goes on |
| | an exit | `ended`, with `stranded: true`. No end of a turn is made up |
| | nothing more for 15 s after `idle` | `turn_ended { unknown }` and `ready`: the launch prompt is lost |
| | nothing more for 15 s after `working` | the start is over, and nothing is told |
| without one | `working` as the very first report | nothing. It only loads |
| | `idle` | the start is over, and `ready` |
| | anything else | the start is over, except with `blocked` |

**While a start with a prompt lasts,** the gate is shut, `deliver` answers `starting`, and a stop is `unavailable`. `agy` ignores Esc then, `ono-otp` lets a stop be asked for again only after `unavailable`, and `onod` sends one Esc per turn.

**There is no hold to keep.** It is the start with an `idle` as the last report. So `blocked`, a removal or an exit cannot leave one behind.

**The deadline: 15 seconds** on the awake clock, set anew by every `idle` and `working`, and by every read after a gap or a restart. That is seven times the longest send and over twice the longest loading. Too short types into a starting agent. Too long only delays the news of a lost prompt.
When it comes, `onod` reads the tab with `checked_read`, as `settle_doubt` does, so that a `working` on its way still counts. Without an answer it asks again 5 s later. There is none while `agy` asks a person.

**Gaps and restarts.** What a read finds changes the start as a live report does, compared with the last one before the gap. A new `idle` is held too. The turn that it may end keeps its ID, as in the table after a gap today.

### Why no hook ends the start

The first version waited for the first hook. The review showed what that costs, and Rex's reports already say it:

- `agy` sends its prompt with the first `working` after the stray `idle`. An Esc before that does nothing (4 of 4), so every later `idle` is real. The hook only comes 86 to 214 ms after it, or never.
- **A hook and a report come by different ways.** `Engine::catch_up` only knows of events that a read after a gap included, so in a new tab it says yes at once. The hook would have to read Rex itself, and a read that fails would leave the start open.
- An Esc between that `working` and the hook was held for the whole deadline, and lost if a person typed again meanwhile. Now it is told at once.
- After a resume the first hook is another one, and it can be lost.

**What the simpler rule gives up:** if `onod` has not seen the stray `idle`, because of a gap or since the `working` came in the same millisecond, a hook could end the start sooner. Now the deadline does. For up to 15 s a stop is refused, and an Esc is told late and as `unknown` (`an_escape_is_held`).

### Limits that stay

- A start that is slower than the deadline is reported as today (`a_start_outlasts_the_deadline`). So is a second stray `idle`, which nobody has seen.
- `agy` loses its launch prompt, and a person types another one within 15 s: `onod` takes both for one turn (`a_lost_prompt_is_typed_over`). The same goes for an Esc that is held after a gap.
- Without a launch prompt, a turn that a person begins and ends while `onod` sees nothing can go untold.
- An agent that a person started by hand is not covered: `onod` does not know whether it had a prompt.

## What the implementation needs

**Where.**
- **`ono-harnesses`:** `StatusState` gets `start: Option<Start>`, `Prompted` or `Bare`. None means that it is over. `reported` and `after_gap` share the rules above. `end` counts `Prompted` as `stranded`, and `gate_opens` wants None. One new observation, for the deadline.
- **`Session`:** `start` is on disk, and a file without it means None. The time of the deadline is in memory only. `observe` clears it with every report and read, and `tick` sets it if it is missing, as with `wipe_due`. So no restart can lose it.
- **`Log::tick`:** the deadline comes right after `settle_doubt`, before the return for `unavailable`.
- **`Plan`:** also `start`, with `#[serde(default)]`, from the harness and the prompt, but not the prompt itself. A blank one is none, by the function that `agy.rs` uses for the flag. `Engine::follow` passes it on.
- **`Session::busy`:** `starting` as long as `start` is set, unless `agy` asks something. `deliver`, `Engine::successor` and `Log::unrest_known` go by that, also while `agy` loads without a prompt, which counts as `working` today.
- **`Log::stop`:** `unavailable` as long as `start` is set, and nothing is remembered.
- Hooks and `ono-otp` stay as they are. RFD 0001, section 2, has to say all this.

**Drive test:** `crates/onod/drive/agy-start.spock` with `crates/onod/examples/agy_start.rs`, the real log and the simulated Rex and clock of the other drives. Three models: with a launch prompt, without one, and another harness.
- Actions: each report, two in one millisecond, a removal, the deadline with an answer from Rex, without one and with a report still on its way, a gap, a restart from disk, a question and its answer, an exit, a stop, and a delivery at any time.
- Observed: the turn, the gate, what `deliver` and `stop` answer, the Escs sent, and the events with their `outcome` and `stranded`.
- The tab's reads lag or fail in the simulated Rex, as in `drive/resting.spock`. Nothing tells the log from outside that it has caught up.

**Mutants**, each of which has to diverge:

| Mutant | Model in the spec |
|---|---|
| `idle` ends the turn at once, as today | `an_idle_ends_the_turn_at_once` |
| the rule needs an open turn | `an_idle_without_a_turn_opens_the_gate` |
| the gate opens during the start | `the_gate_opens_during_the_hold` |
| the gate is shut, but `deliver` types | the same. The spec has one gate for both |
| `working` after `idle` does not end the start | `a_working_does_not_end_the_start` |
| `done` without a `working` is not told | `an_end_without_a_working_is_dropped` |
| `blocked` ends the turn | `a_block_applies_the_hold` |
| a removed status ends the start | `a_removal_ends_the_start` |
| an exit adds `interrupted` | `an_exit_applies_the_hold` |
| an exit before any `working` is not `stranded` | `an_exit_forgets_the_launch_prompt` |
| a stop during the start sends Esc | `a_stop_is_spent_on_the_start` |
| no deadline | `the_hold_never_ends`, `what_waits_is_never_sent`, `a_turn_stays_open` |
| the deadline says nothing without an open turn | `a_lost_prompt_is_not_told` |
| the deadline says `interrupted` | none. The spec does not tell the two apart |
| the deadline does not read Rex | `a_deadline_overtakes_a_report` |
| the deadline ends the start although Rex did not answer | the same |
| a report leaves the old deadline | `a_deadline_is_that_of_an_earlier_report` |
| a read after a gap leaves the old deadline | `a_deadline_from_before_a_gap_counts` |
| a read after a gap or a restart sets none | `a_gap_leaves_no_deadline` |
| a restart forgets the start | `a_restart_forgets_the_start` |
| an `idle` that a read finds ends the turn | `an_idle_from_a_gap_is_not_held` |
| a start without a prompt is taken for one with a prompt | `a_start_without_a_prompt_is_held` |
| loading opens a turn without a launch prompt | `a_start_without_a_prompt_has_a_turn` |
| other harnesses are covered | `other_harnesses_are_held` |

**Tests besides**, the first three red before the fix:
- `working`, `idle`, `working`, `done` gives one turn that completed, one `ready` and no `interrupted`.
- `idle`, `working`, `done` gives no `ready` before `done`.
- No launch prompt: `working`, `idle` gives `ready` alone.
- `working`, `idle`, `working`, `idle` gives `interrupted` at once, without the deadline.
- With the clock: nothing at 14,999 ms, `unknown` and `ready` at 15,000 ms. If Rex does not answer then, nothing until it does.
- A blank launch prompt is none. An agent that was started by hand has no start. A session file and a `requests.json` from before the change load.
- `Engine::successor` and `Log::unrest_known` say `starting` during the start, with and without a prompt.
- With a real `agy`, on macOS, in `crates/ono/tests/live.rs`: a launch prompt with a second one queued gives two turns that completed, a start without a prompt gives `ready` alone, and a resume with a launch prompt gives one turn.

## Not measured

- **A resume with a launch prompt.** The rule takes it to be like a new start. The live test above has to show it before this lands.
- A start on a slow or broken connection, other than that one log, and one on Linux.
- What `agy` says when it loses its launch prompt. The log has no status. If it says `error`, that ends the turn. If it stays `working`, nothing does, as today.
- A question between the stray `idle` and the next `working`. The model has one, with and without another `idle` after it.
- Two reports in one millisecond. The shortest time from the stray `idle` to `working` was 15 ms.
- Several folders, and whether each of the 71 starts above had `--add-dir`.
