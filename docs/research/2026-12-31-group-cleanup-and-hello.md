# Group cleanup and the hello deadline

Design revision on `a451773c7e9be60c4fbadf65fe0a4c2f9a6b91ab` for the six
findings in the third review. These are model checks. The wrapper, onod,
the rig and both drive programs still have their original behavior.

## What failed before the revision

The earlier Boat probe at `50b16606` changed only scratch tests and drive
selection. Setup, `pnpm test`, Cargo fetch and the settle drive exited 0, 1,
0 and 1 respectively. Its patch and results are in
`/private/tmp/ono-r3.qcogLW/{probe.patch,red.log}` on the Mac.

* The shell verified that its parent led its private group and session via
  `/proc/$$/stat`, ignored TERM and HUP and left a reader on inherited stdin.
  After `ready`, `kill -TERM 0` killed the leader. The wrapper returned 1.
  Closing stdin on wrapper exit let the reader print `orphan`. Without TERM,
  the 1,500 ms timeout returned 124 and only `ready`. The release bound was
  six seconds. Ten of eleven tests passed, including the nine existing tests.
* In `hello_deadline`, seed 0, four steps, the ordinary 2,000 ms daemon
  matched. A 1 ms mutant returned `TooOld` instead of `Waits` at `ono_settle`.
  Delaying CLI exec by 600 ms let **both** match all four actions. The
  drive advanced the last millisecond before the CLI reached onod.

A new Mac probe used the unchanged wrapper in disposable sessions. Before
signalling its own group, the command checked that its parent PID was above
one and equalled both its PGID and SID. A reader ignored all three signals,
waited for EOF on wrapper exit and had its own five-second escape. The
wrapper deadline was three seconds and the outer wait six. The control exited
0 without a surviving reader. In all nine cells below, the wrapper instead
returned 1, reported unexpected leader death by the corresponding signal and
released an orphan. Both surviving commands printed their intended exit code.
The table gives the required outcomes with cleanup.

| Private group signal | Command handles it and exits 0 | Handles it and exits 17 | Dies by the signal |
| --- | ---: | ---: | ---: |
| HUP | 0 | 17 | 129 |
| INT | 0 | 17 | 130 |
| TERM | 0 | 17 | 143 |

## Private group contract

[The wrapper](../../tools/test-group.mjs) forks a detached
[leader](../../tools/test-group-leader.mjs). A command can clean up its own
children with `trap '' TERM; kill -TERM 0; ...; exit 0`. The leader cannot
distinguish this delivery from an external signal to the private group.
Install persistent listeners for all three signals before starting the
command. **Only the leader absorbs them.** It never forwards a group signal,
reports it or ends the group because of it. The command retains its own
disposition. Its handler can finish cleanup. An externally signalled command
which keeps waiting runs until it exits, the wrapper times out (124) or the
wrapper itself is interrupted (HUP 129, INT 130, TERM 143). A caller wanting
to cancel a surviving command should signal the wrapper.

[The group model](../../specs/test-group.spock) separates the following events.

1. Starting the command requires an open channel. A wrapper cancellation
   can already be in flight. Once the leader sees the close it starts
   nothing and sends nothing. Before handler installation there can be no
   command or descendant. External leader death in that interval is outside
   the model.
2. Exit or spawn failure produces one result. A normal code, including
   zero, is distinct from pending. Death gives 128 plus the signal number.
   A spawn error such as ENOENT remains an error. Keep one guarded send site
   for both paths with a single-use latch and a `process.connected` check.
3. A send may still be in flight when the timer or wrapper signal wins.
   The first wrapper callback among receipt, timeout and interruption
   fixes the result. Later callbacks cannot replace it. Private signals can
   repeat before spawn, while running, after exit, during send or during
   disconnect. The model remembers each signal independently of the winner.
4. The wrapper disconnects its own IPC channel. A disconnect (including
   wrapper death) or a failed send callback during shutdown causes the live
   leader to kill its own group once with SIGKILL. Handle a close between
   checking the channel and sending, including a synchronous send error.
   A dead wrapper receives no status. A living wrapper requires both its
   result and the leader's SIGKILL exit. A missing report or unexpected
   death fails even with no reader. Never retry against a saved PID.

The model checks ownership, surviving children, status including errors,
first result, one report and closed-channel behavior. The restricted
`after_exit` and `after_receipt` schedules make a one-shot handler fail
on **two** TERMs after sending 17 and an overwrite fail after receiving 17.
Other controls include default disposition for each signal, aborting on
group delivery, direct SIGKILL without a result, losing zero, late sends,
duplicate reports, unhandled send errors, starting after close and signalling
after reap. Witnesses exercise both receipt orders, command self-cleanup
with 0 and 17, fatal TERM and a surviving command's timeout.

