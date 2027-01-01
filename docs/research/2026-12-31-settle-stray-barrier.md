# Settle stray-decision drain barrier and double-stray controls (round 4 design)

Design revision from `8b0e9a32429bdf0b9f16e9a237bd03004e04adc1` (originally
branched from `566bb4a0cbb5fc2e9b7847cf2e80722ddeb4530f`) resolving all 2 Medium
and 3 Low findings in `../../review-hello-r3/REVIEW-hello-r3.md` while
preserving full resolution of `../../review-hello-r2/REVIEW-hello-r2.md`. Per
the round 4 design-only gate, this commit updates only this design note and
models/controls in `specs/settle.spock`, stopping locally committed for
independent cross-model review before changing any implementation, production,
mutant, or drive `test` files.

## Resolution of `REVIEW-hello-r3.md` findings

| r3 Finding | Severity | Resolution in round 4 |
| --- | --- | --- |
| 1. Unverifiable probe/Spock provenance & stale Spock pin | Medium | Preserved verbatim copies and SHA-256 digests of all 3 historical r3 artifacts (`run_red_probes.mjs`, `task-77.log`, `output.txt`) with no duplicate probes; separated unmodified code from `HEAR_SCHEDULE_MUTATION` / fault mutations and corrected the `Socket::hear()` / `self.web.flush()` note; disclosed missing historical provenance from r3; separated historical pins (`e09c3a49...`, `069d9ac2...`, `8df087bf...`) from current shared pin `d8f93dbcfcf3dcff96a6b479c523f48b2adba506` (uncached) and fallback `v0.18.0`; captured full provenance + `SHA256SUMS` for the r4 Spock check. |
| 2. Real-drive replay plan has 2 concrete defects | Medium | **Defect A:** Scoped both `stray_before_disconnect` mutants to per-`Connection` `self.epoch == 2` (from per-`Shared` `connection_epoch`, zero global counters, resets cleanly on `Order::Reset`) with Spock-type-valid `Decision` values (`Build`, `Builder`, `First`, `Read`, `seen: 0`), verified step-by-step from real `op: "reset"`. **Defect B:** Replaced the infeasible `CollidingStray` sketch with a verified 8-step `driven_given_up` schedule (`colliding_stray_schedule` in `specs/settle.spock`, 9 states, depth 9) paired with a per-`Engine` sentinel in `self.questions.posed` (zero global counters) firing on the 2nd `Question::Decide` after `run_is_stopped`. |
| 3. `Order::Drain` / `drained` lacks generation scoping & fails slowly | Low | Added per-`Shared` `connection_epoch` + `flushed_epoch` and generation-scoped `Order::Drain { mark, generation }`, `drained`, and immediate `drain_failed` events; set `DRAIN_TIMEOUT = 4 s < WATCHDOG (5 s)`; modeled mid-drain disconnect + reconnect (`IgnoreEpochOnReconnect` negative control + `mid_drain_reconnect_fails_cleanly` witness). |
| 4. `plugIn()` never removes or guards previous WebSocket's listener | Low | Guarded `plugIn()` listener with `if (socket !== wire) return;`, closed old `wire` socket and cleared `answers` in `connection_breaks()` and `end()`, and modeled `KeepOldSocketListener` (`stale_socket_pollutes_answers`) in `AnswerScope`. |
| 5. `"zero-production-impact"` overstatement & `StrayProbe` bounds | Low | Replaced overstatement with exact atomic/memory footprint; placed `#[doc(hidden)] pub fn wait_worker_flushed` on `Desk`; closed the async `hands` `inbox` boundary (`PreDrain` + `inbox_enqueued`/`inbox_handled` quiescence); expanded `StrayProbe` (`0..=2` flush epochs, concurrent retry + `outgoing_clean`, `InEngine`/`InOutgoing` double-stray origins, and backpressure witnesses for both `UnsentInEngine` and `QueuedByHands`). |

## Historical r3 red probe evidence (preserved, no duplicate probes)

No duplicate red probes were executed in round 4. The existing round 3 probe
script, raw probe stdout, and round 3 Spock check output are preserved verbatim
under
`/Users/vera/.gemini/antigravity-cli/brain/7c1eec95-4c1c-48c7-b90d-7b354f2ddcbb/scratch/evidence/r3-historical/`
and match their source files bit-for-bit:

| Artifact | Original source path (`72d18872-...`) | SHA-256 |
| --- | --- | --- |
| `run_red_probes.mjs` | `~/.gemini/antigravity-cli/brain/72d18872-1336-4d08-804e-3f3a0bfd7e97/scratch/run_red_probes.mjs` | `16ffc26cf839650a3a833397870fa3d7dfe526b0235579287be2e5571fdfc1c1` |
| `task-77.log` | `~/.gemini/antigravity-cli/brain/72d18872-1336-4d08-804e-3f3a0bfd7e97/.system_generated/tasks/task-77.log` | `f0af67f65537b71b1467ebeca44a1ebd63ca6b2a104b67588ef858597766c786` |
| `output.txt` (r3 Spock on `8b0e9a32`) | `~/.gemini/antigravity-cli/brain/72d18872-1336-4d08-804e-3f3a0bfd7e97/.system_generated/steps/96/output.txt` | `2c9260e77d689a82b15bb84afc5527bec8d90d1cf7057420c23a4121aa14392b` |

### Distinction between unmodified binaries, instrumented schedules, and missing historical provenance

1. **What was unmodified in the r3 probes:** `crates/ono/examples/settle.rs`
   (`ROUNDS = 2`, `carry()`, `Order::Drain`) and all remaining workspace Rust
   files from `566bb4a0` (copied from `fix/hello-r3`, whose `crates/` matched
   `566bb4a0`) were compiled unchanged into isolated scratch builds under
   `scratch/isolated/<name>`. The probe driver in `run_red_probes.mjs`
   re-implemented `crates/ono/drive/settle.mjs`'s `findStray()` (lines 222–235)
   and `connection_breaks()` (lines 620–627) state machine without `workerd`.
2. **What was instrumented or mutated in the isolated scratch builds:**
   - **Schedule instrumentation (`HEAR_SCHEDULE_MUTATION`, Probes `1a`, `1b`,
     `2`):** Mutated `crates/onod/src/worker/connection.rs` inside
     `Socket::hear()` to add bounded `poll(&mut [readable(&self.tcp)], Duration::from_millis(500))`
     after `take(text.as_str())?` on `hello`, and added a synthetic
     `Message::Ping(ref payload) if payload.len() == 5 && payload[4] == 1` arm
     calling `let _ = self.web.flush();` followed by bounded
     `poll(&mut [readable(&self.tcp)], Duration::from_millis(500))`. This
     deterministically schedules the legal OS preemption where `talk()` stays
     inside `Socket::hear()` until `Ping(mark, 2)` arrives over loopback TCP.
   - **Correction to r3 wording on `Socket::hear()`:** Unmodified
     `Socket::hear()` (`crates/onod/src/worker/connection.rs:100-134`) does
     **not** call `self.web.flush()` explicitly on `Message::Ping` —
     `tungstenite` internally queues and flushes `Pong` inside `self.web.read()`.
     The explicit `let _ = self.web.flush();` existed only inside
     `HEAR_SCHEDULE_MUTATION`'s synthetic `Message::Ping` arm in
     `run_red_probes.mjs` so `Pong(mark, 1)` reached `carry()` before the
     500 ms `poll(POLLIN)` waited for `Ping(mark, 2)`.
   - **Fault mutations:** Isolated copies of `connection.rs` also injected
     `POSE_AFTER_GREETED` (Probes `1a`, `2`), `POSE_BEFORE_GREETED` (Probes
     `1b`, `3c`), or `DOUBLE_STRAY_DISTINCT` (Probes `3a`, `3b`).
