# Driving the host

From the repository root, run

```sh
"$(node tools/spock/ensure-spock.mjs)" test crates/onod/drive --json
```

Use `--filter _drive` for positives alone. Each reset opens a fresh, locked
directory. The Rust example uses the same log, hooks, timers and key paths
as callers of the library. The test tab owns the current Rex records, queued
changes and counts of actual key calls. The driver retains the last API
answer. It reads the session, events, receipts, links and gate from onod.

The positive tests require strict action and field coverage. Spock samples
disabled steps every fourth step. The driver refuses actions outside each
fixture's domain. A delivery that gets Busy or a stale clear that does
nothing is a successful input. The integration tests also exercise refusals
directly, including mismatched keys, late hooks, stale snapshots and
incomplete reads.

The negative tests keep the design counterexample names. Each invokes
`mutant.mjs` to compile a separate copy under `target/onod-drive`, changing
one production expression. The launcher requires that expression to occur
exactly once. After a refactor, update the matching expression and check the
shrunk trace. Build errors and missing coverage do not satisfy `diverges`.

| Drive fixture | Design comparison |
| --- | --- |
| delivery | The look before the paste, one real paste, another attempt probing Busy, deadlines, a swallowed second Enter, late hooks, turns and drafts in a held tab, restart, settle and clear from delivery.spock |
| stop | The first published Working ID, including a question, a newer snapshot and an intervening complete turn from stop.spock |
| links | Confirmation before Working, missing or late reads and abandoned link searches from cancel.spock. The delivery fixture also checks Working before confirmation. |
| composer | A Claude turn, Esc, interruption, late events and the one-shot wipe from composer.spock |
| holds | Claude holds during paste, at restart and between turns, plus live changes and replacement snapshots from holds.spock |
| closing | Live hide, reconnect, Undo, moves between two Rex sessions, late arrivals and exits, the ten seconds after `block_closed` answer by answer, with pauses and late events, and the two-minute wait from closing.spock |
| many-closed | Two closed tabs, and how often onod goes through all of Rex for them, from `specs/many-closed.spock`: one search for both, none at the same moment, long pauses, lost answers and tabs that turn up elsewhere (`examples/many_closed.rs`) |
| late-hook | `specs/late-hook.spock` in two parts (`examples/late_hook.rs`). `late_hook`: a prompt whose hook onod hears in time or late, after a `done`, a `working` or a turn that the agent ran by itself while onod typed. `heard`: the daemon's own dispatch, `daemon::hear`, with a real engine that has no Rex. Hooks of real processes come over real connections, with the prompt that onod typed, a person's or a `Stop`, and onod gets to them while they wait, after they gave up or after they were killed. `tests/late_hook.rs` has the same with the daemon's threads |
| shared-daemon | Hooks from the daemon that Codex tabs share, from `specs/shared-daemon.spock`, with the `shared` parts of `examples/late_hook.rs`: `daemon::hear` and a real engine that has no Rex. Two tabs that a person opened are each sent a text, with a marker of its own in `shared` and with the same one in `shared_same`. Prompts with a marker, a person's prompts and resumes of two conversations come from real processes below one named `codex` that is in no tab, and onod gets to them while they wait or after they gave up. The engine keeps its ties in memory, so the fixture shows them by what the sessions say and by which hook is refused next |
| freeing | When a tab that waits for its prompt frees itself, from `specs/delivery.spock` and `specs/late-hook.spock`: a turn that ends with `done` or fails, before or after the last Enter and before or after onod gives up, one that rests beside a job meanwhile, a prompt that comes late, text in the composer, a restart, the looks of onod, and a second attempt in the same tab (`examples/freeing.rs`). No paste and no Enter comes while a turn is open in it. The time between the looks, a late prompt beside a job and a `read` are in the tests |
| restart | What rest is before `ono restart` closes a tab, the hold meanwhile, and a conversation that Claude Code moved away, from drive/restart.spock (`examples/restart.rs`) |
| park | `agents_park`, from sections 4 and 13 of RFD 0014 (`examples/park.rs`, with a real engine and `RexServer`): what a `Stop` says and which of them counts (`stops`, `turns_alone`, `switches`), the files that a look reads (`files`, `files_alone`), whatever comes between two looks, with a lost Rex and a restart of onod (`steps`), all answers of `block.close` (`closes`), and a conversation that another process has open (`resumes`). The driver says that the program has ended, which spares the ten seconds after `block_closed`. A hook waits for its tab and is heard with the daemon's own code (`daemon::wait_until_known`, `daemon::hear`), since after a restart onod can see a tab before it knows its process. The daemon's threads and waits are in `tests/park.rs`, the real Rex and Claude Code in `crates/ono/tests/parking.rs` |
| open | An open without an answer from `specs/open.spock`: late requests, a key asked for again, placeholders, Undo, moves, the two-minute wait, a person settling, and restarts of onod and Rex |
| names | One name for an agent and its tab, from `Tab` in `specs/adoption-and-rename.spock`: renames on both sides, writes without an answer, moved panes and windows, renames that a correction went over, two agents in one window, restarts, and files of an older onod |
| background | A Claude Code session that goes on in a daemon's process, from `specs/background.spock`: late and missing hooks, agents that are given the text, some with a daemon of their own, a second tab, another session with the old conversation, a restarted daemon or onod, and what a resume opens |
| resting | Claude Code whose turn is over while its jobs run, from `specs/resting.spock`: tasks that it only counts, with the records of a subagent or of too few, hooks and reports in any order, reads that fail, prompts that Claude Code keeps or that another hook refuses, drafts, stops, doubt, gaps, restarts, and what `ono restart` sees (`examples/resting.rs`). Records of tasks change only while no prompt is on its way, and never by way of a state that opens the gate for a moment. A task that ends while a prompt is on its way is tested in `tests/resting.rs`. Its second model starts beside shells and has fewer actions, since the walk of the first rarely gets to some of the faults |
| agy-start | The start of a tab that `onod` has opened, from `specs/agy-start.spock` (`examples/agy_start.rs`): with a launch prompt, without one, and in another harness. Each report in any order, live, late or found by a read, questions, removals, exits, gaps, restarts, deliveries and stops at any time, and the deadline with and without an answer from Rex. Three narrower walks have only what comes before the deadline, what its read finds, and questions, since a walk through every action seldom gets to those faults. How far the start has come is not shown, only what follows from it, and whether the deadline has read the tab |
| report-status | Whose a report is, of which turn, and what it does to rests, from `specs/report-status.spock` in four parts (`examples/report_status.rs`). `binding`: calls of an agent, its subagent, its script, agents that it started, a daemon's process, another tab's agent and one behind a wrapper, in tabs of all four harnesses that ono opened, that a person started or that have ended. `turns`: Claude Code's agent alone, with late reports of Rex, prompts whose hook comes early, late or without an answer, and callers that hang up. Both have real processes and connections (`tests/common/family.rs`), a simulated Rex and clock, and call `report::whose` and `Log::report` in the order in which `Engine::report_status` does. `served`: the daemon itself, with a Rex server (`tests/common/rex_server.rs`) and a worker that the driver plays, restarts, a worker without `reports`, and an `agy` that `onod` still counts as starting. `owed`: second rests, reports at a rest that only a hook tells of, the 20 reports of a turn, and restarts, with the log alone. Its second model starts at the second rest, since the walk of the first rarely gets beyond that |
| report-tool | Who gets the tool for reports and who is told of it, from `specs/report-tool.spock` (`examples/report_tool.rs`): the files of `agy` as the installer writes them and as a person changes them, `Engine::opening_launch` with its command line for all four harnesses, new and resumed, agents that a person or an older onod started, changes of role, restarts, the assignment in the answer to a hook and in a typed prompt, and the hook of Claude Code that refuses a subagent's report, run from the command line. Whether an agent has the tool is read from its command line or, for `agy`, from the files at its start, not from what onod says. A second, narrower walk has only new `agy`s and their files, since the first seldom gets to each state of those. No tab is opened: the way from the launch into the log is tested with a real Rex in `src/engine.rs`, on macOS only |
| orchestrator-autocompact | Role resolution (`self.early` over `Open.role`, never `resumed_from`) and autocompact flags/env across all four harness adapters (`examples/orchestrator_autocompact.rs`), three mutants in `drive/mutant.mjs`, plus Pi's extension auto-compact guard (`drive/pi-guard.mjs`) from `specs/orchestrator-autocompact.spock` |

