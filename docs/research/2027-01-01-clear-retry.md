# Clear Retry `"Sent."` Lock-Out & Late Stale `clear_failed` Overwrite (`3a07f588`)

Minimal design, Spock model (`specs/clear-retry.spock`), exhaustive invariant/mutant/witness evidence, and real UI + OTP drive plan for the two defects proven in `../../probe/clear-retry/DIAG-clear-retry.md` at `3a07f58827ae36a5e364959a7f47bca5efa77d0b`.

- Date: 2027-01-01
- Base commit: `3a07f58827ae36a5e364959a7f47bca5efa77d0b`
- Spec (design-only): [`specs/clear-retry.spock`](../../specs/clear-retry.spock) (`sha256: c1977bec4db86ed2dac7c85b149fe66de6f074dab0517a2fac040ed84b69621f`)
- Prior probe: `../../probe/clear-retry/DIAG-clear-retry.md`
- Scope: **specs and design note only** — zero edits to runtime code, drives, `tools/spock/discover.mjs`, or other checkouts. Stopped for independent cross-model review.

---

## 1. Defects & Code Evidence (`3a07f588`)

1. **Primary lock-out (`packages/ono-web/src/ui/tabs.tsx:62-76`, `decision.tsx:33-40`):**
   - `Uncleared` only unmounts `<Decision key={JSON.stringify(clear)}>` while `clearing === true`, or when `clear` changes.
   - `Decision.confirm()` awaits `choice.run()` and unconditionally executes `setState(outcome.type === "done" ? { type: "sent" } : { type: "failed", outcome })`.
   - `Account.#stream()` (`packages/ono-worker/src/account.ts:132-160`) skips intermediate views for slow readers and suppresses identical JSON snapshots (`if (next === sent) continue`). `Connection.#read()` (`packages/ono-web/src/connection.ts:154-158`) keeps only `views.at(-1)` per SSE chunk. React batching can also coalesce renders.
   - Whenever `clearing: true` is omitted between `idle`/`sending`/`sent` and `clearing: false`, `<Decision>` stays mounted and renders `<p role="status">Sent.</p>` indefinitely across:
     - `dirty` failure with response before SSE (`5A`), SSE before response (`5B`), or real chunk coalescing (`5C`).
     - Repeated failure #2 on the exact same `clear` key (`6`).
     - `submitted` and `held`-only `clear_failed` (`7`, `8`, if emitted by a host/stub).
     - Combined `dirty + held` `clear_failed` (`9`).
   - Note: `state.revision` does **not** increment on `clear` or `clear_failed` (it tracks project/session directory mutations for `projects_*` concurrency checks) and must not be overloaded.

2. **Secondary `ono-otp` stale overwrite (`packages/ono-otp/src/host.ts:190-196`):**
   - `clear_failed` runs `draft.next.failedClears = new Map(draft.next.failedClears).set(key.session, key.attempt)` whenever `draft.next.sessions.has(key.session)`, even when `key.attempt` is no longer active.
   - A late `clear_failed` for `att-1` overwrites `failedClears.get(session)` from `"att-2"` to `"att-1"`, silently erasing `att-2`'s `failed: true` banner in `view.ts:238` (probe `15`).

3. **Additional finding surfaced during modeling (`packages/ono-worker/src/view.ts:234`):**
   - `const clearing = state.pendingClears.some(other => other.session === id)` is session-scoped rather than target-scoped.
   - Because `show()` (`host.ts:130-136`) and `replaceHostHolds()` (`host.ts:237`) do **not** purge stale `pendingClears` entries, when `att-1` is replaced by `att-2` while `clear(att-1)` is still unanswered, `view.ts:234` falsely reports `att-2` as `clearing: true` (hiding its `Clear` button until `att-1` answers).
   - Reproduced by mutant `m_old_view_unscoped_clearing` (`5` steps, `State::no_stale_pending_blocks_replacement`).

---

## 2. Admissible Event Histories vs Wire-Permissive Histories

