# `agy` says `idle` while it starts

Measured on 2026-12-29 and 30 with `agy` 1.6.5 and 1.6.6, Rex 1.1.0-preview.4 and macOS: 89 starts in tabs of Rex sessions made for this, with the real service, the installed hooks and Gemini Helium (Low). 75 of them had a launch prompt, 26 of those for a resumed conversation.
Up to five ran at a time. Times are Rex's own `updated_at`, and for hooks the moment at which a second hook, in the folder of the test, began to run. The model of the fix is [`specs/agy-start.spock`](../../specs/agy-start.spock), and RFD 0001, section 2, has its rules ("While `agy` starts").

## What went wrong

Orchestrators were told `turn 1 was interrupted` of `agy` workers that nobody had touched.

**The cause.** `agy` says `idle` between taking its launch prompt and sending it to the model. `onod` reads `idle` in an open turn as a turn that was interrupted, and opens the gate (`crates/ono-harnesses/src/status.rs`). When `agy` goes on, that is a second turn.

## What `agy` says

| | Status | Meanwhile in `agy`'s log |
|---|---|---|
| 1 | `working`, in 57 of 67 starts | it loads. No prompt has been looked at |
| 2 | `idle` | `HandleUserInput called`, within 20 ms |
| 3 | `working` | `Sending user message`, from 148 ms after to 52 ms before |
| 4 | | `SessionStart` hook, then `PreInvocation`. After a resume only `PreInvocation` |
| 5 | `done` | `Stop` hook just before |

