# Group cleanup and the hello deadline

Probe and model evidence for the re-review of `50b16606aca9f00ce8b55b9a3c34646e83d7b0cc`.
These results cover the design. Implementation and drive replay follow independent review.

## Two failures on Boat

The scratch checkout changed only the probes and selection of drive cases.
Boat's setup, `pnpm test`, Cargo fetch and settle drive exited 0, 1, 0, 1.

* The shell checked that its parent led its private group and session via
  `/proc/$$/stat`, ignored TERM and HUP, and left a reader on inherited stdin.
  After `ready`, `kill -TERM 0` killed the leader. The wrapper exited 1.
  Closing stdin on wrapper exit let the reader print `orphan`. Without TERM,
  the 1,500 ms timeout returned 124 and only `ready`. A six-second release
  bounded both probes. Ten of eleven tests passed, including all nine existing
  wrapper tests. The package suites after the wrapper tests did not run.
* For `hello_deadline`, seed 0, four steps, the only timing change was to
  prefix the CLI invocation with `sh -c 'sleep 0.6; exec "$@"' delayed`.
  The ordinary short mutant was asked to match to expose its divergence.
  The delayed short mutant retained the requirement to diverge.

| CLI launch | 2,000 ms | 1 ms |
| --- | --- | --- |
| Ordinary | Matched 4 actions | `TooOld` instead of `Waits` at `ono_settle` |
| Delayed | Matched 4 actions | Matched 4 actions, falsely passing the deadline |

## What the models check

In [test-group.spock](../../specs/test-group.spock), wrapper INT and private
group TERM are distinct. A live leader handles TERM before starting the command
and stays through disconnect. If TERM wins it reports 143. If a result already
won, TERM cannot replace it. The cleanup witness ends at 143 with no orphan
or unowned signal. Default TERM disposition leaves a child on the first TERM,
a one-shot handler leaves one on the second, and overriding an earlier command
exit violates `first_result_stands`. The model covers one private group and
a surviving descendant. It assumes the leader can handle the signal and the
descendant stays in the group. It does not force PID reuse or model SIGKILL
from outside the group.

In [settle.spock](../../specs/settle.spock), `HelloProbe` starts at +1,999 ms
on a silent connection. A quiet window can end before the CLI reaches onod.
Only this list request entering the wait or returning a refusal establishes
the observation. A different wait immediately breaks that rule. Counting
silence allows the last tick before arrival and hides the short deadline.
The three delayed witnesses give the following observations.

| Deadline | At `ono_settle` | At `hello_is_late` |
| --- | --- | --- |
| 1 ms | Rejected | No tick |
| 2,000 ms | Waiting | Rejected |
| 2,001 ms | Waiting | Waiting |

This covers a single list request, an unrelated wait, and the two boundary
readings. The last tick includes the daemon rechecking the deadline. Actual
delivery of that observation and bounded failure when it never arrives need
drive tests. A watchdog must fail the drive if evidence is missing.

## Checks and next replay

Boat's Spock v0.18.0 matched 9 group expectations (2 full checks, 7 expected
counterexamples) and 51 settle expectations (19 full, 32 expected counterexamples).
The first settle check had unbound constants and took the proof path. Binding
both observation switches in `settle` and inheriting `hello_deadline` restored
finite exploration. Boat step exits were 0 and 1, then 0 for the corrected settle spec.

Boat did not offer leostera/spock `a94c89b2fd3d51ca702a963d0dc5516183da118e`.
With `SPOCK_BIN` pointing to an offline release build of that pin on the Mac,
`node tools/spock/check.mjs` exited 0 for each spec separately. All 60
expectations matched, including 26 states in `observing_hello`. The ten new
models also passed individual checks with JSON traces for the counterexamples.

After review, extend `test_group_drive` to deliver TERM to the private group
with a surviving reader and preserve the wrapper-only cases. Replay
`hello_deadline_drive` and both deadline mutants with ordinary and delayed
CLI starts. Check the divergence sites as well as the test counts.