Grounded in `crates/onod/src/delivery/held.rs`, `status.rs`, `input.rs`, `packages/ono-otp/src/host.ts`, `tabs.ts`, `packages/ono-worker/src/account.ts`, and `packages/ono-web/src/connection.ts`:

| Scenario | Real `onod` (`3a07f588`) | `ono-otp` / `ono-worker` Contract | Modeled In |
| --- | --- | --- | --- |
| `dirty` clear fails (`!rests`, `ROUNDS == 12`, `closing`, or `hide()`/`lose_sight()`) | Emits `ClearFailed { key }` | Removes `sameClear` from `pendingClears`, records `failedClears` | `clear_retry_dirty` |
| `dirty` clear succeeds | Emits `Cleared { key, gate_open }` (or `stop_looking()` with `gate_open: false`) | Removes `pendingClears`, lifts matching holds, updates `ready` | `clear_retry_dirty` + `w_success_omitted_clearing` |
| `Clear::Both` (`dirty + hold`) | Frees `hold` immediately (`held.rs:190-192`), waits on `dirty`; later emits `ClearFailed` or `Cleared` with full `Both` key | `names(Both, dirty)` ignores `hold`, so `Both` still matches `dirty` after `hold` is freed | `clear_retry_both` + `w_both_fail_omitted_clearing` |
| `Clear::Both` sent after `hold` freed separately (probe `16`) | Receives only `dirty` part | `host.ts:96-98` matches attempt and hold independently; drops freed `hold`, sends active `dirty` | `clear_retry_both` (`free_hold_separately`) |
| `submitted` / `held`-only `clear` | Frees immediately (`waits = false`), emits `Cleared` (never `ClearFailed`) | Wire parser & `host.ts:190-195` accept `clear_failed` for any `Clear` shape (probes `7`, `8`) | `clear_retry_submitted`, `clear_retry_held` (`ALLOW_NON_DIRTY_CLEAR_FAILED = true`) |
| Repeated failure #2 with same key | Emits second `ClearFailed` for same `Clear` key | Same `Clear` key; `Account.#stream()` suppresses identical JSON if `clearing: true` skipped and no counter changes | `clear_retry_dirty` + `w_repeat_fail_omitted_clearing` |
| Response before SSE / SSE before response | Arbitrary HTTP vs SSE ordering | `Connection.#read()` takes `views.at(-1)`; `Account.#stream()` skips intermediate snapshots | `clear_retry_dirty` (`worker_accept_clear` decoupled from `http_deliver` & `sse_deliver`) + `w_sse_before_done` |
| Duplicate late `clear_failed` | Not emitted normally by `Log::clear` (`emptying.take()`) | Replayed/duplicate `clear_failed` possible from relays/tests/races | `clear_retry_dirty` (`ALLOW_DUPLICATE_CLEAR_FAILED = true`) |
| Host (`onod`) disconnect / reconnect | `hide()` -> `lose_sight()` emits `ClearFailed` for active dirty emptying | `connect()` (`host.ts:476`) replays `pendingClears`; `onod` deduplicates identical `emptying.key` (`held.rs:179`) | `clear_retry_dirty` + `w_host_reconnect` |
| Viewer SSE disconnect / reconnect | N/A | `isLive: false -> true`, resyncs latest `View` (may miss `clearing: true` + `clear_failed`) | `clear_retry_dirty` + `w_viewer_reconnect_recovery` |
| Older `onod` without `recovery` feature | Sends `Clear` without `state` field | `names()` treats `state === undefined` as matching either `dirty` or `submitted` | Modeled via `NoAttempt` wildcard in `names_attempt` |
| Confirming `Clear` while `settlingMs > 0` or offline | N/A | Button disabled until `settling` ends and `isLive === true` | `clear_retry_submitted` (`START_SETTLING = true`) & `viewer_disconnect` |

---

## 3. Proposed Minimal Correction

Zero `onod` wire/Rust changes. Zero `packages/ono-web/src/ui/decision.tsx` changes (preserving all unrelated `Decision` callers in `deliveries.tsx`, `projects.tsx`, and `session.tsx`, plus confirmation checkboxes, `isLive`, and `settlingMs` guards).

