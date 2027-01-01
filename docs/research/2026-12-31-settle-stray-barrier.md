# Settle stray-decision drain barrier and double-stray controls (round 3 design)

Design revision from `566bb4a0cbb5fc2e9b7847cf2e80722ddeb4530f` addressing both
Medium findings and the related Low finding in
`../../review-hello-r2/REVIEW-hello-r2.md` strictly within the settle test
harness. Per the round 3 gate, this commit stops at design and Spock model
verification for independent cross-model review before changing any
implementation files.

## Findings addressed

1. **Medium 1 (`ROUNDS = 2` ping drain race):** `crates/ono/examples/settle.rs`
   uses a two-round WebSocket `Ping` (`ROUNDS = 2`) to guess when `onod` has
   finished sending questions. Because `Socket::hear()` in
   `crates/onod/src/worker/connection.rs` loops `self.web.read()` until
   `WouldBlock`, `onod` can consume both `Ping(mark, 1)` and `Ping(mark, 2)` in
   a single `hear()` call before `talk()` loops back to
   `outgoing.add_news(&mut engine)` and `say()`. An independently posed stray
   `decide` is then missed on the final step of a finite drive, wiped silently
   when the next step is `connection_breaks`, or misattributed to step $k + 1$.
2. **Medium 2 (missing committed double-stray probe and error-path test):** No
   committed mutant, `specs/settle.spock` test, or `settle-gaps.mjs` case
   exercises the `if (stray) throw new Error(...)` guard at
   `crates/ono/drive/settle.mjs:232`, nor checks that Spock/the gap harness sees
   exit code 1 with `{ error }`, no `state`, and clean process-group cleanup for
   simultaneous unasked decisions or a second stray colliding with an active
   `run_is_stopped` stray.
3. **Low 3 (`stray_decision_drive` coverage and `answers` map scoping):**
   `stray_decision_drive` inherits `coverage = partial` instead of enforcing
   `coverage = strict` on its deterministic 6-step path; `answers` in
   `crates/ono/drive/settle.mjs:154` is never cleared on `connection_breaks()`
   or after `toWorker()` consumes a reply, allowing a stale cached reply to
   satisfy a resent duplicate request ID.

## Deterministic red probe evidence (against unchanged `566bb4a0`)

Before modeling or editing the repository, bounded offline probes ran in an
isolated scratch build against **unchanged `crates/ono/examples/settle.rs`**
(`ROUNDS = 2`, `carry()`, `Order::Drain`) and `onod`, with **zero arbitrary
sleeps** and **zero extra ping rounds**.

To reproduce the exact legal OS preemption inside `Socket::hear()`
deterministically without sleeps, the scratch probe uses bounded
`poll(POLLIN, 500 ms)` on the worker TCP socket right after `pass_on` delivers
`WorkerMessage::Hello` to `hands` and right after `self.web.flush()` flushes
`Pong(mark, 1)` inside `Socket::hear()`. This schedules the exact interleaving
where `talk()` remains inside `Socket::hear()` until `Ping(mark, 2)` arrives
over loopback TCP. The probe harness replicates `crates/ono/drive/settle.mjs`'s
exact `findStray()` (lines 222–235) and `connection_breaks()` (lines 620–627)
state machine.

Executed via:
`heavy run --memory 4 --cores 4 -- node .../scratch/run_red_probes.mjs` (exit 0,
57 s including offline Cargo build).