This bounds one command and one surviving reader. It treats an unreserved
number as unsafe without depending on actual PID reuse. External SIGKILL,
children that leave the group and arbitrary IPC transport failure with a
live peer are outside the guarantee. The model checks safety under event
interleavings. Real watchdogs must bound lack of progress.

## Waiting for a hello

In [settle.spock](../../specs/settle.spock), `HelloProbe` evaluates the
actual `State` actions for connection loss, reconnect, `ono_settle` or
`agent_asks_onod`, and `hello_is_late` to get its reference observations.
It uses the deadline model's configuration with agents enabled. Faults
are local alternative steps. Ordinary settle models need no observation
switches. The CLI lists Builder on a silent Older connection. An agent
asks for the same session while a New worker's hello is withheld. The agent
fixture has either a matching root approval or none.

[onod](../../crates/onod/src/daemon.rs) checks approval before sending
`Request::Settle` to `ask_worker`. No approval means `NotApproved` immediately.
Both an approved decision and `Request::Undecided` enter the hello check.
With no greeting, [the predicate](../../crates/onod/src/engine/adoption.rs)
uses elapsed time strictly less than the deadline. Once it expires,
[pose](../../crates/onod/src/engine/deciding.rs) refuses the unknown feature.
A short deadline and skipping the check agree at these two clock readings.

| Deadline | CLI or approved agent at +1,999 ms | After +1 ms and the next check |
| --- | --- | --- |
| 1 ms | `TooOld` | Stop at the first mismatch |
| 2,000 ms | `Waits` | `TooOld` |
| 2,001 ms | `Waits` | `Waits` |

The [rig](../../crates/ono/examples/settle.rs) currently advances an atomic
counter without notifying waiters. onod can still be in its 100 ms wait.
The [drive](../../crates/ono/drive/settle.mjs) currently infers a wait from
250 ms of silence in **both** Greeting actions and can fall through after a
two-second wall-clock wait at `hello_is_late`. Neither elapsed window
establishes what a particular request did.

The probe separates arrival and evaluation, delivery of evidence, clock
advance and daemon recheck. A wait recorded at +1,999 can arrive after the
tick, including after a fresh evaluation. An unrelated waiter can already
exist or enter later. The observation must equal the checked result for the
target request at the current clock boundary. The filter independently
matches kind, session, invocation and clock. Dropping each part has its
own counterexample. Counting silence hides both a prompt refusal still in
transit and the short deadline when the CLI starts after the tick. After
the tick, silence can falsely reject the correct daemon. A missing arrival,
crash or missing recheck ends in a drive failure with no fabricated reading.
The watchdog is an explicit event. Its real-time delivery requires a test.

## Required real replay after independent review

### Wrapper and leader

Keep the current two-step drive for its four original cases. Its `Example`
projection folds the group actions into the existing wire fields. It cannot
exercise the new races. Add deterministic multi-step cases over `Group`
with at least 10 steps and check the executed action sequence for each
schedule. Represent completion separately from numeric status in the new
cases, since zero is a valid exit code. Keep the unit cases for startup timeout, ENOENT,
command signal and all three wrapper signals.

* Use a fresh detached wrapper and a verified private session per case.
  Retain [the signal guard](../../tools/spock/drive/group-signals.mjs),
  also for scratch mutants. Allow only the current live leader's own group
  kill. Have the command or a separate in-group helper verify SID and PGID
  and signal its own group. Use the wrapper's self-signal path for interrupts.
  Never address a saved group number. Keep the ignored-signal reader on a
  separate inherited stdin descriptor. Release it on wrapper exit. Require
  EOF, the exact status or error, no orphan marker and no unowned signal.
* Use a separate test pipe for barriers. Observe actual listener delivery,
  command exit, IPC send, wrapper receipt and disconnect. Hold the next
  callback at each boundary. Do not add a second signal listener that could
  keep a one-shot mutant alive. Acknowledge each handled signal before
  sending the next so the OS cannot coalesce the pair.
* Replay the nine cells above and an ignoring command waiting for timeout.
  Force exit 17 with reader, hold the message, deliver TERM twice, release
  receipt, disconnect. Also hold disconnect **after** receipt, deliver TERM
  and the timer, then release. In the opposite order let timeout or a wrapper
  signal win before releasing the message. Cover pre-spawn close, closure
  between check and send, failed send callback and wrapper death. Count
  actual IPC reports and distinguish a duplicate from a lost result.
