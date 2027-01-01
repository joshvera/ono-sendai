# M2: `#hostAnswer` wait contract for deletes, replays, and timeouts

Focused design, offline probe evidence, Spock model, and real Miniflare drive plan for **M2** of `REVIEW-role-worker.md` at `18b85324` (`packages/ono-worker/src/otp.ts`).

- Date: 2027-01-01
- Base commit: `18b853245e5a6cbb8e2f89f451465263d8487967`
- Spec: [`specs/role-host-wait.spock`](../../specs/role-host-wait.spock)
- Scope: design, offline probes, Spock models, and drive plan only. **No edits** to `specs/role-change-worker.spock`, runtime code, `tools/spock/discover.mjs`, or drives (preserving other lane ownership).

## 1. Existing contracts audited

Before recommending any change, existing worker, OTP, MCP, and RFD contracts were inspected:

| Source | Contract |
|---|---|
| [`packages/ono-worker/src/otp.ts:1-2`](../../packages/ono-worker/src/otp.ts#L1-L2) | *"Commands that a host has to carry out wait for its answer, for a while. The state keeps what was asked, so giving up waiting loses nothing."* |
| [`packages/ono-worker/README.md:226-227`](../../packages/ono-worker/README.md#L226-L227) | *"A tool call waits for the host: 30 seconds for an open, a delete or a new configuration, 15 for a `turn`, 10 for a stop. After that it answers with what is known: the session as `starting`, the submission as queued, the stop as `uncertain`. The request itself stays in force."* |
| [`packages/ono-worker/README.md:185`](../../packages/ono-worker/README.md#L185) | *"A `role_change_result` with `error: null` means the command was accepted. A lost answer leaves the result unknown."* |
| [`packages/ono-mcp/src/errors.ts:47-55,186`](../../packages/ono-mcp/src/errors.ts#L47-L55) | `ContractError { code: "unavailable" }` maps to `agentUnavailable` with `retry: "safe"` for `agents` tools (`agents_delete`, `agents_create`) and `retry: "afterBackoff"` for `extension` tools (`agents_adopt`, `agents_wake`, `agents_configure`). |
| [`docs/rfds/RFD0014-idle-parking.md:69`](../rfds/RFD0014-idle-parking.md#L69) | `#hostAnswer` must look up the command under the worker (`workerOfCommand`) and match `host_result` by both `pending.request` and `pending.session` (the tab the command was sent with, not the worker ID). |
| [`packages/ono-worker/test/tabs.test.mjs:233-262`](../../packages/ono-worker/test/tabs.test.mjs#L233-L262) | Explicit regression test: `agents_wake` replayed while a multi-tab worker's second tab (`"second"`) is being opened **must wait** for that in-flight `agents_wake` command and report its `ok` or `failed` outcome. |
| [`packages/ono-worker/test/adoption.test.mjs:98-120`](../../packages/ono-worker/test/adoption.test.mjs#L98-L120) | When an older `onod` without `adopt` connects while `agents_adopt` waits, `failUnanswerable` deletes the pending entry and `#hostAnswer` wakes up fast with `agentUnavailable` (`"too old to adopt"`). |
| [`packages/ono-worker/test/hosts.test.mjs:69-102`](../../packages/ono-worker/test/hosts.test.mjs#L69-L102) | `host_result` naming a wrong session is ignored; overlapping `agents_delete(erase)` keeps unconfirmed commands in `pendingHostCommands` until answered by the owning host. |

## 2. Findings on `#hostAnswer` (`packages/ono-worker/src/otp.ts:109-149,210-224`)

### 2.1 Why a blanket effects-only switch is wrong

All five callers currently call `#hostAnswer(worker, name)`, which scans `this.#state.pendingHostCommands` with `.findLast(other => workerOfCommand(other) === worker && other.command.name === name && !other.confirmed)`.

They fall into **two distinct contracts**:

| Caller | Emits `host_command`? | Required `#hostAnswer` target | If switched to effects-only | If left on `.findLast` |
|---|---|---|---|---|
| `agents_delete` (`archive` / `erase`, live) | Yes (fresh `request` per call) | **Own emitted effect only** | Exact (isolates overlapping live deletes) | Works only because `#run` is synchronous before `.findLast` |
| `agents_delete` (`archive` / `erase`, ended) | **No** (`archiveEnded` / `erase` + `settleDeletes`) | **None — return immediately** | **Fixes bug** | **Bug (Probe 3a–3e)**: hangs on earlier unconfirmed live delete and propagates its failure |
| `agents_configure` (live) | Yes (always when `applied.ok`) | **Own emitted effect only** | Exact | Works today; fragile if a no-op path is added |
| `agents_adopt` (first call) | Yes (`adopted: true`) | Own emitted effect | Exact | Exact |
| `agents_adopt` (replay while `pending`, matching args) | **No** (`adopted: false`) | **Join in-flight unconfirmed `agents_adopt`** | **Regression (Probe M2-1)**: returns `status: "starting"` immediately, misses imminent failure / old-`onod` drop | Works (Probes M2-1a–c) |
| `agents_wake` (replay on ended session while successor opens, or multi-tab `Tab2` opening) | **No** | **Join in-flight unconfirmed `agents_wake`** | **Breaks `tabs.test.mjs:233-262` and Probe M2-2** | Works (`tabs.test.mjs:233-262`, Probes M2-2a–b) |
| `agents_create` (replay with same `idempotencyKey` + `digest` while pending) | **No** (`created: false`) | **Join in-flight unconfirmed `agents_create`** | **Regression (Probe M2-3)**: returns `status: "starting"` immediately, misses imminent failure | Works (Probe M2-3) |

**Safe distinction:** `agents_adopt`, `agents_wake`, and `agents_create` have at most one unconfirmed command per worker (`hostResult` deletes them immediately on `ok` or `failed`, never retaining `confirmed: true`, and `adopt` refuses ended sessions with `session_ended`). Therefore joining the in-flight unconfirmed command on idempotent replay cannot collide with a stale earlier command. By contrast, `agents_delete` allows overlapping deletes and retains unconfirmed deletes after `ended` (for `archiveEnded` and host-result ownership checks), so an ended `archive` or `erase` MUST wait only on an effect emitted by its own transition (none).

**Recommended worker helper shape (for the future implementation lane):**
- Factor `#waitForHost(pending: PendingHostCommand)` taking a concrete `{ request, session, command }` entry.
- For `agents_delete` and `agents_configure`: select **only** `applied.value.effects.find(e => e.type === "host_command")`.
- For `agents_create`, `agents_adopt`, and `agents_wake`: select the emitted `host_command` if present, else fall back to the unconfirmed `pendingHostCommands` entry for `(worker, name)`.
- Keep checking `input.type === "host_result" && input.request === pending.request && input.session === pending.session` **strictly before** checking `!this.#state.pendingHostCommands.has(pending.request)` (Probe M2-6: when `ended` precedes `host_result: ok` on a live `erase`, `hostResult` erases the session and deletes `pending.request` in the same step; checking presence first would misreport success as a failure).
- **L2 hardening:** Guard the `"too old to adopt"` vanish error with `pending.command.name === "agents_adopt"` (currently only `failUnanswerable` removes a pending entry without a matching `host_result`, so no other command hits it today, but guarding by command name prevents future misattribution).

### 2.2 Intended `HOST_WAIT_MS` (30 s) timeout semantics — confirmed & decision needed

1. **Confirmed intended invariant across all commands:** `HOST_WAIT_MS` is a bounded wait; giving up waiting NEVER removes the entry from `pendingHostCommands` (`otp.ts:1-2`, `README.md:226-227`). The command remains in force and is retried on host reconnect.
2. **Why returning `{ code: "unavailable" }` on timeout would be wrong:**
   - In `ono-mcp` (`packages/ono-mcp/src/errors.ts:186`), `unavailable` maps to `agentUnavailable` with `retry: "safe"` for `agents_delete` / `agents_create` — falsely claiming the mutation failed and is safe to retry while it is still pending on the host.
   - Over host WS `role_change` (`packages/ono-worker/src/account.ts:318`), any `error` string other than `ROLE_UNCERTAIN` (`"Unknown outcome. Check the project before trying again."`) is interpreted by `onod` (`specs/role-change-protocol.spock:307`) as `Refused(ByWorker)` ("nothing happened"), violating `refused_means_nothing_happened`.
3. **Asymmetry exposed by M2 probes (M2-4a, M2-4b, M2-4c):**
   - For `agents_create`, `agents_adopt`, and `agents_wake`, timeout returns `ok` with visible `agent.status === "starting"` (Probe M2-4c), matching `README.md:226-227` (*"the session as `starting`"*).
   - For live `agents_delete`, timeout returns `ok(undefined)` -> `{ agent: { status: "archived" } }` for `archive`, `{}` for `erase`, and `{ error: null }` on `role_change_result` (Probes M2-4a and M2-4b). There is **no pending/uncertain indicator**: a late `host_result: failed` then reverts `archived` to `false`, brings the supposedly erased session back to `status: "idle"`, and restores its suspended roles (`build`, `qa`).
   - Note on `onod` `change_role`: `onod`'s own client timeout is 10 s (`specs/role-change-protocol.spock:224`), so normal `ono mcp handoff` calls time out with `Unsure` before `ono-worker`'s 30 s `HOST_WAIT_MS`. Direct WS callers and `/mcp` callers hit the 30 s boundary.
4. **Decision gate before changing timeout code:**
   - **Option A (preserve documented README contract, model `delete_wait_readme_timeout`):** Keep `HOST_WAIT_MS` returning current state for all five callers, document explicitly in `agents_delete` tool docs and `README.md` that a live delete returns accepted-while-pending after 30 s (and may still revert if the host fails to close), and do NOT return `unavailable`.
   - **Option B (strict delete timeout contract, model `delete_wait`):** Keep `StillStarting` (`ok` with `status: "starting"`) for `create`/`adopt`/`wake`, and return an explicit uncertain/pending result on live `agents_delete` timeout: `ROLE_UNCERTAIN` on `role_change` WS (which `onod` already classifies as `Unsure`) and either a new `ContractError` with `retry: "unknown"` or a `pending: true` field on `/mcp` `agents_delete`. **Never** return `code: "unavailable"` (`retry: "safe"`).

## 3. Offline Miniflare probe evidence (at `18b85324`)

Prior probes in `probe-evidence.txt` (Probes 3a–3e) already confirmed that ended `agents_delete(archive)` and ended `agents_delete(erase)` both hang on an earlier unconfirmed live delete and report its failure as their own. Those probes were **not** duplicated.

New bounded offline probes (`scratch/probe-m2-host-wait.mjs`, SHA-256 `4cd6d3bae95034720eabc7a0891ea573ae8e602fc88fc2344b6e9cbf98de8698`; output `scratch/probe-m2-evidence.txt`, SHA-256 `f1d66e3a24c5efaa7d4bf975cdb805840c0153cfcb6597f800724160bdf9729d`) verified all missing M2 cases against real Miniflare at `18b85324` with full temp-dir cleanup and zero repo edits:

| Probe | Scenario | Observed at `18b85324` |
|---|---|---|
| **M2-1a** | `agents_adopt` matching-args replay while `pending` -> host `ok` | Replay waited (`replayResolvedWithin150ms: false`), 1 `host_command` emitted; Call 1 `{ adopted: true, status: "idle" }`, Call 2 `{ adopted: false, status: "idle" }`, post-done Call 3 returned immediately `{ adopted: false, status: "idle" }`. |
| **M2-1b** | `agents_adopt` replay while `pending` -> host `failed` (agent quit) | Replay waited; BOTH Call 1 and Call 2 returned `agentUnavailable` (`"The agent has quit."`, `retry: "afterBackoff"`), session removed. |
| **M2-1c** | `agents_adopt` replay while `pending` -> older `onod` without `adopt` connects | Replay waited; BOTH Call 1 and Call 2 woke fast with identical `agentUnavailable` (`"The machine is connected with an ono that is too old to adopt an agent. Update it there."`). |
| **M2-2a** | `agents_wake` replay on ended session while successor opens -> host `ok` | Replay waited (`replayResolvedWithin150ms: false`), 1 `host_command` emitted; BOTH returned the same new `agentId`. |
| **M2-2b** | `agents_wake` replay on ended session while successor opens -> host `failed` | Replay waited; BOTH returned `agentUnavailable` (`"Rex refused wake"`, `retry: "afterBackoff"`), 0 resumed sessions left. |
| **M2-3** | `agents_create` replay (same `idempotencyKey` + `digest`) while pending -> host `failed` | Replay waited; BOTH returned `agentUnavailable` (`"Rex refused create"`, `retry: "safe"`), 0 sessions left. |
| **M2-4a** | Live `agents_delete(archive)` timeout (`HOST_WAIT_MS = 120` in-memory override) -> late `host_result: failed` | `/mcp` returned `isError: false, status: "archived"` (`pendingAtTimeout1: 1`, `build` role suspended); WS `role_change_result` returned `{ error: null }`. After late `failed`, `m1` reverted to `status: "idle"` and BOTH `build` and `qa` roles were restored to `m1`/`m2`. |
| **M2-4b** | Live `agents_delete(erase)` timeout (120 ms override) -> late `host_result: failed` | `/mcp` returned `isError: false, structuredContent: {}` while `agents_get` still showed `status: "archived"` (`pendingAtTimeout: 1`). After late `failed`, `m1` reverted to `status: "idle"` and `build` role was restored. |
| **M2-4c** | `agents_create`, `agents_adopt`, `agents_wake` timeout (120 ms override) | All three returned `isError: false` with visible `status: "starting"` and all three stayed in `pendingHostCommands`. |
| **M2-5** | Overlapping live deletes (`r1` archive + `r2` erase) -> `r1` fails while `r2` pending -> `r2` succeeds | Distinct requests (`cmd1.request !== cmd2.request`); Call 1 got `agentUnavailable` (`"first delete failed"`), Call 2 stayed waiting (`call2ResolvedWithin150msAfterCall1Failed: false`), session stayed `archived` with role suspended; `r2` `ok` resolved Call 2 and erased session. |
| **M2-6** | Live `agents_delete(erase)` where `ended` event arrives before `host_result: ok` | `hostResult` erased session and cleared `pendingHostCommands` (`pendingAfter: 0`); Call 1 returned `isError: false, {}` (no false L2 `"too old to adopt"` error). |

## 4. Spock models (`specs/role-host-wait.spock`)

`specs/role-host-wait.spock` (SHA-256 `40a975d48e269ed6d3fb8cd3719c68a058b9ef617b06268b360c4ceb83c518ac`) models two focused state machines judged solely against ground truth (`real` and `phase`, never fault flags):

1. **`DeleteWait`** (2 overlapping live requests `DelReq = 0..2`, 3 callers `DelCaller = 0..3`, live/ended `Archiving` & `Erasing`, `Tab1`/`Tab2` multi-tab, wrong-tab `host_result`, `ended`-before-`host_result`, and `HOST_WAIT_MS` timeout):
   - Safe models: `delete_wait` (strict `StillPending` on delete timeout) and `delete_wait_readme_timeout` (documented `README.md` timeout contract with effect-scoped delete fix).
   - 10 witnesses + 12 negative controls (`shipped_find_last`, `shipped_ended_archive_waits`, `shipped_ended_erase_waits`, `shipped_delete_timeout_is_confirmed`, `delete_timeout_as_failure`, `delete_answers_early`, `delete_failure_is_success`, `delete_waits_for_first`, `delete_ignores_tab_on_failed`, `delete_ignores_tab_on_ok`, `delete_checks_worker_not_tab`, `delete_checks_presence_before_result`).
2. **`ReplayWait`** (`Adopt`, `WakeNew`, and `WakeTab` multi-tab `Tab2`, first caller + idempotent replay caller, wrong-tab `host_result`, older `onod` without `adopt` `failUnanswerable`, and `HOST_WAIT_MS` timeout):
   - Safe model: `replay_wait`.
   - 9 witnesses + 9 negative controls (`replay_effects_only`, `adopt_replay_effects_only`, `wake_replay_effects_only`, `replay_failure_is_success`, `replay_ignores_tab_on_failed`, `replay_ignores_tab_on_ok`, `replay_checks_worker_not_tab`, `replay_ignores_vanish`, `replay_timeout_as_failure`).

### Spock verification & pin disclosure

- **Shared pin status:** `45f44eed7254ce32d73fafa64569e0509d537bb7` is **not cached** in `/Users/vera/.cache/spock` or `/Users/vera/.cache/axo/spock`, and no Spock build or network download was performed.
- **Fallback binaries executed via Mac `heavy`** (zero unchecked obligations, zero state-space truncation, identical exact state counts and verdicts across both):

| Binary | Version | Binary SHA-256 | Flags | Models | Safe (full) | Counterexamples | JSONL Log SHA-256 |
|---|---|---|---|--:|--:|--:|---|
| `/Users/vera/.cache/spock/spock-6a1d5781` (newest cached 0.21.0 fallback) | `spock 0.21.0` | `a2b1e93a3b074e8b4e885a34e170de6c32fd5d609bc84b559b2e62d5723c8a45` | `check --no-cache --exact --json specs/role-host-wait.spock` | 43 | 3 (`delete_wait` 1,700; `delete_wait_readme_timeout` 1,700; `replay_wait` 68) | 40 (19 witnesses, 21 controls) | `5a440b1ea2b285668c2d5c9bd8da7ba6d9497c5bc6c89b2eb2ff7fcfb66d8373` |
| `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock` (repo-pinned) | `spock 0.18.0` | `7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13` | `check --no-cache --json specs/role-host-wait.spock` | 43 | 3 (`delete_wait` 1,700; `delete_wait_readme_timeout` 1,700; `replay_wait` 68) | 40 (19 witnesses, 21 controls) | `9f1c310489762fde94d1eef002f6f2a9e9c2d4e971ff46a2c5bf11f798b37ad8` |

Both JSONL outputs passed `tools/spock/check-spock-reports.mjs` (`43 expectations matched: 3 models checked in full, 40 expected counterexamples`).

## 5. Real Miniflare drive plan

When the worker implementation lane lands the `#hostAnswer` changes, add a real Miniflare drive pair without duplicating `role-change-worker.spock`'s authority drive:

- **Files to add (future implementation lane):**
  - `packages/ono-worker/drive/role-host-wait.spock` (drive `test` blocks targeting `delete_wait` or `delete_wait_readme_timeout` per the Option A/B decision, plus `replay_wait`, plus one negative-control test per source mutant)
  - `packages/ono-worker/drive/role-host-wait.mjs` (Miniflare driver)
- **Discovery registration (future lane):**
  - Until the drive lands, add `"specs/role-host-wait.spock"` to `designOnly` in `tools/spock/discover.mjs` (not edited here per lane ownership). Once `packages/ono-worker/drive/role-host-wait.spock` lands, `discover.mjs` picks it up automatically via `packages/*/drive/*.spock`.

### Driver mechanics

1. **Real Worker + real SQLite DO storage:** Bundle `packages/ono-worker/src/index.ts` via `bundled()` from `packages/ono-worker/test/support/worker.mjs` and run in Miniflare against `Onod` (`test/support/onod.ts`) with `onod.answers = false` so every `host_result`, `ended` event, and reconnect is explicitly stepped by the driver.
2. **Composable mutant plugins:** Because `packages/ono-worker/test/support/breaking.mjs` only supports one single-occurrence replacement per file, compose multiple replacements in a single `onLoad` pass when a drive needs **both** a shortened/controllable `HOST_WAIT_MS` gate and a source fault mutant on `packages/ono-worker/src/otp.ts`.
3. **Deterministic timeout stepping (no flaky sleeps):** Instead of waiting 30 s or racing wall-clock timers, inject an in-memory esbuild test plugin for `Machine#until` (or `HOST_WAIT_MS`) that either shortens `HOST_WAIT_MS` to a bounded step or exposes a deterministic `/test/expireHostWait` trigger on the test wrapper (like `test/support/fast.mjs` does for alarms). For `host_timeout(c)`, fire that caller's timer and await its HTTP/WS response; verify `stored("pendingHostCommands")` still contains the request.
4. **Multi-tab (`Tab2`) setup:** For `tab == Tab2` in `delete_wait` and `op == WakeTab` in `replay_wait`, initialize the session on `"second"` via `cloud.change("sessions", ...)` (and for `WakeTab`, seed the unconfirmed `agents_wake` with `{ worker: session, session: "second" }`) exactly as `packages/ono-worker/test/tabs.test.mjs:17-37,245-247` does.
5. **Ground-truth state projection:** The driver computes `DeleteWait` and `ReplayWait` state strictly from:
   - actual `host_command` frames received by `onod` (`real`),
   - actual `host_result` frames sent by `onod` (tracking first genuine matching-tab answer),
   - actual `stored("pendingHostCommands")` and `stored("sessions")` rows,
   - actual HTTP `/mcp` responses (`isError`, `structuredContent.agent?.status`, `structuredContent.error?.code`) and WS `role_change_result` frames (`error`).
   Never copy outcomes from the model.

### Source mutant mapping (`packages/ono-worker/src/otp.ts`)

| Spec control | Target expression in fixed `packages/ono-worker/src/otp.ts` |
|---|---|
| `shipped_find_last` | Replace effect-only lookup for `agents_delete` with `.findLast(...)` over `pendingHostCommands` (the exact code at `18b85324`) |
| `shipped_ended_archive_waits` | Use `.findLast(...)` when `args.mode === "archive"` |
| `shipped_ended_erase_waits` | Use `.findLast(...)` when `args.mode === "erase"` |
| `delete_answers_early` | Skip `await this.#waitForHost(...)` in `agents_delete` |
| `delete_failure_is_success` / `replay_failure_is_success` | Replace `result?.type === "failed"` with `false` |
| `delete_waits_for_first` | Replace emitted effect lookup with `.find(...)` over `pendingHostCommands` |
| `delete_ignores_tab_on_*` / `replay_ignores_tab_on_*` | Drop `&& input.session === pending.session` from the `#machine.until` predicate |
| `delete_checks_worker_not_tab` / `replay_checks_worker_not_tab` | Replace `input.session === pending.session` with `input.session === workerOfCommand(pending)` |
| `delete_checks_presence_before_result` | Check `!this.#state.pendingHostCommands.has(pending.request)` before `input.type === "host_result"` |
| `replay_effects_only` / `adopt_replay_effects_only` / `wake_replay_effects_only` | Switch `agents_adopt` and/or `agents_wake` from `emittedOrPendingHostCommand` to `emittedHostCommand` only |
| `replay_ignores_vanish` | Replace `!this.#state.pendingHostCommands.has(pending.request)` branch with `undefined` |
| `shipped_delete_timeout_is_confirmed` | (If Option B is chosen) Return `null` on `result === undefined` for `agents_delete` |
| `delete_timeout_as_failure` / `replay_timeout_as_failure` | Return `no({ code: "unavailable", reason: "timed out" })` on `result === undefined` |

## 6. Verification gaps & open decisions

1. **Spock shared pin `45f44eed7254ce32d73fafa64569e0509d537bb7` not cached locally:** Checked on cached `spock-6a1d5781` (0.21.0 `--exact`) and repo-pinned `v0.18.0`; re-run on `45f44eed` once cached in the shared environment.
2. **Timeout contract decision (Option A vs Option B) for live `agents_delete`:** Existing `README.md:226-227` documents timeout-returns-current-state for opens, deletes, and configures; changing live `agents_delete` timeout to an explicit uncertain/pending result (Option B) requires an explicit contract decision across `ono-worker` and `ono-mcp`.
3. **Implementation, discovery registration, and real Miniflare drive remain unbuilt by design:** Per M2 lane scope, no edits were made to `packages/ono-worker/src/otp.ts`, `specs/role-change-worker.spock`, `tools/spock/discover.mjs`, or drives.
4. **Unrelated `task-88` / `14/14` log gap:** Outside M2 scope; intentionally not duplicated.