| Probe | Setup against unchanged `examples/settle.rs` (`ROUNDS = 2`) | Observed evidence | Verdict |
| --- | --- | --- | --- |
| `1a` final step (`Engine` unsent) | Fault poses stray `decide` after `outgoing.greeted` (remains in `engine.questions.posed`, `is_sent = false`) | `strayAtFinalStep = null`, `decidesBeforeDrain = 0`, `drained` at event `#5`, late `decide` (`a7f309cb-...`) at event `#8` | **RED confirmed:** missed on final step |
| `1b` final step (`Outgoing` queued by `hands`) | Fault poses stray `decide` before `outgoing.greeted` (`hands` drains it from `engine` into `connection.outgoing.queue`; `engine` has 0 unsent!) | `strayAtFinalStep = null`, `drained` at event `#5`, late `decide` (`9e05c3e0-...`) at event `#6` | **RED confirmed:** missed even when `engine` has 0 unsent questions |
| `2` pre-disconnect wipe | Same `1a` stray followed immediately by `connection_breaks` (`isOpen = false; stray = null; questions = []`) | `strayBeforeDisconnect = null`, `strayAfterDisconnect = null`, `questionsAfterDisconnect = 0`, `ignoredLateDecides = 1` | **RED confirmed:** wiped by disconnect |
| `3a` double stray (guard enabled) | Two distinct unasked `decide`s (`m-stray`/`a-stray` and `m-stray-2`/`a-stray-2`, distinct request IDs) | Throws `"nobody waits for these decisions: [...]"`, 2 decides seen (`cfdba706-...`, `fea2c2a1-...`) | Guard fires when exercised |
| `3b` double stray (guard removed) | Same `3a` with `settle.mjs:232` removed | Returns snapshot with `keptStrayMessage = "m-stray-2"`, `totalUnclaimedDecides = 2`; 0/59 committed tests and 0/5 committed `settle-gaps.mjs` cases cover line 232 | **RED confirmed:** silent overwrite undetected by committed suite |
| `3c` colliding stray (`run_is_stopped` + stray) | Active `run_is_stopped` stray (`prior-run-stopped-req`) plus one new unclaimed `decide` (`e39acbb6-...`) | With guard: throws `"nobody waits for these decisions: [...]"`; without guard: silently overwrites prior stray with `m-stray` | **RED confirmed:** collision path untested by committed suite |

### Critical finding from Probe `1b`

Probe `1b` demonstrates a subtle race that a naive `Engine`-only fix would
still miss: `Connection::obey(WorkerMessage::Hello)` (via `outgoing.greeted`)
and `Connection::answer()` both call `outgoing.add_news(engine)` on the
**`hands` thread**, not the `talk()` thread. Once `hands` drains a posed
question from `engine.questions.posed` into `connection.outgoing.queue`,
`engine` has **no unsent posed questions** (`!p.is_sent && p.told.is_none()` is
already empty), yet the `decide` frame has not been written to TCP if `talk()`
is currently inside `Socket::hear()`. Sending a wire `Ping` based solely on
`engine.has_unsent_questions() == false` still lets `Socket::hear()` answer
`Pong` ahead of the queued `decide`. The same happens if `say()` hit
`WouldBlock` backpressure leaving frames in `connection.outgoing.queue`.

## Causal drain barrier design

Replace the `ROUNDS = 2` ping heuristic with a two-stage **causal flush + single
wire ping** barrier that covers every stage of the delivery pipeline:

```text
Engine::questions.posed ──(add_news)──► Connection::outgoing.queue ──(say)──► TCP FIFO ──(carry)──► settle.mjs
```

### Stage 1: Zero-production-impact Dekker flush barrier in `onod`

Expose minimal drive-only observability matching the existing `looks.rs`
convention (zero production behavior change, zero production locks or
allocations):

1. **`Engine::has_unsent_questions(&self) -> bool`** (`crates/onod/src/engine/deciding.rs`):
   returns `self.questions.posed.values().any(|p| !p.is_sent && p.told.is_none())`.
2. **`Outgoing::is_empty(&self) -> bool`** (`crates/onod/src/worker/outgoing.rs`):
   returns `self.queue.is_empty()`.
3. **Flush epoch counters on `Shared`** (`crates/onod/src/daemon.rs`):
   - `flush_wanted: AtomicU64` (initialized to `0`; never incremented in production).
   - `flush_done: AtomicU64` (initialized to `0`).
   - `request_flush(&self) -> u64`: `self.flush_wanted.fetch_add(1, Ordering::SeqCst) + 1`, followed by `self.announce()` (writes a byte to `waker`).
   - `flush_wanted(&self) -> u64`: `self.flush_wanted.load(Ordering::SeqCst)`.
   - `note_flushed(&self, seq: u64)`: acquires `self.engine()` briefly (synchronizing with `self.changed.wait_timeout`), calls `self.flush_done.fetch_max(seq, Ordering::SeqCst)`, and notifies `self.changed.notify_all()`.