* In separate guarded copies remove each handler, make it one-shot, report
  on private delivery, kill without reporting, replace a settled result,
  send twice and drop the send error handler. Require the intended orphan,
  status, ownership or report-count mismatch at its barrier. A missing
  acknowledgement caused by process death must check the observed death.
  Bound each run at 15 seconds including EOF and child reap, with a shorter
  independent reader release. A forced release, stall or harness exception
  fails the drive and cannot count as a mutant divergence.

### CLI, agent and daemon

1. Replace both Greeting `QUIET` branches across all drive models. Allocate
   a fresh invocation before launch or `Order::Ask`. One concrete binding
   is a private Unix listener per invocation in the rig, passing its state
   path to the real CLI or its socket to the agent. Feed accepted streams
   through the same daemon `serve` path with a drive-only observer carrying
   the listener token and connection ordinal. Keep serving the CLI's later
   connections until it exits. Bind each token to run and worker generation.
   Derive request kind and session from the decoded request. A prior socket,
   another session or request, and a reused PID cannot stand in for this
   invocation. Carry the token through agent replies too. Retire on cancel,
   disconnect and reset. Never label an event by whoever is currently waiting.
2. Emit a wait observation only from the actual `wait_for_hello` predicate
   evaluation, with its clock sample captured under the same engine lock.
   Queue it without blocking under the lock. For refusal await that CLI's
   decoded close result or that agent's actual response. Run `Order::Late`
   through `Daemon::with` so the clock changes under the lock and `change`
   calls `announce`. A tick acknowledgement alone proves no recheck. For
   each outstanding call await the new sample or refusal. Keep the clock
   frozen and withhold hello until all readings for the step are complete.
3. Run `hello_deadline_drive` (seed 0, four actions) and both existing Rust
   deadline mutants normally and with a CLI gate held past 250 ms. Repeat
   with an existing approved agent waiter, Checker list and previous Builder
   invocation. For the short daemon inject a queued stale wait from the prior
   connection. Require the precise mismatches in the table at
   `State::ono_settle` (1 ms) and `State::hello_is_late` (2,001 ms). Hold
   the daemon after the tick, deliver a stale wait, then release the recheck.
   Check that no snapshot finishes early. Verify the positive recheck for
   2,001 ms without inferring it from a timeout.
4. Replay `agent_drive`, other Greeting-capable drives and the no-wait
   mutant. Add a directed agent schedule with a delayed ask, with and
   without a matching approval, and with a concurrent CLI. Exercise all
   three deadlines for the approved case. The missing-approval case must
   return `NotApproved` at `State::agent_asks_onod`. Skipping the wait must
   diverge there for an approved agent and at `State::ono_settle` for a CLI.
5. Use a monotonic five-second watchdog per evidence barrier after setup,
   independent of the paused clock. Test never connecting, early exit,
   lost response and a suppressed recheck. Fail immediately on invalid
   exit or protocol error. On expiry report the call and last sample, close
   sockets, release gates and reap children. Check failure within a separate
   15-second outer bound. Missing evidence must never yield a snapshot or
   satisfy an expected divergence. Check the named action, observed fields
   and actual run counts, including in the unrelated-waiter controls.

## Checker provenance

Boat's available pins at handoff did not include the shared leostera/spock
revision `172441ca58e06c402c3027d409cbf8f7620d5bdd`. On the Mac all 2,888
regular files in the archive bearing that commit matched the shared build
tree. The release executable had SHA-256
`716ecf6debd3e535acfea92f94dccca7c48325604cab88817aaa2b3d3918860e`.

With `SPOCK_BIN` set to that executable, this check exited 0.

```sh
heavy run --memory 2 --cores 1 -- "$SPOCK_BIN" check --local --no-cache \
  --workers 1 --json specs/test-group.spock specs/settle.spock
```

The repository's `checkReports` accepted all 92 reports. Every declared
model had a report, no obligations were unchecked and all 71 expected
counterexamples had traces, including the reachability witnesses.

| Spec | Full checks | Expected counterexamples | Selected state counts |
| --- | ---: | ---: | --- |
| `test-group.spock` | 2 | 23 | `test_group` 20,610, `driven_group` 9 |
| `settle.spock` | 19 | 48 | `observing_hello` 3,610, `hello_deadline` 5 |

The one-shot trace sent 17 before the two TERMs. The good receipt-first
trace kept 17 through both TERMs and timeout. The delayed 2,000 and
2,001 ms traces each contained an unrelated waiter, a quiet window on
each side of the tick and a separate recheck before the final observation.
The delayed 1 ms trace stopped with rejection at +1,999. No real drive
or production fix was run as part of this model revision.