3. **Missing historical provenance in r3 (disclosed, not fabricated):**
   - Neither `task-77.log` nor `steps/96/output.txt` recorded `git rev-parse HEAD`,
     `git status --short`, `git diff`, timestamps, Cargo build stderr, or the
     exact invoked `SPOCK_BIN` path / `spock --version` inside the log files at
     capture time.
   - `run_red_probes.mjs` hardcoded `REPO = "/Users/vera/github/ono-sendai/.worktrees/fix/hello-r3"`
     rather than emitting `HEAD` and worktree status into its JSON output.
   - Those historical omissions cannot be retroactively recreated without
     re-running probes; the original files are preserved verbatim with their
     SHA-256 hashes, while the new round 4 Spock check records complete
     provenance inside `r4-spock-changed.log` and `SHA256SUMS`.

### Summary of preserved r3 probe outcomes (`task-77.log`)

| Probe | Isolated build setup against unchanged `examples/settle.rs` (`ROUNDS = 2`) | Observed evidence (`task-77.log`) | Verdict |
| --- | --- | --- | --- |
| `1a` final step (`Engine` unsent) | `HEAR_SCHEDULE_MUTATION` + `POSE_AFTER_GREETED` (stray stays in `engine.questions.posed`, `is_sent = false`) | `strayAtFinalStep = null`, `decidesBeforeDrain = 0`, `drained` at event `#5`, late `decide` (`a7f309cb-...`) at event `#8` | **RED confirmed:** missed on final step |
| `1b` final step (`Outgoing` queued by `hands`) | `HEAR_SCHEDULE_MUTATION` + `POSE_BEFORE_GREETED` (`hands` drains stray into `connection.outgoing.queue`; `engine` has 0 unsent) | `strayAtFinalStep = null`, `drained` at event `#5`, late `decide` (`9e05c3e0-...`) at event `#6` | **RED confirmed:** missed even when `engine` has 0 unsent |
| `2` pre-disconnect wipe | `HEAR_SCHEDULE_MUTATION` + `POSE_AFTER_GREETED` followed by `connection_breaks` (`isOpen = false; stray = null; questions = []`) | `strayBeforeDisconnect = null`, `strayAfterDisconnect = null`, `questionsAfterDisconnect = 0`, `ignoredLateDecides = 1` | **RED confirmed:** wiped by disconnect |
| `3a` double stray (guard enabled) | `DOUBLE_STRAY_DISTINCT` (two distinct unasked `decide`s, no schedule mutation) | Throws `"nobody waits for these decisions: [...]"`, 2 decides seen (`cfdba706-...`, `fea2c2a1-...`) | Guard fires when exercised |
| `3b` double stray (guard removed) | `DOUBLE_STRAY_DISTINCT` with `settle.mjs:232` disabled in harness | Returns snapshot with `keptStrayMessage = "m-stray-2"`, `totalUnclaimedDecides = 2`; 0/59 committed tests and 0/5 `settle-gaps.mjs` cases cover line 232 | **RED confirmed:** silent overwrite undetected by committed suite |
| `3c` colliding stray (`run_is_stopped` + stray) | `POSE_BEFORE_GREETED` + pre-populated `stray` (`prior-run-stopped-req`) | With guard: throws `"nobody waits for these decisions: [...]"`; without guard: overwrites with `m-stray` | **RED confirmed:** collision path untested by committed suite |

### Critical finding from Probe `1b`

`Connection::obey(WorkerMessage::Hello)` (via `outgoing.greeted`) and
`Connection::answer()` both call `outgoing.add_news(engine)` on the **`hands`
thread**, not the `talk()` thread. Once `hands` drains a posed question from
`engine.questions.posed` into `connection.outgoing.queue`, `engine` has 0 unsent
questions, yet the `decide` frame has not been written to TCP if `talk()` is
currently inside `Socket::hear()` or backpressured by `WouldBlock`. An
`Engine`-only check therefore still misses `hands`-queued and backpressured
strays.

## 3-stage causal drain barrier design (closing async inbox & generation gaps)

Replace the `ROUNDS = 2` ping heuristic with a generation-scoped **3-stage
causal barrier** covering the full inbound-and-outbound delivery pipeline:

```text
Order::Tell (carry) ──(TCP FIFO)──► Socket::hear() ──(pass_on)──► inbox ──(hands)──► Engine::questions.posed ──(add_news)──► Connection::outgoing.queue ──(say)──► TCP FIFO ──(carry)──► settle.mjs
```

### Stage 1: `PreDrain` wire ping (closing the async `Order::Tell` / `hands` inbox boundary)

On `hello_comes`, `run_hears_the_list`, `run_hears_the_answer`, and
`agent_hears_the_answer`, `settle.mjs` already waits until `hands` has
processed the inbound message and unblocked the caller. Only
`worker_hears_a_stray` (`crates/ono/drive/settle.mjs:654-658`) sends
`Order::Tell(DecideResult)` without waiting for `hands`.

To cover unawaited `Order::Tell` frames cleanly:
1. `settle.mjs` sends `order("drain", { mark, generation })`.
2. In `crates/ono/examples/settle.rs`, `Order::Drain { mark, generation }` first
   checks `rig.gate.current_generation() == Some(generation)` and enqueues
   `ToOnod::PreDrain { mark, ack }` into `Gate`'s FIFO `orders` channel behind
   any prior `ToOnod::Text` from `Order::Tell`, waiting up to `DRAIN_TIMEOUT`
   for `ack`.
3. `carry()` writes every queued `ToOnod::Text` to TCP before writing
   `Message::Ping([0, a, b, c, d])` (tag byte `0` = `PreDrain`).
4. In `onod`, `Socket::hear()` reads every prior `Message::Text` from TCP in
   FIFO order and calls `pass_on()` — which increments `inbox_enqueued` before
   `orders.send(heard)` — before reading `Message::Ping([0, ...])` and flushing
   `Pong([0, ...])`.
5. When `carry()` receives `Pong([0, a, b, c, d])`, it signals `ack(Ok(()))`.
   If `carry()` disconnects or exits first, it signals `ack(Err("disconnected"))`
   so `Order::Drain` emits `drain_failed` immediately.