4. **Hook in `talk()`** (`crates/onod/src/worker/connection.rs`):
   - Immediately **after** `drain(woken)` and **before** locking `engine` for `outgoing.add_news(&mut engine)`:
     ```rust
     let flush_seq = connection.shared.flush_wanted();
     ```
   - Immediately **after** `let blocked = match say(connection, socket) { ... };`:
     ```rust
     if !blocked && flush_seq != 0 && connection.outgoing().is_empty() {
         connection.shared.note_flushed(flush_seq);
     }
     ```
   - In production `onod`, `flush_wanted` stays `0`, so `flush_seq != 0` is
     always `false`: zero extra mutex acquisitions, zero `outgoing` locks, zero
     condvar notifications.
5. **`Daemon::wait_worker_flushed(&self, timeout: Duration) -> io::Result<bool>`**
   (`crates/onod/src/daemon/looks.rs`):
   - Loops with monotonic deadline `Instant::now() + timeout`:
     1. `let target = self.shared.request_flush();` (bumps `flush_wanted` with `SeqCst` and calls `self.shared.announce()` to write `waker`).
     2. Locks `engine = self.shared.engine()?` and waits on `self.shared.changed.wait_timeout(engine, left)` until one of:
        - `!engine.has_connection()` -> returns `Ok(false)` (connection lost).
        - `self.shared.flush_done() >= target`:
          - If `!engine.has_unsent_questions()` -> returns `Ok(true)`.
          - Otherwise (a new question was posed concurrently while `talk()` flushed) -> breaks inner wait to bump `target` and require one more completed `talk()` flush.
        - Deadline expired -> returns `Err(io::Error::new(io::ErrorKind::TimedOut, ...))`.

### Correctness proof (Dekker + TCP FIFO)

- **No lost wakeup (Dekker ordering):** In `talk()`, `drain(woken)` precedes
  `flush_wanted.load(SeqCst)`. In `request_flush()`,
  `flush_wanted.fetch_add(1, SeqCst)` precedes `waker.write()`. If `talk()`
  reads `flush_seq < target`, then `drain(woken)` happened strictly before
  `waker.write()`, so `woken` is guaranteed readable when `talk()` reaches
  `socket.wait()`, forcing an immediate next iteration that reads
  `flush_seq >= target`.
- **Both `Engine` and `Outgoing` drained under backpressure:** `note_flushed(seq)`
  only runs after `outgoing.add_news(&mut engine)` drained `Engine`, `say()`
  returned `blocked == false` (WebSocket write buffer flushed to TCP), and
  `connection.outgoing().is_empty()`. Because `wait_worker_flushed` always
  requires a full `talk()` cycle with `flush_seq >= target` even when
  `engine.has_unsent_questions()` is already `false`, items previously drained
  into `connection.outgoing.queue` by `hands` (Probe `1b`) are guaranteed
  flushed to TCP before `wait_worker_flushed` returns.
- **No lost condvar notification:** `note_flushed` updates `flush_done` and
  notifies `changed` while holding the `engine` mutex that
  `wait_worker_flushed` passes to `changed.wait_timeout`.

### Stage 2: Single wire `Ping` in `crates/ono/examples/settle.rs`

- Remove `const ROUNDS: u8 = 2;` and the multi-round `Pong` resend branch.
- In `Order::Drain { mark }`:
  1. Call `if rig.daemon.wait_worker_flushed(NOTICES)?` (if `Ok(false)`, the
     connection is gone: do **not** emit `drained`, preventing fabricated
     snapshots on mid-drain disconnects; if `Err`, fail the daemon process).
  2. Only after `Ok(true)`, enqueue `ToOnod::Drain { mark }` to `carry()`,
     which sends **one single `Message::Ping(mark)`**.
  3. Because every question posed before `Order::Drain` was already flushed to
     the OS TCP stream before `Ping(mark)` was sent, TCP FIFO ordering ensures
     `carry()` reads and emits `{"type":"said",...}` for every such `decide`
     before it reads `Message::Pong(mark)` and emits
     `{"type":"drained","mark":mark}`.
- Because `snapshot()` runs `findStray()` at the end of every step, an
  independently posed stray on the final step or immediately before
  `connection_breaks` is always observed on the exact step where it was posed.

### Double-stray error boundary and Low fixes