### 3.1 `packages/ono-otp` (`contract.ts`, `transition.ts`, `host.ts`, `roles.ts`, `tabs.ts`)

1. Add a new per-session map to `State` (leaving existing `failedClears: ReadonlyMap<string, string>` SQLite rows and tests untouched):
   ```ts
   readonly clearSeqs: ReadonlyMap<string, number>;
   ```
   Initialize to `new Map()` in `empty` (`transition.ts`). `Store.load()` (`packages/ono-worker/src/store.ts:105-107`) automatically initializes missing fields from `empty`. Delete `id`/`worker` in `roles.ts:end()` and `tabs.ts:addTab()` (or see Open Question #1 below).

2. Add target-matching helper beside `names` in `packages/ono-otp/src/host.ts` (export for reuse in `view.ts`):
   ```ts
   export const matchesTarget = (clear: Clear, hold: ActiveHold) =>
     ("attempt" in clear) === (hold.state !== "held") && names(clear, hold);
   ```

3. Guard `case "clear_failed"` in `packages/ono-otp/src/host.ts:190-196`:
   ```ts
   case "clear_failed": {
     const { key } = input;
     const wasPending = draft.next.pendingClears.some(other => sameClear(other, key));
     draft.next.pendingClears = draft.next.pendingClears.filter(other => !sameClear(other, key));
     const isActiveTarget = draft.next.uncleared.some(hold => matchesTarget(key, hold));
     const isActiveDirty = "attempt" in key
       && draft.next.uncleared.some(hold => hold.state === "dirty" && names(key, hold));
     if (isActiveDirty) {
       draft.next.failedClears = new Map(draft.next.failedClears).set(key.session, key.attempt);
     }
     if (wasPending && isActiveTarget) {
       draft.next.clearSeqs = new Map(draft.next.clearSeqs).set(
         key.session, (draft.next.clearSeqs.get(key.session) ?? 0) + 1);
     }
     return undefined;
   }
   ```
   Why each predicate matters:
   - `pendingClears` still drains `sameClear(other, key)` so stale entries do not linger and replay on reconnect.
   - `isActiveDirty` prevents stale `att-1` from clobbering `att-2`'s `failedClears` (probe `15`), prevents recording `failedClears` on ended/replaced/submitted attempts, and still handles `Clear::Both` after `hold` was freed immediately (`names` ignores `hold` for dirty attempts).
   - `wasPending && isActiveTarget`:
     - Increments `clearSeqs` for any accepted clear that fails while its target hold is still active — including repeated failure #2 (`6`) and wire-permissive `submitted`/`held`-only failures (`7`, `8`, without falsely setting `failed: true`).
     - Does **not** disrupt checkboxes on a duplicate `clear_failed` arriving after `pendingClears` is already empty.
     - Does **not** let a stale `Clear::Both(att-1, hold-1)` bump `clearSeqs` when `att-1` was replaced by `att-2` while `hold-1` remains active (`m_naive_any_hold_match_for_both`).
     - Is **per-session**, so session A failing never resets session B's asking checkboxes (`m_naive_global_clear_seq`).

### 3.2 `packages/ono-worker/src/view.ts`

1. Add `clearSeq: number;` to `UnclearedView`, populated with `clearSeq: state.clearSeqs.get(id) ?? 0`.
   - Guarantees `JSON.stringify(this.#view())` in `Account.#stream()` (`account.ts:157`) differs on every accepted-clear failure, even when `clear`, `clearing: false`, and `failed: true` are otherwise identical (repeated failure #2 `6`, viewer reconnect).
2. Recommended 1-line fix at `view.ts:234` (flagged in Open Question #3 for review):
   ```ts
   const clearing = state.pendingClears.some(other => holds.some(hold => matchesTarget(other, hold)));
   ```
   Prevents a lingering `pendingClears` entry for `att-1` from displaying replacement `att-2` as `"Clearing…"`.

### 3.3 `packages/ono-web/src/wire.ts` & `packages/ono-web/src/ui/tabs.tsx`

1. In `wire.ts:115-120`, parse `clearSeq` optionally defaulting to `0` (for older workers, matching `adoptable`/`placement`):
   ```ts
   clearSeq: get("clearSeq", (value, at) => value === undefined ? 0 : number(value, at)),
   ```
2. In `tabs.tsx:67`, key `Decision` on both `clear` and `clearSeq`:
   ```tsx
   <Decision key={JSON.stringify([clear, clearSeq])} ... />
   ```
   - Preserves `Sent.` while `POST /api/clear` succeeded and SSE `clearing: true` is still in flight (prevents immediate double-send, unlike `m_naive_no_sent_state`).
   - Remounts `Decision` in `idle` on failure #1 (`5A`/`5B`/`5C`), failure #2 (`6`), `submitted`/`held` `clear_failed` (`7`/`8`), `dirty + held` failure (`9`), and viewer reconnect after missed failure.
   - When SSE arrives **before** HTTP `200 OK` (`5B`, `5C`, `6`), React unmounts the old `Decision` instance and discards its late `setState({ type: "sent" })` (unlike `m_naive_effect_reset`).
   - Still remounts on `clear` key change (`att-1 -> att-2`, `hold-a -> hold-b`), resetting checkboxes (unlike `m_naive_no_clear_in_key`).

---

## 4. Compatibility Notes (For the Implementation Lane)

- **Existing unit test fixture (`packages/ono-otp/test/tabs.test.mjs:422-424`):**
  Calls `clear_failed` with `{ session: id, attempt: "x" }` while `uncleared` only holds `{ state: "held", key: { session: id, hold: "x" } }`, then asserts `failedClears` has `id`. Under `isActiveDirty`, that synthetic fixture must add a `dirty` `tab_hold` for `"x"` (matching real `onod` behavior).
- **Spock discovery (`tools/spock/discover.mjs`):**
  This lane did **not** edit `tools/spock/discover.mjs` per scope constraints. The implementation/drive lane will either add inline `test` blocks / `packages/ono-web/drive/clear-retry.spock` or add `specs/clear-retry.spock` to `designOnly`.

---

## 5. Verification Results (Mac `heavy`, Offline)

### 5.1 Shared Spock Pin Fallback (Disclosed)

Requested shared pin `1be0a057aa5ae838eaa1cb0716d3af6a828e0c36` is **not cached locally** (checked `/Users/vera/.cache/spock` and `/Users/vera/.cache/axo/spock`). No Spock build or network download was performed. All 28 models were checked with **zero diffs** on both locally cached binaries under bounded Mac `heavy` (`--memory 4 --cores 2`), and validated with `tools/spock/check-spock-reports.mjs`:

| Binary | Version | Binary SHA-256 | Command / Flags | Result | JSONL Log SHA-256 |
| --- | --- | --- | --- | --- | --- |
| `/Users/vera/.cache/spock/spock-6a1d5781` (cached fallback) | `spock 0.21.0` | `a2b1e93a3b074e8b4e885a34e170de6c32fd5d609bc84b559b2e62d5723c8a45` | `heavy run --memory 4 --cores 2 -- ... check --no-cache --exact --no-gpu --json specs/clear-retry.spock` | `28/28` (`5` safe, `23` expected counterexamples, `0` unchecked) | `6abd188f6c11c63699de550148f0bdbc98031f2a90a203ed31c8e2db72509fee` |
| `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock` (repo-pinned) | `spock 0.18.0` | `7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13` | `heavy run --memory 4 --cores 2 -- ... check --no-cache --exact --no-gpu --json specs/clear-retry.spock` | `28/28` (`5` safe, `23` expected counterexamples, `0` unchecked) | `e365ecd1fd49284251a2e821647d0c203c186386dd53693a09f4e5e9ae78e04b` |

Logs saved under `/Users/vera/.gemini/antigravity-cli/brain/48f735b4-7b3c-49ed-9dc5-ebe8fb7c7f05/scratch/logs/`:
- `spock-0.21.0-6a1d5781.jsonl`
- `spock-0.18.0-pinned.jsonl`

### 5.2 Model, Mutant & Witness Counts (`DIFFS: 0` between `0.21.0` and `0.18.0`)

| Model | Distinct | Generated | Depth | Outcome | Expected | Violated / Witnessed | Trace Steps |
| --- | ---: | ---: | ---: | --- | --- | --- | ---: |
| `clear_retry_dirty` | 31,266 | 139,526 | 24 | `ok` | `ok` | all 13 invariants hold | 0 |
| `clear_retry_both` | 38,428 | 89,359 | 25 | `ok` | `ok` | all 13 invariants hold | 0 |
| `clear_retry_submitted` | 220 | 355 | 14 | `ok` | `ok` | all 13 invariants hold | 0 |
| `clear_retry_held` | 218 | 352 | 13 | `ok` | `ok` | all 13 invariants hold | 0 |
| `clear_retry_isolation` | 3 | 3 | 3 | `ok` | `ok` | `no_cross_session_reset` | 0 |
| `m_old_key_clear_only` | 23 | 26 | 8 | `invariant` | `no_permanent_sent_lockout` | `3a07f588` primary lockout (`5A`/`5C`) | 7 |
| `m_naive_key_clear_and_failed_repeat` | 156 | 206 | 15 | `invariant` | `no_permanent_sent_lockout` | fails on repeated failure #2 (`6`) | 14 |
| `m_naive_key_clear_and_failed_submitted` | 23 | 26 | 8 | `invariant` | `no_permanent_sent_lockout` | fails on `submitted` failure #1 (`7`) | 7 |
| `m_naive_effect_reset` | 28 | 33 | 8 | `invariant` | `no_late_done_overwrite` | late `200 OK` overwrites SSE reset (`5B`/`5C`/`6`) | 7 |
| `m_naive_no_sent_state` | 33 | 41 | 9 | `invariant` | `no_double_send_while_clearing_pending` | double send before `clearing: true` SSE | 8 |
| `m_naive_no_clear_in_key` | 14 | 17 | 5 | `invariant` | `no_checkbox_carryover` | checkbox carryover on replacement (`12`) | 4 |
| `m_old_otp_unconditional` | 418 | 624 | 13 | `invariant` | `no_stale_clear_failed_clobber` | `3a07f588` `host.ts:193` overwrite (`15`) | 12 |
| `m_naive_otp_if_was_pending` | 418 | 624 | 13 | `invariant` | `no_stale_clear_failed_clobber` | stale `att-1` still in `pendingClears` | 12 |
| `m_naive_otp_if_empty` | 419 | 629 | 13 | `invariant` | `no_stale_clear_failed_clobber` | late `att-1` arrives before `att-2` fails, dropping `att-2` | 12 |
| `m_naive_dirty_only_seq_bump` | 14 | 14 | 7 | `invariant` | `no_permanent_sent_lockout` | `submitted`/`held` fail leaves `clearSeq` unchanged | 6 |
| `m_naive_any_hold_match_for_both` | 2,658 | 5,060 | 12 | `invariant` | `no_stale_both_seq_bump` | stale `Both(att-1,hold-1)` matches `hold-1` | 11 |
| `m_old_view_unscoped_clearing` | 18 | 23 | 6 | `invariant` | `no_stale_pending_blocks_replacement` | `3a07f588` `view.ts:234` blocks `att-2` | 5 |
| `m_naive_global_clear_seq` | 2 | 2 | 2 | `invariant` | `no_cross_session_reset` | session A failure resets session B | 1 |
| `w_repeat_fail_omitted_clearing` | 139 | 181 | 14 | `invariant` | `w_no_repeat_fail_omitted_clearing` | 2× omitted-`clearing` failures reach `Idle` | 13 |
| `w_sse_before_done` | 28 | 33 | 8 | `invariant` | `w_no_sse_before_done` | SSE failure before late `200 OK` | 7 |
| `w_both_fail_omitted_clearing` | 54 | 73 | 8 | `invariant` | `w_no_both_fail_omitted_clearing` | `Both` fails after `hold` freed, recovers to `Idle` | 7 |
| `w_submitted_fail_omitted_clearing` | 23 | 26 | 8 | `invariant` | `w_no_nondirty_fail_omitted_clearing` | `submitted` fail recovers without false banner | 7 |
| `w_held_fail_omitted_clearing` | 23 | 26 | 8 | `invariant` | `w_no_nondirty_fail_omitted_clearing` | `held` fail recovers without false banner | 7 |
| `w_stale_cf_while_active_failed` | 415 | 624 | 13 | `invariant` | `w_no_stale_cf_while_active_failed` | late `att-1` arrives while `att-2` stays failed | 12 |
| `w_viewer_reconnect_recovery` | 165 | 304 | 9 | `invariant` | `w_no_viewer_reconnect_recovery` | viewer reconnect syncs `clearSeq` -> `Idle` | 8 |
| `w_host_reconnect` | 10 | 12 | 3 | `invariant` | `w_no_host_reconnect` | host reconnect replays pending clear | 2 |
| `w_success_omitted_clearing` | 17 | 19 | 7 | `invariant` | `w_no_success_omitted_clearing` | dirty clear succeeds with omitted `clearing` -> `Unmounted` | 6 |
| `w_stale_both_while_hold_active` | 2,658 | 5,060 | 12 | `invariant` | `w_no_stale_both_while_hold_active` | stale `Both(att-1,hold-1)` arrives while `att-2+hold-1` active | 11 |

### 5.3 Key Causal Mutant Traces

- `m_old_key_clear_only`: `open_asking -> check_boxes -> confirm_clear -> worker_accept_clear -> http_deliver -> host_clear_fails -> sse_deliver`
- `m_naive_key_clear_and_failed_repeat`: failure #1 (`sse_deliver`) -> retry #2 -> `http_deliver -> host_clear_fails -> sse_deliver`
- `m_naive_effect_reset`: `worker_accept_clear -> host_clear_fails -> sse_deliver -> http_deliver`
- `m_naive_no_sent_state`: `worker_accept_clear -> http_deliver -> open_asking -> check_boxes -> confirm_clear`
- `m_old_otp_unconditional` / `m_naive_otp_if_was_pending`: `clear(att-1) -> replace_attempt_with_2 -> clear(att-2) -> host_clear_fails(att-2) -> deliver_stale_in_flight(att-1)`
- `m_naive_otp_if_empty`: `clear(att-1) -> replace_attempt_with_2 -> clear(att-2) -> deliver_stale_in_flight(att-1) -> host_clear_fails(att-2)`
- `m_naive_any_hold_match_for_both`: `clear(Both(1,1)) -> replace_attempt_with_2 -> clear(Both(2,1)) -> deliver_stale_in_flight(Both(1,1))`
- `m_old_view_unscoped_clearing`: `clear(att-1) -> replace_attempt_with_2`

---

## 6. Real UI + OTP Drive Plan (Post-Review Implementation Lane)

1. **End-to-end Spock drive (`packages/ono-web/drive/clear-retry.mjs` + `test` blocks in `specs/clear-retry.spock`):**
   - Drive the **real built `ono-web` production bundle** in `jsdom` (`packages/ono-web/test/support/page.mjs`) against the **real `ono-worker` Miniflare DO** (`packages/ono-worker/test/support/worker.mjs`) with the controllable SSE/HTTP ordering wrapper (`wrapCloud` pattern from `probe-clear-retry.mjs`).
   - Drive **real `ono-otp`** transitions through the worker for `clear`, `clear_failed`, `cleared`, `tab_hold`, `tab_holds`, and host reconnect (`connect()`).
   - Required sound drives (`coverage = strict`, `expect = ok`):
     - `clear_retry_dirty` (covering `5A`, `5B`, `5C` real chunk coalescing, `6` repeated failure #2, `11`/`15` stale late `clear_failed`, duplicate late `clear_failed`, viewer reconnect, host reconnect, omitted-`clearing` success).
     - `clear_retry_both` (`9` combined `dirty + held`, `16` separate hold release, stale `Both(att-1, hold-1)` while `att-2 + hold-1` active).
     - `clear_retry_submitted` & `clear_retry_held` (`7`, `8`, `12` hold replacement checkbox reset, `settlingMs` disabled guard).
     - `clear_retry_isolation` (two uncleared tabs: failing clear on session A leaves session B's open checkboxes intact).
   - Required paired source-mutant drives (`expect = diverges`):
     - `m_old_key_clear_only` (`key={JSON.stringify(clear)}`)
     - `m_naive_key_clear_and_failed_repeat` (`key={JSON.stringify([clear, failed])}`)
     - `m_naive_effect_reset` (`useEffect` reset without cancelling in-flight `done`)
     - `m_naive_no_sent_state` (dropping `Sent` state)
     - `m_old_otp_unconditional` (removing `isActiveDirty` guard in `host.ts`)
     - `m_naive_otp_if_was_pending` (guarding `failedClears` on `wasPending` only)
     - `m_naive_any_hold_match_for_both` (replacing `matchesTarget` with `names` for `clearSeqs`)
     - `m_old_view_unscoped_clearing` (restoring `other.session === id` in `view.ts:234`)
     - `m_naive_global_clear_seq` (single global counter instead of `clearSeqs` map)
2. **Deterministic regression tests:**
   - `packages/ono-web/test/viewer.test.mjs`: cases `5A`, `5B`, `5C`, `6`, `7`, `8`, `9`, `15`, plus `viewer` reconnect and two-tab checkbox isolation.
   - `packages/ono-otp/test/recovery.test.mjs` (and update `tabs.test.mjs:424` fixture): stale `clear_failed` (both `pending` and non-`pending`), `Clear::Both` after `hold` freed, `Clear::Both` stale replacement, duplicate `clear_failed` after `pendingClears` drained, `clearSeqs` increments/resets, and `submitted`/`held` `clear_failed` not setting `failedClears`.
   - `packages/ono-worker/test/`: `view.ts` `clearSeq` emission on repeated failure (confirming `Account.#stream()` does not suppress identical-other-field snapshot) and `clearing` scoping on replacement.

---

## 7. Gaps, Limitations & Open Questions for Cross-Model Review

1. **`clearSeqs` lifetime across `tabs.ts:addTab()` / `roles.ts:end()`:** Deleting `clearSeqs` on `addTab()`/`end()` matches `failedClears` and `tabs.test.mjs:410-455`. In theory, if a worker replaced tabs AND immediately received a new hold with an identical `clear` key in a single coalesced SSE chunk, keeping `clearSeqs` monotonic forever avoids resetting from `1 -> 0` (at the cost of an entry per ended session unless pruned on `erase()`). Confirm whether deleting in `addTab()`/`end()` is preferred.
2. **Duplicate `clear_failed` arriving *during* retry #2 (same key):** Because the `ono-worker <-> onod` `Clear` wire protocol has no per-request generation ID, a duplicate `clear_failed(att-1)` from retry #1 that arrives *while* retry #2 is in `pendingClears` is indistinguishable from retry #2 failing. It drains `pendingClears` and bumps `clearSeq`, returning the UI to retryable `idle` (no lockout); if the user clicks retry #3, `onod` `held.rs:179` deduplicates identical `s.emptying.key` (no double-emptying). Avoiding premature cancellation would require a wire-level generation token (out of scope for a minimal fix).
3. **Include `view.ts:234` target-scoping (`matchesTarget`)?** Included in the recommended minimal fix (`m_old_view_unscoped_clearing`); confirm whether to land it alongside `host.ts:193` or split it out.
4. **No real browser engine or live Rust `onod` yet:** Both the prior probe and the planned drive test use `jsdom` + real built `ono-web` + real `ono-worker` (Miniflare) + `Onod` stub. Direct Durable Object pull-skipping inside `Account.#stream()` remains statically inferred from `account.ts:132-160`.
5. **Spock pin fallback:** `1be0a057aa5ae838eaa1cb0716d3af6a828e0c36` is uncached locally; verification used cached `spock 0.21.0` (`6a1d5781`) and repo-pinned `spock 0.18.0`.