### Stage 2: Generation-scoped `inbox` quiescence + Dekker `talk()` flush on `Desk`

#### Minimal test-only seam and exact production footprint

Synchronization **cannot** be confined solely to `examples/settle.rs` and
`settle.mjs`: `Socket::hear()` loops `self.web.read()` until `WouldBlock` with
no wire frame forcing early exit, `Outgoing` is private and mutated by `hands`,
fixed `Ping` rounds are unsound for any finite `ROUNDS`, `Engine`-only checks
miss `hands`-queued frames (Probe `1b`) and backpressure, and sleeps violate
`settle.mjs`'s evidence-based contract. Neither `crates/onod/Cargo.toml` nor
`crates/ono/Cargo.toml` defines Cargo features; this seam follows the existing
`WorkerClock` / `looks::Desk` / `Daemon::is_greeted` / `#[doc(hidden)] drive_say_with`
conventions and places the new entrypoint behind `#[doc(hidden)]` on `Desk`
rather than widening `Daemon`'s public API.

Exact production-binary footprint (avoiding any `"zero-production-impact"`
overstatement):
- **Memory:** 6 `AtomicU64` + 1 `AtomicBool` on `Shared` (`connection_epoch`,
  `inbox_enqueued`, `inbox_handled`, `flush_wanted`, `flushed_epoch`,
  `flush_done`, `outgoing_clean`; 56 bytes aligned) and 1 `u64` (`epoch`; 8
  bytes) on `Connection`.
- **Production hot path (`flush_wanted == 0`):**
  - `talk()`: 1 `Ordering::SeqCst` load (`flush_wanted`) per loop iteration,
    plus 1 atomic store (`outgoing_clean = false`) when `!outgoing.is_empty()`
    under the already-held `engine` lock.
  - `pass_on()` / `hands`: 1 `Ordering::SeqCst` `fetch_add` per valid inbound
    worker message in `pass_on()`; 1 `Ordering::SeqCst` `fetch_add` + 1
    `Ordering::SeqCst` load (`flush_wanted == 0`, skipping mutex and condvar)
    after `connection.take()` in `hands`.
  - `connection::serve()` on connect: 1 `fetch_add` + 3 atomic stores inside the
    existing `change(shared, ...)` lock.
  - **Zero** extra mutex acquisitions, **zero** heap allocations, **zero**
    condvar notifications, **zero** wire-protocol changes, and **zero**
    behavioral changes in production `onod`.

#### Exact seam definitions

1. **`Engine::has_unsent_questions(&self) -> bool`**
   (`crates/onod/src/engine/deciding.rs`): returns
   `self.questions.posed.values().any(|p| !p.is_sent && p.told.is_none())`.
2. **`Outgoing::is_empty(&self) -> bool`**
   (`crates/onod/src/worker/outgoing.rs`): returns `self.queue.is_empty()`.