1. **Double-stray guard (`crates/ono/drive/settle.mjs:230-234`):** Keep the
   guard throwing `"nobody waits for these decisions: ..."` so `settle.mjs`
   catches it at top level, runs `cleanUp()`, prints `{ error }` with no
   `state`, and exits 1. Verify this path via `settle-gaps.mjs` / `Gaps` /
   `missing_evidence_drive` (which asserts no `state`, matching error regex,
   exit code 1, and zero surviving child processes via `kill(-pid, 0) === ESRCH`)
   rather than `expect = diverges` (which rejects driver errors).
2. **`stray_decision_drive` (`specs/settle.spock`):** Set `coverage = strict`
   on `stray_decision_drive` so Spock verifies `worker_hears_a_stray` actually
   executed.
3. **Per-send and per-connection `answers` scoping (`crates/ono/drive/settle.mjs`):**
   Call `answers.clear()` on `plugIn()` and `connection_breaks()`. In
   `toWorker(question)`, delete any existing entry for `question.asked.request`
   before `wire.send(...)` and delete the entry upon consuming it in
   `eventually(...)`, preventing stale cached replies from satisfying a resent
   duplicate request ID or surviving reconnect.
4. **Scope note on `ask_unresolved`:** Consistent with `specs/settle.spock`'s
   `stray: Option<Question>` modeling decisions only, `findStray()` checks
   `asked.type === "decide" && !isClaimed` and leaves unclaimed `ask_unresolved`
   frames out of scope.

## Spock models, controls, and nonvacuous counts

Added to `specs/settle.spock` (preserving all 80 prior models and all 59 drive
`test` blocks untouched for this design review):

- **`stray_before_disconnect`** (on `State`): deterministic 4-step schedule
  (`connection_breaks -> connects(New) -> hello_comes -> connection_breaks`)
  whose step 3 (`hello_comes`) does not wait for any `decide`, serving as the
  real-drive target for both final-step (`steps = 3`) and pre-disconnect
  (`steps = 4`) independent-stray controls.
- **`StrayProbe` / `observing_stray`**: models the exact `Engine -> Outgoing ->
  TCP FIFO -> carry() -> findStray()` pipeline, `talk()` loop stages
  (`AtTop`, `AfterNews`, `InHear`), TCP `WouldBlock` backpressure, Dekker
  `flush_wanted`/`talk_seq`/`flush_done` epochs, `hands`-queued strays,
  final-step termination, pre-disconnect wipe, mid-drain disconnect, and both
  double-stray cases (`TwoSimultaneous` and `CollidingStray`).
- **`AnswerScope` / `scoping_worker_answers`**: models per-send and
  per-connection scoping of `answers` in `settle.mjs`.

Checked on Mac via:
`heavy run --memory 2 --cores 1 -- node tools/spock/check.mjs specs/settle.spock`
using `checkReports` (**103 expectations matched: 29 models checked in full, 74
expected counterexamples**, exit 0).