[`specs/nested-hooks.spock`](../../../specs/nested-hooks.spock) drives `caller::session_of`.
`examples/nested_hooks.rs` renames two running copies of itself in separate directories
and looks up a real hook descendant after each change. On macOS the executable path
followed the rename, while the short process name used by host-watch stayed put.
Running `agy` instances were observed with both `agy` and `agy.<digits>.old` paths.
Claude and Codex kept their plain names. Pi's launcher runs a Node script, so
two copies of Node still look alike and a Node executable alone cannot identify Pi.
Rex's app labels and the placeholder check in `opens` do not compare harness filenames.
The drive checks the nesting decision and Codex refusal, without starting any agent.

[`specs/handoff-line.spock`](../../../specs/handoff-line.spock) drives the first session
lookup in RFD 0017 (r, t) through `examples/handoff_line.rs`. The first tab has ended
and the next is opening. The driver uses the real request file, session log and the
three ways of forgetting a session. Rex is represented by the delay before filing
the successor, the timeout uses the awake clock supplied by the test, and an
older daemon's deletion is simulated by unlinking a checkpoint without a note.
The drive also interrupts a note write and checks the files after restart.
It does not exercise a power failure or authorize a write to an inbox.

`background` has an adapter of its own, `examples/background.rs`. Its processes are real ones
from `tests/common/family.rs`, so `onod` judges real ancestry and terminals. Rex, the clock and
Claude Code's files are simulated, and the adapter calls `background` in the order in which
`Engine::hook` does. That order, a tab that is hidden
while a hook is on its way, and notes in ended or resumed sessions are tested with a real Rex in
`src/engine/backgrounding.rs`, on macOS only. Three counterexamples of the design have no fault
here. `a_job_can_be_followed_if_two_hooks_miss` is a limit of it, and `a_later_process_is_followed`
and `a_tie_moves` only show that these states are reached. `the_note_outlives_a_start` breaks the
half of its rule that is in `Log::converse`. Three faults have
no design counterexample, because the design takes the look of a process for granted. With
`an_agent_below_the_tied_one_counts` a nested `claude -p` speaks for the tied session. With
`a_daemon_with_a_terminal_counts` and `a_daemon_below_a_session_counts` an agent that another one
hosts is tied, as with `any_shape_is_tied`. Prompts that come after onod has given up on an
attempt, and what follows then, are in the design only.