3. **Per-connection & flush atomics on `Shared`** (`crates/onod/src/daemon.rs`):
   - `begin_connection(&self, outgoing_empty: bool) -> u64` (called inside
     `connection::serve()`'s `change(shared, ...)` lock, strictly after any
     prior connection's `hands.join()`): increments `connection_epoch` (`SeqCst`),
     resets `inbox_enqueued = 0` and `inbox_handled = 0`, and stores
     `outgoing_clean = outgoing_empty`.
   - `mark_outgoing_dirty(&self)`: stores `outgoing_clean = false` (`SeqCst`);
     called under the already-held `engine` lock whenever `Outgoing` is left
     non-empty (`add_news`, `greeted`, `not_greeted`, `answer`, `add_activity`).
   - `note_inbox_enqueued(&self)`: increments `inbox_enqueued` (`SeqCst`) in
     `pass_on()` after JSON parsing succeeds and immediately before
     `orders.send(heard)`.
   - `note_inbox_handled(&self)`: increments `inbox_handled` (`SeqCst`) in
     `hands` after `connection.take(&state, heard)` completes; only if
     `self.flush_wanted.load(Ordering::SeqCst) != 0` does it acquire
     `self.engine()` and call `self.changed.notify_all()`.
   - `request_flush(&self) -> u64`: `self.flush_wanted.fetch_add(1, Ordering::SeqCst) + 1`,
     followed by `self.announce()` (writes a byte to `waker`).
   - `note_flushed(&self, epoch: u64, seq: u64, is_outgoing_empty: impl FnOnce() -> bool)`:
     acquires `let _engine = self.engine()` **first**, then calls
     `is_outgoing_empty()` (**second**, preserving `connection.rs`'s global
     `engine -> outgoing` lock order). If `connection_epoch == epoch` and
     `is_outgoing_empty()`, updates `(flushed_epoch, flush_done)` (resetting
     `flush_done` to `seq` when `flushed_epoch != epoch`, else `fetch_max(seq)`),
     stores `outgoing_clean = true`, and calls `self.changed.notify_all()`.
4. **Hook in `talk()`** (`crates/onod/src/worker/connection.rs`):
   - Immediately **after** `drain(woken)` and **before** locking `engine` for
     `outgoing.add_news(&mut engine)`:
     `let flush_seq = connection.shared.flush_wanted();`
   - Immediately **after** `say(connection, socket)`:
     ```rust
     if !blocked && flush_seq != 0 {
         connection.shared.note_flushed(connection.epoch, flush_seq, || {
             connection.outgoing().is_empty()
         });
     }
     ```
   - Note: `connection.epoch` is a per-`Connection` `u64` initialized from
     `shared.begin_connection(...)` in `connection::serve()`.
5. **`#[doc(hidden)] pub fn wait_worker_flushed(&self, timeout: Duration) -> io::Result<bool>`**
   on **`Desk`** (`crates/onod/src/daemon/looks.rs`):
   - Computes `deadline = Instant::now() + timeout` and locks `engine = self.0.engine()?`:
     1. If `!engine.has_connection()` -> return `Ok(false)`.
     2. Capture `start_epoch = self.0.connection_epoch()` and
        `inbox_target = self.0.inbox_enqueued()`.
     3. Call `let mut target = self.0.request_flush();` (ensures `flush_wanted != 0`
        so `hands` will notify `changed` on completion).
     4. **Phase 2a (`WaitingInbox`):** While `self.0.inbox_handled() < inbox_target`,
        check `!engine.has_connection() || self.0.connection_epoch() != start_epoch`
        (`return Ok(false)`) and wait on `self.0.changed.wait_timeout(engine, left)`
        (returning `Err(TimedOut)` with diagnostic counters if `left.is_zero()`).
     5. **Phase 2b (`WaitingFlush`):** Once `inbox_handled >= inbox_target`,
        call `target = self.0.request_flush()` so `talk()` must run a fresh
        `add_news` + `say()` cycle strictly **after** `hands` finished `obey()`.
        Loop on `changed.wait_timeout(engine, left)`:
        - If `!engine.has_connection() || self.0.connection_epoch() != start_epoch`
          -> return `Ok(false)` (catches both mid-drain disconnect and rapid
          disconnect + reconnect to `start_epoch + 1`).
        - If `self.0.flushed_epoch() == start_epoch && self.0.flush_done() >= target`:
          - If `!engine.has_unsent_questions() && self.0.outgoing_clean()` ->
            return `Ok(true)`.
          - Otherwise (a concurrent question was posed during flush — or drained
            by `talk()` into `Outgoing` and stalled by `WouldBlock`, leaving
            `outgoing_clean == false`, the exact race caught by Spock in round 4)
            -> bump `target = self.0.request_flush()` and keep waiting.
        - If `deadline` expires -> return `Err(io::Error::new(io::ErrorKind::TimedOut, ...))`
          with `(start_epoch, target, flushed_epoch, flush_done, inbox_target, inbox_handled, has_unsent, outgoing_clean)`.

#### Async boundary scope after Stage 1 + Stage 2

Every message processed synchronously on the `hands` thread (`Hello`,
`UnresolvedList`, `DecideResult`, `RestartResult`, `InboxResult`,
`LookUpResult`, `Deliver`, `Stop`, `Confirm`, `Settle`, `Clear`, `Refused`,
etc.) is completely enclosed by Stage 1 (`PreDrain`) + Stage 2a (`WaitingInbox`).
Only `WorkerMessage::HostCommand` (`self.admit(...)`, which spawns per-session
worker threads for Rex open/delete/park/adopt commands) runs outside `hands`;
`settle` never sends `HostCommand`, and `HostCommand` never poses
`Question::Decide`.

#### Correctness proof (Dekker + `outgoing_clean` + TCP FIFO)

- **No lost `talk()` wakeup (Dekker):** `talk()` calls `drain(woken)` before
  `flush_wanted.load(SeqCst)`; `request_flush()` calls
  `flush_wanted.fetch_add(1, SeqCst)` before `waker.write(&[0])`. If `talk()`
  reads `flush_seq < target`, `drain(woken)` happened before `waker.write`, so
  `woken` is readable at `socket.wait()` and forces an immediate next iteration.
- **No lost `hands` wakeup (Dekker):** `wait_worker_flushed` bumps `flush_wanted`
  to `>= 1` before checking `inbox_handled < inbox_target`; `hands` increments
  `inbox_handled` (`SeqCst`) before reading `flush_wanted` (`SeqCst`). If
  `hands` finishes after `flush_wanted` was bumped, `hands` acquires `engine`
  and notifies `changed`.
- **No stale flush across concurrent pose + backpressure (caught by Spock in r4):**
  When checking `ConcurrentDuringFlush` in round 4 without `outgoing_clean`,
  Spock produced a 12-step counterexample: `talk()` finished `target = 1`
  (`flush_done = 1`) right after a concurrent `pose()`, looped around, moved the
  new stray from `Engine` into `Outgoing` (making `!has_unsent_questions()`
  true), and hit `WouldBlock` in `say()`; `wait_worker_flushed` then wrongly
  observed `flush_done >= 1 && !has_unsent_questions()` while the stray was
  stuck in `Outgoing`. Requiring `outgoing_clean` (cleared under `engine` lock
  on every non-empty `Outgoing` mutation and set to `true` only under `engine`
  lock inside `note_flushed` when `!blocked && is_outgoing_empty()`) closes this
  race completely.
- **No cross-generation stale satisfaction:** `connection_epoch != start_epoch`
  forces `Ok(false)` even if disconnect + reconnect completed before
  `wait_worker_flushed` re-acquired `engine`, and `flushed_epoch == start_epoch`
  prevents a prior connection's `flush_done` from satisfying a new connection.

### Stage 3: Generation-scoped `PostDrain` ping and immediate `drain_failed`

- Remove `const ROUNDS: u8 = 2;` and multi-round resend logic from
  `crates/ono/examples/settle.rs`.
- Add `const DRAIN_TIMEOUT: Duration = Duration::from_secs(4);` (strictly less
  than `WATCHDOG = 5_000 ms` in `settle.mjs`, so a real flush timeout surfaces
  its structured `TimedOut` diagnostic instead of being masked by `WATCHDOG`).
- In `Order::Drain { mark, generation }`:
  1. Verify `rig.gate.current_generation() == Some(generation)` and run Stage 1
     (`PreDrain` ping) with `DRAIN_TIMEOUT`; on mismatch/disconnect/timeout emit
     `{"run": runs, "type": "drain_failed", "generation": generation, "mark": mark, "reason": ...}`
     and return without emitting `drained`.
  2. Call `rig.daemon.desk().wait_worker_flushed(DRAIN_TIMEOUT)`. On `Ok(false)`
     or `Err(e)`, immediately emit `drain_failed` with the exact reason and do
     not emit `drained`.
  3. Call `rig.gate.orders_for(generation, ToOnod::PostDrain { mark })`, which
     checks under `gate.line` lock that `line.current` is still on `generation`.
     If it returns `false`, emit `drain_failed` immediately.
  4. `carry()` tracks pending `PostDrain` marks, sends one
     `Message::Ping([1, a, b, c, d])`, and on `Pong([1, a, b, c, d])` emits
     `{"run": run, "type": "drained", "generation": generation, "mark": mark}`.
     If `carry()` exits before receiving `Pong`, it emits `drain_failed` for
     every pending `PreDrain`/`PostDrain` mark immediately.
- In `crates/ono/drive/settle.mjs`:
  - `case "drained": if (message.generation === generation) drained = message.mark; return;`
  - `case "drain_failed": if (message.generation === generation) fails(new Error(\`drain ${message.mark} failed (gen ${message.generation}): ${message.reason}\`)); return;`
  - Because `shown()` checks `if (trouble) throw trouble;` immediately, mid-drain
    disconnects and flush timeouts exit 1 with `{ error }` and no `state` in
    milliseconds instead of waiting 5 s for `WATCHDOG`.

### Double-stray error boundary, stale-socket cleanup, and Low fixes

1. **Double-stray guard (`crates/ono/drive/settle.mjs:230-234`):** Keep the
   guard throwing `"nobody waits for these decisions: ..."` so `settle.mjs`
   runs `cleanUp()`, prints `{ error }` with no `state`, and exits 1. Verify via
   `settle-gaps.mjs` / `Gaps` / `missing_evidence_drive` (asserting no `state`,
   `/^nobody waits for these decisions:/`, exit code 1, and `ESRCH` for the
   process group).
2. **`stray_decision_drive` (`specs/settle.spock`):** Set `coverage = strict;`
   during implementation so Spock enforces execution of `worker_hears_a_stray`.
3. **Stale WebSocket listener guard + per-send/per-connection `answers` scoping
   (`crates/ono/drive/settle.mjs`):**
   - In `plugIn()`: call `answers.clear()`, and guard the `"message"` listener
     with `if (socket !== wire) return;` so late buffered frames from an old
     WebSocket can never overwrite `hello` or repopulate `answers`.
   - In `connection_breaks()` and `end()`: close the old socket
     (`const old = wire; wire = null; try { old?.close(); } catch {}`) and call
     `answers.clear()`.
   - In `toWorker(question)`: `answers.delete(request)` before `wire.send(...)`
     and `answers.delete(request)` upon consuming the reply in `eventually(...)`.
   - Boundary note: single-threaded sequential `toWorker()` awaits send 1's
     reply before send 2 starts, so a late reply from send 1 arriving on the
     same connection *between* `answers.delete(request); wire.send(...)` and
     send 2's reply is unreachable in sequential `toWorker()`.
4. **Scope note on `ask_unresolved`:** Consistent with `specs/settle.spock`'s
   `stray: Option<Question>` modeling decisions only, `findStray()` inspects
   `asked.type === "decide" && !isClaimed`.

## Spock models, controls, and nonvacuous counts (round 4)

Updated in `specs/settle.spock` (all 80 original pre-r3 models and all 59 drive
`test` blocks untouched for this design review; 33 new/updated design models
checked in full):

- **`stray_before_disconnect`** (on `State`): deterministic 4-step schedule
  (`connection_breaks -> connects(New) -> hello_comes -> connection_breaks`)
  tightened with `breaks_initial` (`losses == 0 && link == Up(New)`) so every
  step has strictly 1 enabled branch.
- **`colliding_stray_schedule`** (on `State`, inheriting `driven_given_up`):
  deterministic 8-step schedule verified from real `State::init`:
  `ono_settle -> worker_lists -> run_hears_the_list -> person_gives_the_password -> run_is_stopped -> ono_settle -> worker_lists -> run_hears_the_list`,
  with witness `a_second_decision_runs_beside_a_stray` proving step 8 reaches
  `self.stray != None && self.run.stage == Asks && self.run.question != None`.
- **`StrayProbe` / `observing_stray`**: expanded to model `PreDrain` + `hands`
  `inbox` quiescence (`AsyncInbox`), `0..=2` flush epochs with
  `ConcurrentDuringFlush` retry + `outgoing_clean`, per-connection
  `conn_epoch`/`drain_epoch`/`flushed_epoch` across mid-drain reconnects,
  `TwoSimultaneous`/`CollidingStray` starting in both `InEngine` and
  `InOutgoing`, and backpressure witnesses for both `UnsentInEngine` and
  `QueuedByHands`.
- **`AnswerScope` / `scoping_worker_answers`**: extended with
  `KeepOldSocketListener` (`stale_socket_pollutes_answers`) proving that
  clearing `answers` on reconnect without closing/guarding the previous socket
  still permits stale gen-1 replies to satisfy gen-2 sends.

Checked on Mac via:
`heavy run --memory 2 --cores 1 -- node /Users/vera/.gemini/antigravity-cli/brain/7c1eec95-4c1c-48c7-b90d-7b354f2ddcbb/scratch/check_changed_models.mjs`
using `checkReports` and cached fallback Spock `v0.18.0` (**33 expectations
matched: 4 models checked in full, 29 expected counterexamples**, exit 0; raw
provenance log saved in `r4-spock-changed.log`).

| Model | Kind | Distinct states | Depth | Expected / Matched outcome |
| --- | --- | ---: | ---: | --- |
| `stray_before_disconnect` | Full `State` schedule | 5 | 5 | `ok` |
| `a_greeting_precedes_disconnect` | Reachability witness | 5 | 5 | `step_property(State::no_greeting_precedes_disconnect)` |
| `colliding_stray_schedule` | Full `State` schedule (`driven_given_up`) | 9 | 9 | `ok` |
| `a_second_decision_runs_beside_a_stray` | Reachability witness | 9 | 9 | `invariant(State::no_second_decision_beside_stray)` |
| `observing_stray` | Full 3-stage causal-barrier model | 4,770 | 21 | `ok` |
| `drain_without_barrier` | Negative control (`NoBarrier`) | 132 | 3 | `invariant(StrayProbe::single_stray_never_missed)` |
| `two_ping_rounds_misses_final_step` | Negative control (`PingRoundsTwo`) | 1,254 | 8 | `invariant(StrayProbe::no_final_step_miss)` |
| `two_ping_rounds_wiped_before_disconnect` | Negative control (`PingRoundsTwo`) | 1,286 | 8 | `invariant(StrayProbe::no_stray_wiped_unseen_by_disconnect)` |
| `engine_check_alone_misses_hands_queue` | Negative control (`EngineOnly`) | 369 | 5 | `invariant(StrayProbe::single_stray_never_missed)` |
| `flush_without_wire_ping_misses_in_flight` | Negative control (`FlushWithoutPing`) | 724 | 6 | `invariant(StrayProbe::single_stray_never_missed)` |
| `backpressure_breaks_flush_barrier` | Negative control (`IgnoreBackpressure`) | 1,713 | 8 | `invariant(StrayProbe::single_stray_never_missed)` |
| `skipping_inbox_wait_misses_async_tell` | Negative control (`IgnoreInbox`) | 1,791 | 8 | `invariant(StrayProbe::single_stray_never_missed)` |
| `missing_retry_misses_concurrent_pose` | Negative control (`IgnoreConcurrentRetry`) | 2,286 | 9 | `invariant(StrayProbe::single_stray_never_missed)` |
| `ignoring_epoch_satisfies_stale_drain` | Negative control (`IgnoreEpochOnReconnect`) | 2,029 | 9 | `invariant(StrayProbe::disconnect_during_drain_never_snapshots)` |
| `double_stray_overwrite_emits_snapshot` | Negative control (`OverwriteDoubleStray`) | 2,346 | 9 | `invariant(StrayProbe::double_stray_never_emits_snapshot)` |
| `disconnect_during_drain_fabricates_snapshot` | Negative control (`DrainOnDisconnect`) | 256 | 4 | `invariant(StrayProbe::disconnect_during_drain_never_snapshots)` |
| `causal_barrier_catches_final_step_engine_stray` | Reachability witness | 2,504 | 10 | `invariant(StrayProbe::no_final_step_engine_stray_caught)` |
| `causal_barrier_catches_hands_queued_stray` | Reachability witness | 2,576 | 10 | `invariant(StrayProbe::no_hands_queued_stray_caught)` |
| `causal_barrier_catches_async_inbox_stray` | Reachability witness | 3,730 | 13 | `invariant(StrayProbe::no_async_inbox_stray_caught)` |
| `causal_barrier_retries_concurrent_pose` | Reachability witness | 4,386 | 15 | `invariant(StrayProbe::no_concurrent_retry_stray_caught)` |
| `causal_barrier_catches_stray_before_disconnect` | Reachability witness | 2,540 | 10 | `invariant(StrayProbe::no_pre_disconnect_stray_caught)` |
| `causal_barrier_survives_backpressure` | Reachability witness (`UnsentInEngine`) | 3,662 | 13 | `invariant(StrayProbe::no_backpressured_stray_caught)` |
| `causal_barrier_survives_hands_backpressure` | Reachability witness (`QueuedByHands`) | 3,335 | 12 | `invariant(StrayProbe::no_backpressured_hands_stray_caught)` |
| `simultaneous_double_stray_fails_cleanly` | Reachability witness | 2,844 | 10 | `invariant(StrayProbe::no_simultaneous_double_stray_errors)` |
| `colliding_stray_fails_cleanly` | Reachability witness | 2,894 | 10 | `invariant(StrayProbe::no_colliding_stray_errors)` |
| `mid_drain_disconnect_fails_cleanly` | Reachability witness | 127 | 3 | `invariant(StrayProbe::no_mid_drain_disconnect_errors)` |
| `mid_drain_reconnect_fails_cleanly` | Reachability witness | 254 | 4 | `invariant(StrayProbe::no_mid_drain_reconnect_errors)` |
| `scoping_worker_answers` | Full answer-scope model | 7 | 4 | `ok` |
| `stale_answer_survives_resend` | Negative control (`KeepAcrossResend`) | 5 | 3 | `invariant(AnswerScope::answer_is_for_this_send)` |
| `stale_answer_survives_disconnect` | Negative control (`KeepAcrossReconnect`) | 6 | 3 | `invariant(AnswerScope::answer_is_for_this_send)` |
| `stale_socket_pollutes_answers` | Negative control (`KeepOldSocketListener`) | 9 | 4 | `invariant(AnswerScope::answer_is_for_this_send)` |
| `fresh_answer_on_resend` | Reachability witness | 6 | 4 | `invariant(AnswerScope::no_fresh_answer_on_resend)` |
| `fresh_answer_after_reconnect` | Reachability witness | 7 | 4 | `invariant(AnswerScope::no_fresh_answer_after_reconnect)` |

## Corrected real-drive replay plan (zero global counters, verified from real reset)

Once independent cross-model review approves this design:

### 1. Implement the 3-stage causal drain barrier & Low fixes

- `crates/onod/src/engine/deciding.rs`: add `pub(crate) fn has_unsent_questions(&self) -> bool`.
- `crates/onod/src/worker/outgoing.rs`: add `pub(super) fn is_empty(&self) -> bool`.
- `crates/onod/src/daemon.rs`: add `connection_epoch`, `inbox_enqueued`,
  `inbox_handled`, `flush_wanted`, `flushed_epoch`, `flush_done`, and
  `outgoing_clean` on `Shared` with `begin_connection`, `mark_outgoing_dirty`,
  `note_inbox_enqueued`, `note_inbox_handled`, `request_flush`, `flush_wanted`,
  `note_flushed`, and getters.
- `crates/onod/src/worker/connection.rs`: add `epoch: u64` on `Connection`
  initialized via `shared.begin_connection(...)` in `serve()`; hook
  `note_inbox_enqueued`, `note_inbox_handled`, `mark_outgoing_dirty`,
  `flush_seq`, and `note_flushed(connection.epoch, flush_seq, || connection.outgoing().is_empty())`.
- `crates/onod/src/daemon/looks.rs`: add
  `#[doc(hidden)] pub fn wait_worker_flushed(&self, timeout: Duration) -> io::Result<bool>`
  on `Desk`.
- `crates/ono/examples/settle.rs`: remove `ROUNDS = 2` and multi-round resend;
  add `DRAIN_TIMEOUT = Duration::from_secs(4)`, generation-scoped
  `Order::Drain { mark, generation }`, `PreDrain` + `PostDrain` wire pings,
  `drained` with `generation`, and immediate `drain_failed` on disconnect,
  epoch mismatch, timeout, or `carry()` exit.
- `crates/ono/drive/settle.mjs`: check `message.generation === generation` on
  `drained` and `drain_failed`; guard `plugIn()` listener with
  `if (socket !== wire) return;`; close old `wire` and clear `answers` on
  `connection_breaks()` and `end()`; clear `answers` in `plugIn()`; delete
  per-request `answers` entry before `wire.send(...)` and upon consumption in
  `toWorker()`.
- `specs/settle.spock`: add `coverage = strict;` to `test stray_decision_drive`.

### 2. Commit per-`Daemon` / per-`Engine` mutants (zero global counters)

Every mutant below is a single unique `[moduleName, before, after]` rule in
`crates/onod/drive/mutant.mjs` with state strictly scoped to one `Daemon` /
`Engine` (so `Order::Reset`, which drops `Rig` and starts a new `Daemon` inside
the same OS process, always resets mutant state cleanly):

1. **`an_independent_stray_is_posed_in_engine`** (`connection` =
   `crates/onod/src/worker/connection.rs`, unique target
   `self.outgoing().greeted(engine, &features);\n                Ok(())`):
   - Fires **only when `self.epoch == 2`** (the 2nd connection on this `Daemon`).
   - Poses **after** `self.outgoing().greeted(engine, &features);` so the stray
     remains unsent in `Engine::questions.posed` (`is_sent = false`).
   - Uses Spock-type-valid decision fields (`message: "Build"`,
     `session: "Builder"`, `attempt: "First"`, `action: SettleAction::Read`,
     `seen: 0`) so `settle.mjs`'s `nameIn`/`attemptOf`/`seenOf` emit valid
     Spock `State` values for clean `expect = diverges` rather than a schema
     deserialization error.
   - **Verified schedule from real `op: "reset"` (`model = stray_before_disconnect`,
     `args = ["driven_run", "an_independent_stray_is_posed_in_engine"]`):**
     - Step 0 (`op: "reset"` -> `begin()`): fresh `Rig` -> `Daemon` -> `Shared`
       (`connection_epoch = 0`); `connect()` opens connection 1 (`self.epoch == 1`);
       `greet()` sends 1st `Hello` (`self.epoch == 2` is `false` -> no stray);
       `settle.mjs:766` snapshots step 0 -> **matches**.
     - Step 1 (`connection_breaks`): `losses = 1`, `link = Down` -> **matches**.
     - Step 2 (`connects(New)`): opens connection 2 (`self.epoch == 2`), no
       `Hello` sent yet -> `steps = 2` (`_matches_before`, `expect = ok`) **passes**.
     - Step 3 (`hello_comes`): sends 2nd `Hello` (`self.epoch == 2`), mutant
       poses stray in `Engine`, `hello_comes` waits for no `decide`, causal
       barrier flushes stray before `drained` -> `steps = 3` (`expect = diverges`)
       diverges cleanly at final step 3 (and `steps = 4` diverges at step 3
       before step 4 `connection_breaks` can wipe it).
2. **`an_independent_stray_is_queued_by_hands`** (`connection`, same unique
   target):
   - Same per-`Connection` `self.epoch == 2` guard and Spock-type-valid
     `Decision`, posed **before** `self.outgoing().greeted(engine, &features);`
     (after line 270 `engine.worker_takes_decisions(...)` has already enabled
     `is_known = true`), so `hands` immediately drains the stray into
     `connection.outgoing.queue` while `engine.has_unsent_questions() == false`.
   - Same verified `stray_before_disconnect` schedule: `_matches_before`
     (`steps = 2`, `expect = ok`), final-step (`steps = 3`, `expect = diverges`),
     and pre-disconnect (`steps = 4`, `expect = diverges`).
3. **`two_decisions_go_out_unasked`** (`deciding` =
   `crates/onod/src/engine/deciding.rs`, unique target
   `self.questions.posed.insert(request.clone(), posed);`):
   - On `Question::Decide(_)`, inserts 2 extra unasked `Posed` entries with
     distinct `new_id()?` request IDs alongside the real `request`.
   - **Verified `settle-gaps.mjs` case `TwoUnaskedDecisions` from real
     `op: "reset"`:**
     - `words: ["driven_given_up", "two_decisions_go_out_unasked"]`
     - `steps`: `[["ono_settle", "Builder", "Read", false], ["worker_lists"], ["run_hears_the_list"], ["person_gives_the_password"]]`
     - Steps 0–3 pose only `Question::Prompts` (`state` returned, no error).
     - Step 4 (`person_gives_the_password`) poses `Question::Decide`, releasing
       2 unclaimed decides -> `findStray()` throws
       `"nobody waits for these decisions: [...]"`, `settle.mjs` exits 1 with
       `{ error }`, no `state`, and `ESRCH` for the process group.
4. **`a_stray_collides_with_given_up`** (`deciding`, same unique target
   `self.questions.posed.insert(request.clone(), posed);`):
   - Uses a per-`Engine` sentinel inside `self.questions.posed` (key
     `"__mutant_saw_decide"` with `is_sent: true, told: Some(Err(String::new()))`):
     - On the **1st** `Question::Decide` on this `Engine`, inserts only the
       sentinel and the real `request` (no extra stray).
     - On the **2nd** `Question::Decide` on this `Engine`, sees the sentinel
       and inserts **1** extra unasked `Posed` (`new_id()?`) alongside the real
       `request`.
   - Verified across every `.posed` access in `crates/onod/src/engine/deciding.rs`
     (lines 79, 156, 162, 173, 180, 181, 186, 197): the sentinel is ignored by
     `drain_questions()`, `has_unsent_questions()`, `tell()`, `told()`,
     `forget_question(&real_request)` (surviving `run_is_stopped`!), and
     `end_questions()`, and is dropped cleanly on every `Order::Reset`. Zero
     global counters and no new model config in `settle.mjs`.
   - **Verified `settle-gaps.mjs` case `CollidingStray` from real `op: "reset"`
     (matches `colliding_stray_schedule` in `specs/settle.spock`):**
     - `words: ["driven_given_up", "a_stray_collides_with_given_up"]`
     - `steps`:
       1. `["ono_settle", "Builder", "Read", false]` (`Question::Prompts` -> ok)
       2. `["worker_lists"]` -> ok
       3. `["run_hears_the_list"]` (`AtPassword`, no approval file yet -> ok)
       4. `["person_gives_the_password"]` (writes `settle.json`, poses 1st
          `Question::Decide` `d1`, records sentinel, poses NO extra stray -> ok;
          does **not** fail early at `settle-gaps.mjs:50`)
       5. `["run_is_stopped"]` (populates `stray = d1`, kills 1st `ono settle`,
          sentinel survives `forget_question` -> ok with `stray: Some(d1)`)
       6. `["ono_settle", "Builder", "Read", false]` (2nd `ono settle`,
          `Question::Prompts` -> ok)
       7. `["worker_lists"]` (`First` is still unresolved on worker -> ok)
       8. `["run_hears_the_list"]` (2nd `ono settle` finds `settle.json` from
          step 4 at `prompt.rs:79`, immediately poses 2nd `Question::Decide`
          `d2` without `PASSWORD` -> mutant sees sentinel and inserts 1 extra
          unclaimed `decide` `d_extra` -> `run` claims `d2` -> `findStray()`
          sees `d_extra` collide with active `stray = d1` and throws
          `"nobody waits for these decisions: [d1, d_extra]"` -> exit 1, no
          `state`, `ESRCH`).
5. **Update `Gaps` (`0..=7`) and `missing_evidence_drive` (`steps = 7`)** in
   `specs/settle.spock` together with `crates/ono/drive/settle-gaps.mjs` during
   implementation (kept at `0..=5` in this design commit so `missing_evidence_drive`
   stays consistent with unchanged `settle-gaps.mjs`).
6. **Post-implementation verification:** Re-run the `HEAR_SCHEDULE_MUTATION`
   preemption schedule against the implemented 3-stage barrier (turning Probes
   `1a`/`1b`/`2` **GREEN**), plus full repository gates (`cargo fmt --check`,
   `cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `cargo test --workspace --locked`, `pnpm typecheck`, `pnpm test`,
   `node tools/spock/check.mjs specs/settle.spock`, and
   `node tools/spock/check.mjs --drives-only specs/settle.spock`).

- **Stage 2 (`#[doc(hidden)] Desk::wait_worker_flushed` in `crates/onod/src/daemon/looks.rs`):**
  - Implementation obligations from `REVIEW-hello-r4.md` satisfied:
    1. **Single shared deadline (Obligation 1):** `Order::Drain { mark, generation }`
       computes one `deadline = Instant::now() + DRAIN_TIMEOUT` (4 s < 5 s
       `WATCHDOG`) and passes `deadline.saturating_duration_since(Instant::now())`
       to both Stage 1 (`PreDrain`) and Stage 2 (`wait_worker_flushed`), failing
       immediately with `drain_failed` if the shared budget expires.
    2. **`carry()` exit draining & `clear_if` (Obligation 2):** On `carry()`
       exit, `gate.clear_if(generation)` clears `line.current` if it still
       belongs to this connection, then drains all remaining unread orders from
       `told` so every pending `PreDrain` / `PostDrain` fails immediately with
       `drain_failed` instead of waiting 5 s for `WATCHDOG`.
    3. **No idle `notify_all()` churn & all `Connection` constructors (Obligation 3):**
       `Shared` adds `inbox_waiters: AtomicU64` (scoped by an RAII
       `InboxWaitGuard` active only during `WaitingInbox`), so `hands`'s
       `note_inbox_handled()` skips `engine` lock and `notify_all()` whenever no
       waiter is in `WaitingInbox`. `note_flushed()` checks `(flushed_epoch ==
       epoch && flush_done >= seq && outgoing_clean)` with `Ordering::SeqCst`
       before acquiring `engine` lock (skipping idle lock/notify churn while
       preserving Dekker ordering), and only notifies when state actually
       changed. All four `Connection` constructors (`serve()`, `drive_say_with`,
       and the two unit tests) initialize `epoch`.
    4. **Wording & scope clarifications (Obligation 4):**
       - The literal `"Build"`, `"Builder"`, and `"First"` values in the
         `stray_before_disconnect` mutants do not match generated runtime IDs;
         they pass through `settle.mjs`'s `nameIn`/`attemptOf` `?? id` fallback
         (and `0 > undefined === false -> 0` in `seenOf`) to produce valid Spock
         `State` variants for `expect = diverges` on step 3.
       - `StrayProbe` models `reconnect_during_flush` (in `WaitingFlush`), not
         `reconnect_during_inbox` (in `WaitingInbox`); the real
         `Desk::wait_worker_flushed` checks `!engine.has_connection() ||
         connection_epoch() != start_epoch` in both `WaitingInbox` and
         `WaitingFlush`.
       - `outgoing_clean` uses `Ordering::SeqCst` so the lock-free fast-path
         skip in `note_flushed()` is sound alongside the `engine`-mutex writes.
       - In the round 4 design checkpoint (`r4-spock-changed.log`),
         `check_changed_models.mjs` ran `--model` on the 33 changed/added models
         only (the 80 unchanged models were last checked in
         `r3-historical/output.txt`).
  - Note on `coverage = partial` for `State` drives: Spock `v0.18.0`'s
    `coverage = strict` rejects any `State` drive because `settle.mjs` omits 8
    ghost invariant fields (`knows`, `not_a_persons`, `another_attempt`,
    `unseen_turn`, `without_a_password`, `said_what_is_false`,
    `older_was_asked`, `called_old_too_soon`) from `snapshot()`. Therefore
    `stray_decision_drive` and `stray_before_disconnect_drive` keep
    `coverage = partial` (with full action coverage `6/6` and `3/3` verified in
    drive output), while `missing_evidence_drive` (`Gaps`, `fields 2/2`, 7 gaps)
    enforces `coverage = strict`.

## Implementation verification evidence (round 4 implementation)

### Spock pin status

- **Current implementation shared Spock pin:**
  `ae81bd8a1de8d52e6fc404f1616b90f50d9c02f7` — **not cached** locally
  (`~/.cache/spock`, `~/.cache/spock-source`, `~/.cache/axo/spock`).
- **Prior shared Spock pins (none cached locally):**
  - Round 4 design review (`REVIEW-hello-r4.md`): `5543bca875a767dec2c00694877514006f4ae878`
  - Round 4 design (`d3276954`): `d8f93dbcfcf3dcff96a6b479c523f48b2adba506`
  - Round 3 review (`REVIEW-hello-r3.md`): `8df087bf6788620f894f81dffd2b223fb3f2302f`
  - Round 3 design (`8b0e9a32`): `069d9ac2ebdcb153ac82be79cf437dd95615f6bf`
  - Round 2 review (`REVIEW-hello-r2.md`): `e09c3a49540addcb1b1a6a4e5882bcca963cb928`
- **Cached fallback executed (offline only, no Spock builds):** CI's
  checksum-pinned Spock `v0.18.0` (`spock 0.18.0`) at
  `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock`, SHA-256
  `7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13`.

### Verification results (`CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, Mac `heavy`, offline)

1. **Focused Rust, JS, and discovery checks (`r4-impl-focused.log`):**
   - `cargo fmt --check`: exit 0.
   - `cargo clippy --offline --locked -p onod --lib -- -D warnings`: exit 0.
   - `cargo clippy --offline --locked -p ono --example settle -- -D warnings`: exit 0.
   - `cargo test --offline --locked -p onod --lib -- daemon::looks::tests`: **3 passed, 0 failed**.
   - `cargo test --offline --locked -p onod --lib -- engine::deciding::tests`: **5 passed, 0 failed**.
   - `cargo test --offline --locked -p onod --lib -- worker::connection::tests`: **3 passed, 0 failed**.
   - `cargo test --offline --locked -p onod --lib -- worker::outgoing::tests`: **1 passed, 0 failed**.
   - `cargo test --offline --locked -p ono --bin ono -- settle::prompt::tests`: **8 passed, 0 failed**.
   - `node --test tools/spock/discover.test.mjs`: **4 passed, 0 failed** (re-verified on final `specs/settle.spock`).
   - `node --test tools/test-group.test.mjs`: **9 passed, 0 failed**.
   - `pnpm typecheck`: exit 0.
2. **GREEN replay of instrumented red schedules (`r4-green-replay.log`):**
   - `probe_1a_green_engine_unsent`: `GREEN_CAUGHT_ON_FINAL_STEP` (`decideIdx: 7 < drainedIdx: 8`, `drainedGeneration: 1`).
   - `probe_1b_green_outgoing_queued`: `GREEN_CAUGHT_FROM_OUTGOING_QUEUE` (`decideIdx: 5 < drainedIdx: 8`, `drainedGeneration: 1`).
   - `probe_2_green_caught_before_disconnect`: `GREEN_CAUGHT_BEFORE_DISCONNECT_WIPE`.
   - `probe_4_green_async_inbox_tell`: `GREEN_CAUGHT_ASYNC_INBOX_STRAY` (`decideIdx: 7 < drainedIdx: 8`).
   - `probe_5_green_fast_drain_failed`: `GREEN_FAST_DRAIN_FAILED` (`elapsedMs: 0 ms`).
3. **Affected Spock models (`r4-impl-spock-models.log`):**
   - **36 expectations matched: 6 models checked in full, 30 expected counterexamples** (includes updated `driven_without_evidence` 8 states / depth 8, `every_gap_is_driven` 8 states / depth 8, `stray_decision`, `stray_before_disconnect`, `colliding_stray_schedule`, `StrayProbe` 4,770 states / depth 21, and `AnswerScope`).
4. **Full real `specs/settle.spock` drives with `workerd` (`r4-impl-settle-drives.log`):**
   - `node tools/spock/check.mjs --drives-only specs/settle.spock`: **66 passed, 0 failed in 610.01 s** (exit 0).
   - Includes `missing_evidence_drive` (all 7 gaps including `TwoUnaskedDecisions` and `CollidingStray`, `coverage = strict`, `actions 1/1, fields 2/2`), `stray_decision_drive` (`actions 6/6`), `stray_before_disconnect_drive` (`actions 3/3`), and all 6 new independent-stray `_matches_before` (`steps = 2`), final-step (`steps = 3`), and pre-disconnect (`steps = 4`) drives.

### Outstanding gates before landing on `main`

1. **Independent implementation review** on this commit.
2. **Full workspace build/clippy/test & `pnpm test`** (intentionally deferred on this Mac under 79 GiB disk pressure; focused checks and full `settle` drives ran here).
3. **77 unchanged pre-r3 models in `specs/settle.spock`** (not re-run in this round; last checked in `r3-historical/output.txt`).
4. **Shared Spock pin `ae81bd8a1de8d52e6fc404f1616b90f50d9c02f7` uncached/untested** (fallback `v0.18.0` used offline).
5. **Linux / Boat / CI execution** of `specs/settle.spock` and workspace gates (all runs here were on macOS `darwin-arm64`).
6. **Out-of-scope async boundary (`HostCommand`):** `WorkerMessage::HostCommand` spawns per-session Rex threads outside `hands`; `settle` never sends `HostCommand` and `HostCommand` never poses `Question::Decide`.