| Model | Kind | Distinct states | Depth | Expected / Matched outcome |
| --- | --- | ---: | ---: | --- |
| `stray_before_disconnect` | Full `State` schedule | 5 | 5 | `ok` |
| `a_greeting_precedes_disconnect` | Reachability witness | 5 | 5 | `step_property(State::no_greeting_precedes_disconnect)` |
| `observing_stray` | Full causal-barrier model | 1,470 | 15 | `ok` |
| `drain_without_barrier` | Negative control (`NoBarrier`) | 78 | 3 | `invariant(StrayProbe::single_stray_never_missed)` |
| `two_ping_rounds_misses_final_step` | Negative control (`PingRoundsTwo`) | 832 | 8 | `invariant(StrayProbe::no_final_step_miss)` |
| `two_ping_rounds_wiped_before_disconnect` | Negative control (`PingRoundsTwo`) | 694 | 8 | `invariant(StrayProbe::no_stray_wiped_unseen_by_disconnect)` |
| `engine_check_alone_misses_hands_queue` | Negative control (`EngineOnly`) | 211 | 5 | `invariant(StrayProbe::single_stray_never_missed)` |
| `flush_without_wire_ping_misses_in_flight` | Negative control (`FlushWithoutPing`) | 354 | 6 | `invariant(StrayProbe::single_stray_never_missed)` |
| `backpressure_breaks_flush_barrier` | Negative control (`IgnoreBackpressure`) | 810 | 8 | `invariant(StrayProbe::single_stray_never_missed)` |
| `double_stray_overwrite_emits_snapshot` | Negative control (`OverwriteDoubleStray`) | 990 | 9 | `invariant(StrayProbe::double_stray_never_emits_snapshot)` |
| `disconnect_during_drain_fabricates_snapshot` | Negative control (`DrainOnDisconnect`) | 131 | 4 | `invariant(StrayProbe::disconnect_during_drain_never_snapshots)` |
| `causal_barrier_catches_final_step_engine_stray` | Reachability witness | 1,080 | 10 | `invariant(StrayProbe::no_final_step_engine_stray_caught)` |
| `causal_barrier_catches_hands_queued_stray` | Reachability witness | 1,122 | 10 | `invariant(StrayProbe::no_hands_queued_stray_caught)` |
| `causal_barrier_catches_stray_before_disconnect` | Reachability witness | 1,101 | 10 | `invariant(StrayProbe::no_pre_disconnect_stray_caught)` |
| `causal_barrier_survives_backpressure` | Reachability witness | 1,420 | 13 | `invariant(StrayProbe::no_backpressured_stray_caught)` |
| `simultaneous_double_stray_fails_cleanly` | Reachability witness | 1,158 | 10 | `invariant(StrayProbe::no_simultaneous_double_stray_errors)` |
| `colliding_stray_fails_cleanly` | Reachability witness | 1,200 | 10 | `invariant(StrayProbe::no_colliding_stray_errors)` |
| `mid_drain_disconnect_fails_cleanly` | Reachability witness | 70 | 3 | `invariant(StrayProbe::no_mid_drain_disconnect_errors)` |
| `scoping_worker_answers` | Full answer-scope model | 7 | 4 | `ok` |
| `stale_answer_survives_resend` | Negative control (`KeepAcrossResend`) | 5 | 3 | `invariant(AnswerScope::answer_is_for_this_send)` |
| `stale_answer_survives_disconnect` | Negative control (`KeepAcrossReconnect`) | 6 | 3 | `invariant(AnswerScope::answer_is_for_this_send)` |
| `fresh_answer_on_resend` | Reachability witness | 6 | 4 | `invariant(AnswerScope::no_fresh_answer_on_resend)` |
| `fresh_answer_after_reconnect` | Reachability witness | 7 | 4 | `invariant(AnswerScope::no_fresh_answer_after_reconnect)` |

## Real-drive replay plan (after independent review)

Once independent cross-model review approves this design:

1. **Implement causal drain barrier (harness-only observers):**
   - `crates/onod/src/engine/deciding.rs`: add `pub(crate) fn has_unsent_questions(&self) -> bool`.
   - `crates/onod/src/worker/outgoing.rs`: add `pub(super) fn is_empty(&self) -> bool`.
   - `crates/onod/src/daemon.rs`: add `flush_wanted`/`flush_done` atomics and `request_flush`/`flush_wanted`/`flush_done`/`note_flushed` on `Shared`.
   - `crates/onod/src/worker/connection.rs`: capture `flush_seq` after `drain(woken)` and call `note_flushed(flush_seq)` when `!blocked && flush_seq != 0 && connection.outgoing().is_empty()`.
   - `crates/onod/src/daemon/looks.rs`: expose `Daemon::wait_worker_flushed(&self, timeout: Duration) -> io::Result<bool>`.
   - `crates/ono/examples/settle.rs`: remove `ROUNDS = 2` and resend logic; call `wait_worker_flushed(NOTICES)?` before sending one `Message::Ping(mark)` (and do not emit `drained` when `Ok(false)`).
2. **Implement Low fixes in settle harness:**
   - `crates/ono/drive/settle.mjs`: clear `answers` on `plugIn()` and `connection_breaks()`, and delete per-request entry before `wire.send(...)` and upon consumption in `toWorker()`.
   - `specs/settle.spock`: set `coverage = strict;` on `test stray_decision_drive`.
