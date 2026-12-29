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

**Other starts agree.** In 745 logs of other `agy` agents on this machine (1.6.2 to 1.6.5, up to this day) that have an input within 3 seconds of the start, 739 name a send after it: median 0.57 s, 99% within 1.54 s, longest 2.15 s. Of the other six, five have lines that are cut off, so they
prove nothing. In the sixth, on 28 December, `agy` began to create the conversation and never did, while its service answered other requests with errors. It said no more of that prompt. The next input came 48 seconds later.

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

The events follow from the reports and the status table. `onod`'s own log of a start was not read.

## The proposed fix

The proposal: for `agy`, hold an `idle` that would end the first turn while no `SessionStart` or `PreInvocation` hook of the main conversation has come. `working` cancels the hold. Any other report, an exit or a short deadline applies it.

**Its core holds, and it needs five changes.** Each has a model that fails without it.

| Proposal | Instead | Why |
|---|---|---|
| Hold an `idle` that ends a turn | With a launch prompt, hold every `idle` of the start, also with no turn open | 7 of 29 starts say `idle` first (`an_idle_without_a_turn_opens_the_gate`) |
| The same for every start | Without a launch prompt hold nothing. The first `working` opens no turn, and the first `idle` opens the gate | the hold would only delay a false `interrupted`, and `ready` with it (`a_start_without_a_prompt_waits_for_the_deadline`) |
| Any other report applies it | `blocked` cancels it. `done` and `error` end the turn as `completed` and `errored` | a question is no interruption (`a_block_applies_the_hold`) |
| A hook ends the wait | It ends it for an `idle` that comes later. One that is already held waits for `working` or the deadline | an Esc just before the hook would be lost if the hook cancelled the hold (`a_hook_cancels_the_hold`) |
| (not said) | The deadline reports an interrupted turn also if none was open | `agy` can lose its launch prompt without having said `working` (`a_lost_prompt_is_not_told`) |

A hook counts only if `onod` has caught up with Rex by then, which `Engine::hook` tries for 300 ms already. Otherwise a stray `idle` that is still on its way would count as a real one.

**Deadline: 5 seconds**, on the awake clock, from the first `idle` of the hold. That is over twice the longest of 739 sends. It delays only two things: an Esc within about 0.2 s before `onod` hears the first hook, and a launch prompt that `agy` has lost. A repeated `idle` must not start it anew.

**Gaps and restarts.** How the tab was opened and the hold are on disk with the session, and the deadline starts anew once Rex has been read. If the read finds the same `idle`, the hold goes on. A new one is held too, and is told as `unknown`, as after any gap. If it finds `working`, that is a turn with a new ID, as today.

**Limits that stay.** A start that is slower than the deadline is reported as today (`a_start_outlasts_the_deadline`). A start without a prompt that a gap falls into can still end as `unknown`. An agent that a person started by hand is not covered: `onod` does not know whether it had a prompt.

## What the implementation needs

**Where.**
- `StatusState` gets the kind of start and the hold, and the table two observations: the first hook, and the deadline. `Session` keeps both on disk. A file without them means that the start is over. `Engine::follow` sets the kind for `agy` from the prompt in the plan. A blank one is none, as in `agy.rs`.
- **The gate is not enough.** `Log::deliver` asks `Session::busy`, and `program_busy` takes `idle` for free. During the hold it has to say `starting`. A stop is refused as `unavailable` then, which is right, since `agy` ignores Esc there.
- `ono-otp` needs no change, so item 2a of `specs/priority-wakes.spock` can go. RFD 0001, section 2, has to say all this.

**Drive test:** `crates/onod/drive/agy-start.spock` with `crates/onod/examples/agy_start.rs`, the real log and the simulated Rex and clock of the other drives. Three models: with a launch prompt, without one, and another harness.
- Actions: each report, a hook in time and one before `onod` has caught up, the deadline, a gap, a restart from disk, a block and its answer, an exit, and a delivery at any time.
- Observed: the turn, the gate, what `deliver` answers, and the events.
- Whether `onod` had caught up has to be an argument of the log's function, or the drive cannot reach that rule.

**Mutants**, each of which has to diverge:

| Mutant | Model in the spec |
|---|---|
| `idle` ends the turn at once, as today | `an_idle_ends_the_turn_at_once` |
| the gate opens during the hold | `the_gate_opens_during_the_hold` |
| the gate is shut, but `deliver` types | the same. The spec has one gate for both |
| the hold needs an open turn | `an_idle_without_a_turn_opens_the_gate` |
| no deadline | `the_hold_never_ends` |
| the deadline says nothing without an open turn | `a_lost_prompt_is_not_told` |
| a hook does not end the start | `a_hook_does_not_end_the_start` |
| a hook counts before `onod` has caught up | `a_stray_idle_comes_after_the_hook` |
| a hook cancels the hold | `a_hook_cancels_the_hold` |
| later turns are held too | `later_turns_are_held` |
| other harnesses are held too | `other_harnesses_are_held` |
| `blocked` applies the hold | `a_block_applies_the_hold` |
| an exit drops the hold | `an_exit_drops_the_hold` |
| a gap or a restart forgets the hold | `a_gap_forgets_the_hold` |
| an `idle` that a read finds is not held | `an_idle_from_a_gap_is_not_held` |
| the kind of start is not known | `a_start_without_a_prompt_waits_for_the_deadline` |
| loading opens a turn without a launch prompt | `a_start_without_a_prompt_has_a_turn` |

**Tests besides**, the first three red before the fix:
- `working`, `idle`, `working`, hook, `done` gives one turn that completed, one `ready` and no `interrupted`.
- `idle`, `working`, hook, `done` gives no `ready` before `done`.
- No launch prompt: `working`, `idle` gives `ready` alone.
- With the clock: nothing at 4999 ms, `interrupted` and `ready` at 5000 ms, and no later with a repeated `idle` in between.
- A subagent's hook does not end the start. A file from before the change loads.
- With a real `agy`, on macOS, in `crates/ono/tests/live.rs`: a launch prompt with a second one queued gives two turns that completed.

## Not measured

- A start on a slow or broken connection, other than that one log, and one on Linux.
- What `agy` says when it loses its launch prompt. The log has no status.
- A question between the stray `idle` and the next `working`. The model has one.
- Several folders or `--add-dir`, which `onod` passes in a linked worktree.
- Versions of `agy` before 1.6.5, except for the delays in the logs.