`specs/settle.spock` drives `ono settle` together with onod and ono-worker, and is run from
`specs/`. Its driver is `crates/ono/drive/settle.mjs`, and its Rust mutants are in `mutant.mjs`
as well. They get a copy of `crates/ono` too.

A project's adapter has drives, run from `specs/`, with their mutants in `mutant.mjs`. In
`handoff-adapter.spock`, `approval_drive` runs the real `ono handoff adapter set` and `remove`
(`crates/ono/examples/handoff_approval.rs`), and `runs_drive` onod's runner with several calls at
once, callers that hang up and real time limits. In `handoff-answers.spock`, `asking_drive` has a
program that answers late, twice, unreadably, before the question or not at all (both in
`examples/handoff_adapter.rs`). Not in any of them: a hook that comes meanwhile and one long line,
which `tests/handoff.rs` and `tests/adapter.rs` have, an onod that starts anew during a run, a copy
that is exchanged between the look and the start, for which a test in `tests/adapter.rs` has 400
runs, and two faults that onod cannot have, since no request to it sets an adapter and it cannot
tell whether a program answers from memory.

`specs/adoption-and-rename.spock` drives `onod::names` together with ono-otp, and is run from
`specs/` too. Its driver is `drive/rename.mjs`, which has Rex, the person and both connections, and
sends each side the messages of the other. `examples/rename.rs` is the part in Rust. Faults of
ono-otp are in the driver, those of onod in `mutant.mjs`. The shipped code with one of them stands
for an older version there. What the design keeps for its properties, and what onod keeps in memory
only, is not observed. Openings and updates from an older file are in `names` only.

`names` has an adapter of its own too, `examples/names.rs`, with Rex, the person and
`ono-worker` simulated. Narrow models of it lose a write, have one refused and move a pane, which
random walks through every action seldom do in the right order. The engine reads a
tab as soon as it may, so a read that a move overtakes is not in it. That, the reads
and writes of `link`, and labels on the wire are tested with a real Rex.

`open` has an adapter of its own, `examples/open.rs`. Rex, the person and the
clocks are simulated there. The stored request, the placeholder's file and
every decision are those of `src/opens.rs`. The `coming_back` model also takes
a reply in late, after the tab may have come back. Three broken rules of the
design have no fault here. `label_is_trusted`, `name_is_trusted` and
`looks_for_the_label_only` cannot be written, because `opens::Mux` does not
pass on any label. The driver in `ono-rex` and the engine are tested with a
real Rex server instead. So are tabs that move between a read and its use,
which is up to the engine and `link`.

`closing` moves the tab between two sessions, but the search through all of
them is the driver's, and is tested with a real Rex server. So is a crash right
after a move whose events come late. The two rules about an ended process have
no fault here, because `Log` is never told of one. `long_wait_hides_the_exit`
has the same fault as `wait_ends_behind_the_stream`.

The worker owns attempt allocation, cancellation routing and applying
replacement snapshots. These tests make no claims about a person's clear
decision, repeated old done reports, an interruption hidden by a later turn,
or the interval between a read and a key. Live harness tests belong to
Phase 2.

## Integration boundary

Use a private local directory per host. A session transaction rewrites its
checkpoint and unacknowledged events together. Cost grows with the session's
pending events and retained history. Stop processing on storage errors and
reopen before retrying. A recovery read needs the boot ID of the current
machine and a clock whose awake counter pauses during sleep.

Serialize operations per tab. Subscribe before reading, call `gap` on
connection loss, reconcile, then replay buffered events with `held_change`
for a found tab or `change` for a missing one. `BlockClosed` ends no session by
itself: `search` asks about all such tabs once a second, before `tick`, and ends
one when nothing has followed for ten. Dispatch a whole MuxEvent
before advancing the connection's sequence. Route live changes in order,
including changes available to `Tab::pending` within a read budget. Schedule
`tick` for Enter, retry, wipe and absence deadlines. A missing Rex reply
must never be replaced with cached records. Send the worker a fresh
`replay` on connection, pending unresolved attempts and events in sequence,
then live reports. `src/engine.rs` does this for one Rex connection, and
`crates/ono/tests` runs it with a real Rex server.