3. **Commit new mutants and drive controls:**
   - `crates/onod/drive/mutant.mjs`: add committed `settle` mutants:
     - `an_independent_stray_is_posed_in_engine`: poses an independent stray `decide` after `outgoing.greeted` (remains unsent in `Engine` while `talk()` is in `Socket::hear()`).
     - `an_independent_stray_is_queued_by_hands`: poses an independent stray `decide` before `outgoing.greeted` (drained by `hands` into `outgoing.queue` while `Engine` has 0 unsent).
     - `two_decisions_go_out_unasked`: inserts two distinct unasked `decide`s alongside a real `decide` (distinct request IDs).
     - `a_stray_collides_with_given_up`: poses an unclaimed `decide` on `hello_comes` / second step while a `run_is_stopped` stray is already active (or on `run_is_stopped` via `agent_asks_onod` + `a_decision_goes_out_unasked` while `stray` is active).
   - `crates/ono/drive/settle-gaps.mjs` & `specs/settle.spock` (`Gaps` `0..=7`, `missing_evidence_drive` `steps = 7`): add `TwoUnaskedDecisions` (using `two_decisions_go_out_unasked`) and `CollidingStray` (reaching `run_is_stopped` to populate `stray`, then triggering a second unclaimed `decide`), asserting no `state`, `/^nobody waits for these decisions:/`, exit code 1, and clean process-group exit (`ESRCH`).
   - `specs/settle.spock`: add deterministic `_matches_before` (`steps = 2`, `expect = ok`) and `diverges` (`steps = 3` final step, `expect = diverges`; plus `steps = 4` pre-disconnect verification) tests over `stray_before_disconnect` for both `an_independent_stray_is_posed_in_engine` and `an_independent_stray_is_queued_by_hands`.
   - Re-run the Probe `1a`/`1b`/`2` deterministic `Socket::hear()` preemption schedule against the implemented causal barrier to confirm all three turn **GREEN** (stray observed at step 3 before `drained`, never missed on final step or wiped by `connection_breaks`).
   - Run full gates (`cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `pnpm typecheck`, `pnpm test`, `node tools/spock/check.mjs specs/settle.spock`, and `node tools/spock/check.mjs --drives-only specs/settle.spock`) on Linux/Boat or Mac before pushing.

## Checker provenance and remaining gaps

- **Shared Spock pin fallback:** Shared pin
  `069d9ac2ebdcb153ac82be79cf437dd95615f6bf` was not found in local caches
  (`~/.cache/spock`, `~/.cache/spock-source`, `~/.cache/axo/spock`, or
  `/private/tmp`). Because no network calls or Spock builds were permitted,
  model checking fell back to CI's checksum-pinned Spock `v0.18.0` at
  `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock` (SHA-256
  `7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13`).
- **Remaining gaps at this design checkpoint:**
  1. **No implementation or real-drive replay yet:** Stopped at design for
     independent cross-model review; `crates/onod/`, `crates/ono/`,
     `crates/onod/drive/mutant.mjs`, `crates/ono/drive/settle.mjs`,
     `crates/ono/drive/settle-gaps.mjs`, and `specs/settle.spock` `test` blocks
     remain at `566bb4a0`.
  2. **Shared Spock pin untested:** Pin `069d9ac2ebdcb153ac82be79cf437dd95615f6bf`
     is not cached on this host; only Spock `v0.18.0` was executed.
  3. **Probe ran without `workerd`:** This fresh worktree has no `node_modules`
     and network is disabled, so probes compiled and executed real `onod` +
     unchanged `examples/settle.rs` driven by a faithful JS harness replicating
     `settle.mjs`'s exact `findStray()` and `connection_breaks()` logic. Full
     `settle.mjs` + `workerd` + `settle-gaps.mjs` Spock drives remain for the
     post-review implementation phase.
  4. **Async `hands` inbox boundary on unawaited `Order::Tell`:**
     `wait_worker_flushed` drains every question already posed in `Engine` or
     queued in `Outgoing` when `Order::Drain` starts. On steps that wait for
     `hands` to process a message (`hello_comes`, `run_hears_the_list`,
     `run_hears_the_answer`, `agent_hears_the_answer`), `hands` has already
     finished before `Order::Drain` begins. Only `worker_hears_a_stray` sends
     `Order::Tell(DecideResult)` without waiting for `hands`; if a future fault
     posed a second stray asynchronously from `hands` while processing that
     unawaited `DecideResult`, an `inbox`-quiescence counter would also be
     needed.
  5. **No Linux / Boat execution:** All checks in this design checkpoint ran on
     macOS (`darwin-arm64`) via `heavy`.