This is for the 67 starts that got as far as sending their launch prompt. Of the other eight, one asked about its folder, and seven were broken off with Ctrl+C ([below](#cases)).

| Time | Starts | Shortest | Median | Longest |
|---|---|---|---|---|
| Stray `idle` to the next `working`, new conversation | 43 | 232 ms | 600 ms | 1450 ms |
| the same, resumed conversation | 24 | 248 ms | 534 ms | 1265 ms |
| First `working` to the stray `idle` | 57 | 18 ms | 617 ms | 915 ms |
| Second `working` to the first hook | 50 | 86 ms | 131 ms | 264 ms |
| A report on its way from Rex | 67 | 0 ms | 0 ms | 9 ms |

**A resumed conversation starts like a new one:** one stray `idle` in 24 of 24, and `idle` first in three of them. The last turn before had ended by itself, been cut by Esc, or been cut by closing the tab, while `agy` wrote, ran a tool or asked for a permission.
The histories had up to about 70 steps. Four starts were resumed at once, and two in a linked worktree with `--add-dir`, as `onod` passes it.

**Other starts agree.** On 30 December 849 logs of other `agy` agents on this machine (1.6.2 to 1.6.6) had an input. Three things follow from them and from `onod`'s own files:

- **From the input to the send:** median 0.55 s, 99% within 1.58 s, longest 2.15 s, however late the input came. In the 71 starts since `onod` passes `--add-dir` in linked worktrees the longest was 1.79 s. Five logs have lines that are cut off, so they prove nothing.
  In one, on 28 December, `agy` began to create the conversation and never did, while its service answered other requests with errors. It said no more of that prompt. The next input came 48 seconds later.
- **From the start to the input:** 6.2 s at most, except in 18 launches that took 12 to 534 s. All of those ran in folders that `onod` had not marked as trusted, and their logs show nothing until the input, so `agy` was probably asking about the folder. None of the 294 in marked folders took over 3 s.
- **How often `idle` comes too early:** once in each start. 706 agents had one prompt, which came within 3 s. A second stray `idle` would add three events to `onod`'s file. In 701 of them the count leaves no room for that,
  and in the other five the permission questions, long rests and reconnects in the logs account for every event too many. Which status came first shows in the time to the input: every recorded start that took more than 0.51 s to it said `working` first.
  An earlier version of this note had 13 runs that it could not explain. In four `agy` had asked for a permission, eight had a reconnect after their turn, and one was closed during it.

## Cases

| Case | Runs | What `agy` does |
|---|---|---|
| Esc while it loads, or in the stray `idle` | 5 | nothing. The prompt is sent all the same |
| Ctrl+C once in the same places | 6 | the same |
| Ctrl+C twice in the same places | 3 | `idle`, and about 0.3 s later it ends with code 0 |
| Ctrl+C 0.2 s after the launch, before any report | 3 | **the launch prompt is lost** (see below) |
| the same after 0.12 s, and after 0.24 s | 2 | the signal ends it, and nothing |
| Ctrl+D twice, around the send | 1 | nothing |
| Esc 2 to 65 ms after the second `working` | 4 | `idle` after about 30 ms, and **no hook ever** |
| Ctrl+C in the same place | 1 | the same |
| Esc while the first hook runs, or after it | 3 | `idle` after about 30 ms |
| Text and Enter in the stray `idle` | 1 | `agy` keeps it, and sends it when the first prompt is done. Both ran under one `working` and one `done` |
| No launch prompt, new or resumed | 9 | `working`, in seven of them, then `idle`, and nothing more |
| No launch prompt, text and Enter while it loads | 3 | the text is not sent |
| No launch prompt, text and Enter just after the first `idle` | 2 | it is sent about a second later |
| Folder not trusted | 1 | `working`, `blocked:permission` |
| The same with a private home and a model that ran locally, and the question answered | 2 | `blocked`, `idle`, and with a launch prompt `working` 15 ms later |

**A lost launch prompt.** In its first moments `agy` takes Ctrl+C as a signal. That shuts down its backend, while the screen goes on. The prompt then fails with an error on the screen.
In a new conversation the status stays `idle` (2 of 2), without an `error` or another `working`. In a resumed one `agy` said `done`, with the message `Task complete` (1 of 1).

After an Esc `agy` often says `idle` once more within 0.6 s, with a new `updated_at` and the title of the conversation.

## What that does in `onod`

- **`working` first:** `working`, `turn_ended { interrupted }`, `ready`, `working`, `turn_ended { completed }`, `ready`. These are the six events that the review counted for the workers in question.
- **`idle` first:** `ready`, `working`, `turn_ended { completed }`, `ready`. That is the count of the worker that was not reported. Nothing false is said, but **the gate is open for more than a second while `agy` starts**.
- **No launch prompt:** `working`, `turn_ended { interrupted }`, `ready`. This is false as well, and no `working` or hook ever takes it back.
- **A prompt that is typed into the open gate** runs in the turn of the launch prompt. `ono` then has one turn for two tasks.

The events follow from the reports and the status table, and the counts in `onod`'s files agree (above).

## The fix

`onod` keeps on disk how far the start of an `agy` tab has come, until it is over. With a launch prompt it is `prompted`, and `sending` once the stray `idle` was there. Without one it is `bare`.

| Start | Report | What `onod` makes of it |
|---|---|---|
| `prompted` | `idle` | nothing is told. The start is `sending` |
| | `working` | as today, and the start goes on |
| `sending` | `working` | the start is over. The turn goes on, or begins if none is open |
| | `idle` | nothing |
| both | `blocked`, or the status is taken away | as today, and the start goes on |
| | an exit | `ended`, with `stranded: true`. No end of a turn is made up |
| | nothing more for 15 s after `idle` | `turn_ended { unknown }` and `ready`: the launch prompt is lost |
| | nothing more for 15 s after `working` | the start is over, and nothing is told |
| `bare` | `idle` | the start is over, and `ready` |
| | `working`, `blocked`, or the status is taken away | no turn begins or ends, and the start goes on |
| all | `done`, `error` | the start is over. The turn ends as `completed` or `errored`, also if nobody saw it begin |

**While a start lasts,** the gate is shut, `deliver` answers `starting`, and a stop is `unavailable`. `agy` ignores Esc then, `ono-otp` lets a stop be asked for again only after `unavailable`, and `onod` sends one Esc per turn.

**There is no hold to keep, and no earlier report to look at.** What a report means follows from the start alone. So `blocked`, a removal or an exit cannot leave a hold behind, and a question cannot make `onod` forget the stray `idle`.

**The deadline: 15 seconds** on the awake clock, set anew by every `idle` and `working`, and by the read after a gap or a restart. That is seven times the longest send and over twice the longest loading. Too short types into a starting agent. Too long only delays the news of a lost prompt.
When it comes, `onod` reads the tab with `checked_read`, as `settle_doubt` does. If that brings a report, this deadline does nothing, since the report has set its own. Without an answer it comes again 5 s later. There is none while `agy` asks a person.

**Gaps and restarts.** What a read finds changes the start as a live report does. A new `idle` is held too. The turn that it may end keeps its ID, as in the table after a gap today.

### Why no hook ends the start

The first version waited for the first hook. The review showed what that costs, and Rex's reports already say it:

- `agy` sends its prompt with the first `working` after the stray `idle`. Before that, Esc and a single Ctrl+C do nothing (11 of 11), so every later `idle` is real. The hook only comes 86 to 264 ms after it, or never.
- **A hook and a report come by different ways.** `Engine::catch_up` only knows of events that a read after a gap included, so in a new tab it says yes at once. The hook would have to read Rex itself, and a read that fails would leave the start open.
- An Esc between that `working` and the hook was held for the whole deadline, and lost if a person typed again meanwhile. Now it is told at once.
- After a resume the first hook is another one, and it can be lost.

**What the simpler rule gives up:** if a gap hides the stray `idle`, a hook could end the start sooner. Now the deadline does. For up to 15 s a stop is refused, and an Esc is told late and as `unknown` (`an_escape_is_held`). A start without any stray `idle` would be the same, but none of the 67 was one.

### What needs no rule

- **Two reports at one time.** `onod` drops a report whose `updated_at` is not later than that of the last one. If that ever hit one of these, `onod` would not catch up with Rex before the next report, and after a lost prompt there is none.
  But `updated_at` is in microseconds, not milliseconds, and of 243 pairs of reports the closest were 18 ms apart (15 ms with a model that ran locally).
- **An `idle` that Rex takes away.** Rex does that only with `working` and `blocked` (`rex_removes_the_status_of_a_killed_program_that_was_at_work` in `crates/ono-rex`), and `agy` itself leaves its status behind. In the 89 starts no status was taken away.

### Limits that stay

- A start that is slower than the deadline is reported as today (`a_start_outlasts_the_deadline`). So is a second stray `idle`, which nobody has seen.
- `agy` loses its launch prompt, and a person types another one within 15 s: `onod` takes both for one turn (`a_lost_prompt_is_typed_over`). The same goes for an Esc that is held after a gap.
- If `agy` says `done` for a launch prompt that it has lost, `onod` believes it, as today.
- A gap hides the first `idle` of a start without a launch prompt, and in it a person begins a turn. `onod` takes the `working` that it finds for loading (`a_turn_from_a_gap_is_not_known`). The `done` or `error` of that turn is told, also if it comes much later.
  But until then `onod` says `starting`, an Esc goes untold, and a crash is not `stranded`. A turn that also ends in the gap can go untold altogether.
- An agent that a person started by hand is not covered: `onod` does not know whether it had a prompt.

## What the implementation needs

**Where.**
- **`ono-harnesses`:** `StatusState` gets `start: Option<Start>`, with `Prompted`, `Sending` and `Bare`. None means that it is over. One function of the start and the new status comes first in both `reported` and `after_gap`, and the tables go on where it has no answer.
  It needs no earlier report, which `reported` does not get: the new one is in `records` by then. As long as a start is `Bare`, the turn is `Closed`, so `after_gap` must not make it `PossiblyOpen` for a question. `end` counts a start with a prompt as `stranded`, and `gate_opens` wants None. One new observation, for the deadline.
- **`Session`:** `start` is on disk, and a file without it means None. The time of the deadline, `start_due`, is in memory only, and `observe` sets it. It is None unless the start has a prompt and the main record says `idle` or `working`.
  Otherwise it is 15 s from now if the main record has changed, or if the observation is `Reconnected`, and else it stays. So a report on a named record does not move it. A restart needs nothing more: it lets go of every tab, and the read that finds the tab again is a `Reconnected`.
- **`Log::tick`:** the deadline comes right after `settle_doubt`, before the return for `unavailable`. After `checked_read` it goes on only if `start_due` is still the one that came. If the read failed, that is moved by 5 s, with `remember`, which does not write to the disk. Otherwise the start is over.
  The comparison is what counts. A report that the read brings has a later deadline, or none, and then nothing may be told and nothing asked again.
- **`Plan`:** also `start`, with `#[serde(default)]`, but not the prompt itself. `Start::for_launch(harness, prompt)` makes it, with the check for a blank prompt that `agy.rs` uses for the flag. `Engine::follow` passes it on.
- **`Session::program_busy`:** `starting` as long as `start` is set, right after `is_blocked`. `deliver` asks it before and after its read, and `Engine::successor` and `Log::unrest_known` ask it by way of `busy`. While `agy` loads without a prompt, that counts as `working` today.
- **`Log::stop`:** `unavailable` as long as `start` is set, next to `may_work_for_another`. That is after `checked_read`, so that a `working` on its way still ends the start, and there the reservation is taken back.
- Hooks and `ono-otp` stay as they are. RFD 0001, section 2, has to say all this.

**Drive test:** `crates/onod/drive/agy-start.spock` with `crates/onod/examples/agy_start.rs`, the real log and the simulated Rex and clock of the other drives. Three models: with a launch prompt, without one, and another harness.
- Actions: each report, also one on a named record, a removal, the deadline with an answer from Rex, without one and with a report still on its way, a gap, a restart from disk, a question and its answer, an exit, a stop, and a delivery at any time.
- Observed: the turn, the gate, what `deliver` and `stop` answer, the Escs sent, and the events with their `outcome` and `stranded`.
- The tab's reads lag or fail in the simulated Rex, as in `drive/resting.spock`. Nothing tells the log from outside that it has caught up.

**Mutants**, each of which has to diverge:

| Mutant | Model in the spec |
|---|---|
| `idle` ends the turn at once, as today | `an_idle_ends_the_turn_at_once` |
| the gate is shut only while a turn is open | `an_idle_without_a_turn_opens_the_gate` |
| the gate is shut only while none is | `the_gate_opens_during_the_hold` |
| the gate is shut, but `deliver` types | the same two. The spec has one gate for both |
| `working` after `idle` does not end the start | `a_working_does_not_end_the_start` |
| `blocked` after `idle` makes the start `prompted` again | `a_question_forgets_the_idle` |
| `done` of a turn that nobody saw begin is not told | `an_end_without_a_working_is_dropped` |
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
| the deadline goes on although its own read brought a report | `a_deadline_overtakes_its_own_read` |
| the deadline asks again although its own read brought a removal | none. The spec does not count reads |
| a report leaves the old deadline | `a_deadline_is_that_of_an_earlier_report` |
| a report on a named record sets a new one | none. The spec has only the main record |
| a read after a gap leaves the old deadline | `a_deadline_from_before_a_gap_counts` |
| a read after a gap or a restart sets none | `a_gap_leaves_no_deadline` |
| a restart forgets the start | `a_restart_forgets_the_start` |
| an `idle` that a read finds ends the turn | `an_idle_from_a_gap_is_not_held` |
| a start without a prompt is taken for one with a prompt | `a_start_without_a_prompt_is_held` |
| loading opens a turn without a launch prompt | `a_start_without_a_prompt_has_a_turn` |
| a question that a read finds opens one | `a_question_while_loading_has_a_turn` |
| other harnesses are covered | `other_harnesses_are_held` |

**Tests besides**, the first three red before the fix:
- `working`, `idle`, `working`, `done` gives one turn that completed, one `ready` and no `interrupted`.
- `idle`, `working`, `done` gives no `ready` before `done`.
- No launch prompt: `working`, `idle` gives `ready` alone.
- `working`, `idle`, `working`, `idle` gives `interrupted` at once, without the deadline.
- With the clock: nothing at 14,999 ms, `unknown` and `ready` at 15,000 ms. If Rex does not answer then, nothing until it does. If the read at 15,000 ms brings the `idle`, nothing before 30,000 ms.
- A blank launch prompt is none. An agent that was started by hand has no start. A session file and a `requests.json` from before the change load.
- `Engine::successor` and `Log::unrest_known` say `starting` during the start, with and without a prompt.
- With a real `agy`, on macOS, in `crates/ono/tests/live.rs`: a launch prompt with a second one queued gives two turns that completed, a start without a prompt gives `ready` alone, and a resume with a launch prompt gives one turn.

## Not measured

- A resume of a conversation with hundreds of steps, or one that `agy` has compacted.
- A start on a slow or broken connection, other than that one log, and one on Linux.
- Other ways to lose the launch prompt. If `agy` says `error` then, that ends the turn. If it stays `working`, nothing does, as today.
- A question between the stray `idle` and the next `working`. The model has one, with and without another `idle` after it.
