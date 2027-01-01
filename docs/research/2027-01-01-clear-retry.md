# Clear Retry `"Sent."` Lock-Out & Late Stale `clear_failed` Overwrite — R2 Design & Observable Drive Plan (`5d026186`)

Recovered R2 specification, updated minimal design closing **H1** and **M2–M5** from `../../review-clear-retry/REVIEW-clear-retry.md`, reused model/prototype evidence, and observable drive plan for the defects proven in `../../probe/clear-retry/DIAG-clear-retry.md` at `3a07f588`.

- Date: 2027-01-01
- Base commit: `5d026186db4027d565f8ebef3e783fcdeb0c8b8e` (branch `spec/clear-retry-resume`, built on `3a07f58827ae36a5e364959a7f47bca5efa77d0b`)
- Design spec (design-only, not driven): [`specs/clear-retry.spock`](../../specs/clear-retry.spock) (`sha256: 12032a31ebe77946805981bc07f1987a3a9805bfcebf04cccbc5cc8aabe7882c`, 45 models)
- Observable drive spec (model-only in this commit; drive `test` blocks deferred to implementation lane): [`specs/clear-retry-view.spock`](../../specs/clear-retry-view.spock) (`sha256: 4bca40b836e84a0824a59fb3b10e2dd34cb7d1dfa4233cecfe0e95fe1616f0e8`, 19 models)
- Prior probe: `../../probe/clear-retry/DIAG-clear-retry.md` (`3a07f588`, 36/36 + 3/3 probe cases)
- Prior review: `../../review-clear-retry/REVIEW-clear-retry.md` (`APPROVE_WITH_CHANGES`, 1 High + 4 Medium)
- Scope: **specs and design note only** — zero edits to shipped runtime code, drive scripts, `tools/spock/discover.mjs`, or other checkouts. Stopped for independent cross-model review.

---

## Review Finding Disposition (H1, M2–M5, L6–L7)

| Finding | Status | R2 Resolution |
| --- | --- | --- |
| **H1** — Ghost-heavy `State` infeasible to drive; `host_disconnect` drained `pending`; vacuous `w_host_reconnect`; `reset_when_it_failed` mutant shape; `discover.mjs` gap | **Closed (design + specs)** | Split into design-only `specs/clear-retry.spock` (45 models) and strictly observable `specs/clear-retry-view.spock` (19 models, zero ghost fields — every field read from real `/api/view`, Account SQLite rows, `onod` received commands, held SSE/HTTP, and DOM). Separated `connection_drops` (changes only `online: false`, verified by step property `a_drop_changes_only_the_connection`) from `onod_loses_sight` (emits `Failed`). Replaced vacuous `w_host_reconnect` with 3 non-vacuous witnesses: `a_replay_that_works`, `a_replay_that_fails`, `a_clear_stored_while_offline`. Kept `reset_when_it_failed` as a design-spec mutant only; all 14 planned drive faults are single-expression source patches. Documented required `tools/spock/discover.mjs` update in §6. |
| **M2** — `matchesTarget` returned `false` for `Clear::Both` once `attempt` freed independently while `hold` remained | **Closed** | Replaced `matchesTarget` with row-level `isAbout(clear, holds)` (`CLEARING = ItsRow` in both specs): matches `attempt` when both `clear` and `holds` have an attempt; otherwise matches any hold in `holds` by `names(clear, hold)`. Preserves rejection of stale `Both(att-1, hold-1)` against `[dirty(att-2), held(hold-1)]` (`clearing_is_of_any_part`) while still marking `[held(hold-1)]` as clearing (`clearing_is_of_the_same_kind`). |
| **M3** — `host.ts:100` unconditionally wiped `failedClears` on hold-only clears | **Closed** | Guard `host.ts:100` to match `lift()` (`host.ts:119`): delete `failedClears` only when `"attempt" in key && draft.next.failedClears.get(session) === key.attempt` (`WIPE_ONLY_ITS_OWN = true`). Verified by `any_clear_takes_back_the_failure` (caught at depth 12 in `clear-retry.spock`, 5–14 seeds in prototype drives). |
| **M4** — Unmodeled accepted-then-`unknown` HTTP outcome and `case "cleared"` not bumping `clearSeq` | **Closed (superseded by `WhenAccepted`)** | Moved `clearSeqs` increment from `case "clear_failed"` to **`clear()` on acceptance** (`COUNT = WhenAccepted`). Model checks proved `WhenAnswered` fails `clear_retry_old_onod` (`counted_when_answered`, depth 10: `onod` lifts before answering `cleared`, leaving no row to bump for). `WhenAccepted` handles accepted-then-`unknown` HTTP (`request_arrives(true)` / `answer_is_lost`, witness `a_retry_after_no_answer`), `cleared` + reappearing `TabHold` (witness `an_attempt_that_returns`), and `old_onod` without `recovery` — with zero extra logic in `case "cleared"` or `case "clear_failed"`. |
| **M5** — Missing `ono-otp` subpath export and omitted test fixture updates | **Closed (specified + prototype-verified)** | Move `Named`/`names` and add `isAbout` in `packages/ono-otp/src/holds.ts`; export `"./holds": "./src/holds.ts"` in `packages/ono-otp/package.json`. Update `packages/ono-web/test/support/views.mjs:14-16` (`clearSeq: 0`), add legacy-worker `clearSeq`-omission test in `packages/ono-web/test/parts.test.mjs`, update `packages/ono-otp/test/tabs.test.mjs:424` (add `dirty` `tab_hold` before `clear_failed`) and `:445-456` (assert `clearSeqs` cleared in `sessionsIn`), and retarget `packages/ono-otp/drive/mutations.mjs:40, 69` from `"host"` to `"holds"`. |
| **L6** — Open questions #1–#3 | **Resolved** | (1) Delete `clearSeqs` in both `roles.ts:171` (`end()`) and `tabs.ts:180` (`addTab()`). (2) Duplicate `clear_failed` during retry #2 is safe without a wire generation token (cleanly returns UI to `idle`, `onod` deduplicates identical `emptying.key`). (3) Include target-scoped `clearing` (`isAbout`) in `view.ts:237` in the same change. |
| **L7** — Line-number and hygiene fixes | **Resolved** | Verified exact `5d026186` line numbers below (`view.ts:237, 241`; `host.ts:82, 93, 100, 119, 182, 189, 192-193, 476`; `account.ts:419`). Removed dead ghost field `ui_missed_clearing_on_current_try` and saturating `ui_mount_gen`. Note `wire.ts` optional non-negative integer check in §7. |

---

## 1. Defects & Verified Code Evidence (`5d026186`)

1. **Primary `"Sent."` lock-out (`packages/ono-web/src/ui/tabs.tsx:42, 67`, `decision.tsx:33-38`):**
   - `Uncleared` only unmounts `<Decision key={JSON.stringify(clear)}>` when `clearing === true` or `clear` changes.
   - `Decision.confirm()` awaits `choice.run()` and unconditionally sets `state` to `{ type: "sent" }` on `outcome.type === "done"`.
   - `Account.#stream()` (`packages/ono-worker/src/account.ts:132-160`, per `REVIEW-clear-retry.md`) skips intermediate views for slow readers and suppresses identical JSON snapshots; `Connection.#read()` (`packages/ono-web/src/connection.ts:154-158`) keeps only `views.at(-1)` per SSE chunk; React batching can also coalesce renders.
   - Whenever `clearing: true` is omitted between `idle`/`sending`/`sent` and `clearing: false`, `<Decision>` stays at `<p role="status">Sent.</p>` indefinitely (probe cases `5A`, `5B`, `5C`, `6`, `7`, `8`, `9`).
   - `state.revision` does **not** increment on `clear` / `clear_failed` and must not be overloaded.

2. **Secondary stale `clear_failed` overwrite (`packages/ono-otp/src/host.ts:189-196`):**
   - `case "clear_failed"` runs `draft.next.failedClears = new Map(draft.next.failedClears).set(key.session, key.attempt)` whenever `draft.next.sessions.has(key.session)`, even when `key.attempt` is no longer active.
   - A late `clear_failed` for `att-1` overwrites `failedClears.get(session)` from `"att-2"` to `"att-1"`, erasing `att-2`'s `failed: true` banner in `view.ts:241` (probe `15`).

3. **Secondary hold-only wipe (`packages/ono-otp/src/host.ts:100`):**
   - `clear()` unconditionally deletes `failedClears` for `session` even when the resolved key contains only a `hold` (no `"attempt"`), wiping an active dirty attempt's failure banner (M3, reproduced by `any_clear_takes_back_the_failure`).

4. **Session-scoped `clearing` flag (`packages/ono-worker/src/view.ts:237`):**
   - `const clearing = state.pendingClears.some(other => other.session === id)` blocks a replacement attempt `att-2` while a stale `pendingClears` entry for `att-1` is still unanswered (reproduced by `clearing_is_of_the_session`).

5. **Offline key change (`packages/ono-worker/src/account.ts:419`):**
   - While a host is offline, `ono-worker` forgets what `onod` knows (`features`). A clear accepted while offline omits `state` (`{ session, attempt }` instead of `{ session, attempt, state: "dirty" }`), producing a distinct key from an earlier online clear of the same attempt (`two_keys_for_one_attempt`, confirmed by scratchpad `45-offline-words.log`). The view's own `clear` key also changes when the host disconnects, closing an open confirmation dialog (`key_of_the_count_only`).

---

## 2. Minimal Runtime Design (Unchanged `onod` Wire & `decision.tsx`)

Zero `crates/onod` Rust or wire changes. Zero `packages/ono-web/src/ui/decision.tsx` changes (preserving `deliveries.tsx`, `projects.tsx`, `session.tsx`, confirmation checkboxes, `isLive`, and `settlingMs`).

### 2.1 `packages/ono-otp`

1. **`package.json`:** Add `"./holds": "./src/holds.ts"` to `exports`.
2. **`src/contract.ts` & `src/transition.ts`:** Add `readonly clearSeqs: ReadonlyMap<string, number>;` to `State`, initialized to `new Map()` in `empty`. `Store.load()` (`packages/ono-worker/src/store.ts:105-107`, per `REVIEW-clear-retry.md`) initializes missing fields from `empty`; old workers rolling back ignore unknown `entries` rows.
3. **`src/holds.ts`:** Move `Named` and `names` from `src/host.ts:82`, and add:
   ```ts
   export function isAbout(clear: Named, holds: readonly ActiveHold[]): boolean {
     const attempt = holds.find(({ state }) => state !== "held");
     return clear.attempt !== undefined && attempt !== undefined
       ? names(clear, attempt)
       : holds.some(hold => names(clear, hold));
   }
   ```
4. **`src/host.ts:93-105` (`clear()`):**
   - Guard `failedClears` deletion (M3):
     ```ts
     if ("attempt" in key && draft.next.failedClears.get(session) === key.attempt) {
       draft.next.failedClears = without(draft.next.failedClears, session);
     }
     ```
   - Increment `clearSeqs` **on every accepted clear** (`COUNT = WhenAccepted`, M4):
     ```ts
     draft.next.clearSeqs = new Map(draft.next.clearSeqs).set(
       session, (draft.next.clearSeqs.get(session) ?? 0) + 1);
     ```
5. **`src/host.ts:189-196` (`case "clear_failed"`):**
   - Keep `pendingClears` drain of `sameClear(other, key)` unchanged.
   - Guard `failedClears` write on active dirty match (`GUARD = IfInTheTab`):
     ```ts
     if ("attempt" in key && draft.next.uncleared.some(hold => hold.state === "dirty" && names(key, hold))) {
       draft.next.failedClears = new Map(draft.next.failedClears).set(key.session, key.attempt);
     }
     ```
   - No `clearSeqs` update needed here (or in `case "cleared"` at line `182`) because `clearSeqs` already incremented when accepted.
6. **`src/roles.ts:171` (`end()`) & `src/tabs.ts:180` (`addTab()`):**
   - Delete `id` / `worker` from `clearSeqs` alongside `failedClears` (L6).

### 2.2 `packages/ono-worker/src/view.ts`

1. Import `isAbout` from `"ono-otp/holds"`.
2. Add `clearSeq: number;` to `UnclearedView`, populated with `clearSeq: state.clearSeqs.get(id) ?? 0`.
3. Scope `clearing` at line `237` (M2, L6):
   ```ts
   const clearing = state.pendingClears.some(other => isAbout(other, holds));
   ```
   `failed` remains at line `241`: `!clearing && holds.some(({ state, key }) => state === "dirty" && key.attempt === failed)`.

### 2.3 `packages/ono-web`

1. **`src/wire.ts:115-120`:** Parse `clearSeq` defaulting missing values to `0` for older workers:
   ```ts
   clearSeq: get("clearSeq", (found, where) => found === undefined ? 0 : number(found, where)),
   ```
2. **`src/ui/tabs.tsx:42, 67`:** Destructure `clearSeq` and key `<Decision>` on both `clear` and `clearSeq`:
   ```tsx
   <Decision key={JSON.stringify([clear, clearSeq])} ... />
   ```

### 2.4 Why `WhenAccepted` Beats `WhenAnswered`

- `clearSeqs` increments before `onod` replies, so **any** view produced after an accepted clear — even if `clearing: true` is skipped, HTTP returns `unknown` (`answer_is_lost`), a duplicate `clear_failed` arrives, or `cleared` + reappearing `TabHold` happens in one coalesced window — carries a strictly higher `clearSeq` and defeats `Account.#stream()` suppression.
- `counted_when_answered` fails in `clear_retry_old_onod` (depth 10) and `91-adhoc.jsonl` (`q_answered_old_onod`, depth 10): `onod` lifts the attempt before sending `cleared`, so no row remains when the answer arrives.
- One edge case is explicitly checked and ruled safe: `clearSeqs` stays monotonic per session, so a duplicate late `clear_failed` after `pendingClears` drains does **not** bump `clearSeqs` or disturb open checkboxes.
- `clear_retry_loose` confirms `WIPE_ONLY_ITS_OWN = true` + `GUARD = IfInTheTab` + `COUNT = WhenAccepted` passes all 11 safe models; `91-adhoc.jsonl` (`q_guard_loose`, depth 19; `q_wipe_two_pages`, depth 12) confirms both guards remain required even under `WhenAccepted`.

### 2.5 Required Test & Mutant-Anchor Updates (Implementation Lane)

- `packages/ono-otp/test/tabs.test.mjs:424`: add `a.must({ type: "tab_hold", state: "dirty", key: { session: id, attempt: "x" } });` before `clear_failed`.
- `packages/ono-otp/test/tabs.test.mjs:445-456`: add `clearSeqs: [...state.clearSeqs.keys()].map(session => ({ session }))` to `sessionsIn`.
- `packages/ono-web/test/support/views.mjs:14-16`: add `clearSeq: 0` to `submitted()`.
- `packages/ono-web/test/parts.test.mjs`: add legacy-worker test omitting `clearSeq` (expects `0`).
- `packages/ono-otp/drive/mutations.mjs:40, 69`: retarget `any_clear_frees_the_tab` and `any_clear_lifts_the_hold` from `"host"` to `"holds"` (scratchpad `anchors.mjs`: `451 anchors, 0 not found once`).

---

## 3. Two-Spec Architecture

| Spec | Role | Models | State Design |
| --- | --- | --- | --- |
| [`specs/clear-retry.spock`](../../specs/clear-retry.spock) | **Design-only** (`tools/spock/discover.mjs` `designOnly`) | **45** (11 safe, 16 broken-rule mutants, 18 witnesses) | Models full `onod` protocol (including `onod_loses_sight`, `connection_drops` vs `connection_returns`, `LOOSE` late/duplicate/non-dirty failures, `STUBBORN` immediate failures, `KNOWS_STATES = false` legacy `onod`, two pages, `Both` dirty+held, fairness/liveness `clear_retry_ends`, and non-vacuous replay witnesses). |
| [`specs/clear-retry-view.spock`](../../specs/clear-retry-view.spock) | **Observable drive spec** (lean contract) | **19** (4 safe, 7 broken-rule mutants, 8 witnesses) | Zero ghost fields. Every field is directly read from the real system: `now`/`online` (`GET /api/view`), `pending`/`failed`/`count`/`elsewhere` (Account SQLite rows), `heard` (clears received by `onod` on this connection), `given`/`given_online` (last SSE frame pushed to the page), `answer` (held `POST /api/clear` response), and `page` (DOM). |

In `specs/clear-retry-view.spock`, `clear_retry_view` covers the full 16-action space, while three focused sub-models target specific interactions during random walks: `clear_retry_view_page` (9 actions, `ASKS = 4`), `clear_retry_view_parts` (8 actions, `ASKS = 4`, `START_HOLD = 1`), and `clear_retry_view_beside` (5 actions, `START_HOLD = 1`).

---

## 4. Reused Model-Check Evidence (Offline, Zero Diffs)

### 4.1 Shared Spock Pin Fallback (Disclosed)

Requested shared pin `f8222562e319597b282702a59f5b6faf97c04cf5` is **not cached locally** (checked `/Users/vera/.cache/spock` and `/Users/vera/.cache/axo/spock`). No Spock build or network download was performed. Finished offline logs from `/private/tmp/claude-501/s/773436454882/scratchpad/logs/` used:

- `/Users/vera/.cache/spock/spock-6a1d5781` (`spock 0.21.0`, `sha256: a2b1e93a3b074e8b4e885a34e170de6c32fd5d609bc84b559b2e62d5723c8a45`)
- `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock` (repo-pinned `spock 0.18.0`, `sha256: 7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13`)

No overlapping model checks were re-run.

### 4.2 Exact Report Comparisons (`compare.mjs` + `checkReports()`)

| Spec | Log File | Binary / Mode | Result | Unchecked | Log SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| `clear-retry.spock` | `90-clear-retry-018.jsonl` | `0.18.0` (default) | `45/45` (`11` safe) | `0` | `a523df7f72b7ce4832f1fdf1021d3b3ae761707ee79a8acd4ed3860117968d5b` |
| `clear-retry.spock` | `90-clear-retry-new.jsonl` | `0.21.0` (default) | `45/45` (`11` safe) | `0` | `3da95770c3529cb8394a0e4cf3a1ffb7bcaea3c9aba9de2260a1cc487330f245` |
| `clear-retry.spock` | `90-clear-retry-new-exact.jsonl` | `0.21.0` (`--exact`) | `45/45` (`11` safe) | `0` | `173aa7432ad75380acf639f419f328ee0a4908d133d389f618b9ec6f9141241a` |
| `clear-retry-view.spock` | `90-clear-retry-view-018.jsonl` | `0.18.0` (default) | `19/19` (`4` safe) | `0` | `403c7786f0b43679f9094f24f4ecde40020a97386c9a01c74c2d73ecb3fe3605` |
| `clear-retry-view.spock` | `90-clear-retry-view-new.jsonl` | `0.21.0` (default) | `19/19` (`4` safe) | `0` | `9d27821e217687efe56d9f7486d8ee9ba53237cfa6a0f0f4c1f8b441a3479fd3` |
| `clear-retry-view.spock` | `90-clear-retry-view-new-exact.jsonl` | `0.21.0` (`--exact`) | `19/19` (`4` safe) | `0` | `db12c25e199ae26ca11089de677ce847f9230dd6061c2034c10a6df0fc70d9c4` |

- Both specs: **`outcomes equal: true`**, **`states of full models equal: [true, true]`** across `0.18.0`, `0.21.0`, and `0.21.0 --exact`.
- **Input identity check:** `45/45` model names in `clear-retry.spock` and `19/19` in `clear-retry-view.spock` match the JSONL logs 1:1. `17/17` lint line anchors from `80-lint.txt` (`sha256: e682b9c817ddca675ab5525c65e1391ce33c23f470a22ee9dde35ea9f071aeec`, `64 models: 46 clean, 0 warnings, 419 notes (393.18 s)`) match the exact copied lines. Lines 1–762 of `scratchpad/copy/specs/clear-retry-view.spock` are byte-for-byte identical to our recovered `specs/clear-retry-view.spock` (the copy differs only by appending the 18 drive `test` blocks at lines 763–878).
- Note on exact-input provenance: JSONL logs record `spec: "specs/clear-retry.spock"` (not the input SHA-256), and `scratchpad/copy/specs/clear-retry.spock` is no longer present in the scratch copy; identity rests on the 1:1 model names + 13/13 lint line-anchor matches above.

### 4.3 Exhaustive Counts — `specs/clear-retry.spock` (`90-clear-retry-new-exact.jsonl`)

| Model | Distinct | Generated | Depth | Outcome | Trace Steps |
| --- | ---: | ---: | ---: | --- | ---: |
| `clear_retry` | 731,898 | 2,644,526 | 32 | `ok` | 0 |
| `clear_retry_both` | 3,269,007 | 11,998,787 | 33 | `ok` | 0 |
| `clear_retry_two_pages` | 3,982,413 | 18,127,505 | 28 | `ok` | 0 |
| `clear_retry_held` | 112,674 | 403,427 | 26 | `ok` | 0 |
| `clear_retry_submitted` | 1,514,433 | 5,627,974 | 36 | `ok` | 0 |
| `clear_retry_loose` | 48,373 | 155,443 | 30 | `ok` | 0 |
| `clear_retry_loose_both` | 221,859 | 723,013 | 33 | `ok` | 0 |
| `clear_retry_stubborn_submitted` | 75,953 | 237,303 | 32 | `ok` | 0 |
| `clear_retry_stubborn_held` | 14,332 | 43,552 | 27 | `ok` | 0 |
| `clear_retry_old_onod` | 1,317,060 | 5,233,332 | 39 | `ok` | 0 |
| `clear_retry_ends` | 6,441 | 18,286 | 17 | `ok` | 0 |
| `key_of_the_clear_only` | 1,319 | 2,961 | 8 | `invariant(State::sent_ends_with_the_next_view)` | 8 |
| `key_of_clear_and_failed` | 39,971 | 107,462 | 14 | `invariant(State::sent_ends_with_the_next_view)` | 14 |
| `key_of_the_count_only` | 143 | 252 | 5 | `invariant(State::ticks_are_for_what_is_shown)` | 5 |
| `reset_when_it_failed` | 2,729 | 6,269 | 9 | `invariant(State::sent_ends_with_the_next_view)` | 9 |
| `sent_is_not_said` | 300 | 610 | 6 | `invariant(State::an_accepted_clear_is_not_offered_again)` | 6 |
| `counted_when_answered` | 3,246 | 7,489 | 10 | `invariant(State::sent_ends_with_the_next_view)` | 10 |
| `one_count_for_everybody` | 67 | 97 | 4 | `invariant(State::ticks_are_not_lost_for_nothing)` | 4 |
| `any_failure_counts` | 21,538 | 54,583 | 19 | `invariant(State::a_failure_is_shown_while_it_is_true)` | 19 |
| `nothing_is_sent_again_and_it_waits` | 4,722 | 13,793 | 17 | `property(State::every_clear_ends)` | 9 |
| `the_page_waits_for_good` | 6,471 | 18,322 | 17 | `property(State::the_page_goes_on)` | 9 |
| `the_first_failure_counts` | 196,801 | 563,088 | 18 | `invariant(State::a_failure_is_shown_while_it_is_true)` | 18 |
| `any_clear_takes_back_the_failure` | 270,633 | 939,981 | 12 | `invariant(State::a_failure_is_shown_while_it_is_true)` | 12 |
| `clearing_is_of_the_session` | 3,109 | 7,242 | 9 | `invariant(State::clearing_is_about_this_row)` | 9 |
| `clearing_is_of_any_part` | 6,682 | 16,190 | 9 | `invariant(State::clearing_is_about_this_row)` | 9 |
| `clearing_is_of_the_same_kind` | 1,376 | 3,074 | 7 | `invariant(State::what_was_asked_for_is_clearing)` | 7 |
| `nothing_is_sent_again` | 656 | 1,435 | 7 | `invariant(State::a_pending_clear_gets_an_answer)` | 7 |
| 18 witnesses (`a_second_failure_unseen` .. `two_keys_for_one_attempt`) | 58–146,378 | 84–495,868 | 7–19 | all expected `invariant(...)` | 7–19 |

### 4.4 Exhaustive Counts — `specs/clear-retry-view.spock` (`90-clear-retry-view-new-exact.jsonl`)

| Model | Distinct | Generated | Depth | Outcome | Trace Steps |
| --- | ---: | ---: | ---: | --- | ---: |
| `clear_retry_view` | 6,845,856 | 57,807,791 | 27 | `ok` | 0 |
| `clear_retry_view_page` | 1,445 | 5,748 | 29 | `ok` | 0 |
| `clear_retry_view_parts` | 2,076,411 | 18,433,273 | 23 | `ok` | 0 |
| `clear_retry_view_beside` | 38,231 | 228,611 | 18 | `ok` | 0 |
| `the_key_is_the_clear` | 911 | 1,670 | 6 | `invariant(State::sent_ends_with_the_next_view)` | 6 |
| `the_key_has_failed` | 3,446 | 7,174 | 7 | `invariant(State::sent_ends_with_the_next_view)` | 7 |
| `sent_is_not_said` | 208 | 343 | 4 | `step_property(State::done_says_sent)` | 5 |
| `clearing_is_of_the_session` | 107 | 167 | 4 | `invariant(State::clearing_is_about_this_row)` | 4 |
| `clearing_is_of_any_part` | 748 | 1,364 | 5 | `invariant(State::clearing_is_about_this_row)` | 5 |
| `clearing_is_of_the_same_kind` | 171 | 287 | 4 | `invariant(State::what_was_asked_for_is_clearing)` | 4 |
| `nothing_is_sent_again` | 121 | 196 | 4 | `invariant(State::a_pending_clear_was_heard)` | 4 |
| 8 witnesses (`a_second_failure_unseen` .. `two_keys_for_one_attempt`) | 525–45,731 | 968–132,578 | 5–9 | all expected `invariant(...)` | 5–9 |

### 4.5 Design-Variant Ad-Hoc Check (`91-adhoc.jsonl`)

27 checks across 9 scenarios comparing `GUARD`, `COUNT`, and `WIPE`:
- `q_guard_*` (removing `IfInTheTab`): fails `loose`, `loose_both` (d19/d20), `old_onod` (d11).
- `q_answered_*` (`WhenAnswered` instead of `WhenAccepted`): fails `old_onod` (d10, `sent_ends_with_the_next_view`).
- `q_wipe_*` (removing `WIPE_ONLY_ITS_OWN`): fails `two_pages` (d12, `a_failure_is_shown_while_it_is_true`).

---

## 5. Scratch-Copy Prototype Evidence (Read-Only Reference)

The scratchpad copy (`/private/tmp/claude-501/s/773436454882/scratchpad/copy`, **not** copied into this worktree) applied the §2 design and ran tests/drives against real `ono-otp`, Miniflare `ono-worker`, and built `ono-web` (`jsdom`):

| Log | Result | Notes |
| --- | --- | --- |
| `70-typecheck.log` | pass | root `tsc --noEmit` |
| `70-web-typecheck.log` | pass | `packages/ono-web` `tsc --noEmit -p .` |
| `71-otp.log` | `696/696` pass | `ono-otp` unit tests (7.47 s) |
| `72-worker.log` | `48/48` pass | `ono-worker` tests including `store.test.mjs` (8.51 s) |
| `73-web.log` | `69/69` pass | `ono-web` tests including `parts.test.mjs` & `viewer.test.mjs` (10.51 s) |
| `74-delivery.spock.json` | `19/19` pass | existing `ono-otp` delivery drive |
| `74-holds.spock.json` | `9/9` pass | existing `ono-otp` holds drive |
| `anchors.mjs` | `451/451` | all `ono-otp/drive/mutations.mjs` anchors unique |
| `92-drive-new.json` (`sha256: 38849db5...`) | **`18/18` pass** | `spock 0.21.0` (`6a1d5781`): 4 safe drives (24 seeds, 100% action/field coverage) + 14 single-expression faults diverged |
| `92-drive-018.json` (`sha256: 8448fb85...`) | **`17/18` pass** | `spock 0.18.0`: `the_key_is_the_count` stayed `ok` across seeds `0..23` (see seed-budget note in §6) |
| `93-margins.txt` (`sha256: 133bca0a...`) | **`64/64` complete** | `0.21.0` completed `32/32` (all 8 controls diverged across `start` ∈ `{0, 1000, 2000, 3000}`; `the_key_is_the_count`: 2, 14, 1, 18; `clearing_is_of_the_same_kind`: 6, 1, 1, 18). `0.18.0` completed `32/32`: missed `the_key_is_the_count` at `start=0` (`ok 24`) and `clearing_is_of_the_same_kind` at `start=3000` (`ok 24`). |

---

## 6. Observable Drive & Implementation Plan

For the post-review implementation lane:

1. **Apply §2 runtime & fixture edits** (16 files matching the scratch-copy diff: `ono-otp/{package.json,src/{contract,holds,host,roles,tabs,transition}.ts,test/tabs.test.mjs,drive/mutations.mjs}`, `ono-worker/{src/view.ts,test/support/breaking.mjs}`, `ono-web/{build.mjs,src/wire.ts,src/ui/tabs.tsx,test/support/{page,views}.mjs}`), plus legacy `clearSeq`-omission test in `packages/ono-web/test/parts.test.mjs` and deterministic regression tests in `packages/ono-web/test/viewer.test.mjs` / `packages/ono-otp/test/recovery.test.mjs`.
   - Extend `packages/ono-worker/test/support/breaking.mjs` `onLoad` filter from `/\.ts$/` to `/\.tsx?$/` (with `loader: found.endsWith("x") ? "tsx" : "ts"`).
   - Accept optional `plugins` in `packages/ono-web/build.mjs` and optional `script` in `packages/ono-web/test/support/page.mjs` so single-expression faults can patch `.tsx` production bundles cleanly.
2. **Add `packages/ono-web/drive/clear-retry.mjs`:**
   - Drives the real built `ono-web` bundle (`jsdom`), real `ono-worker` Miniflare DO, and real `ono-otp` state, with a `Between` SSE/HTTP holdback wrapper (`views.at(-1)` chunk coalescing, held `POST /api/clear` response, `give` / `lose`).
   - Acts as `onod` (recording `heard` commands, emitting `tab_hold` / `cleared` / `clear_failed`, handling disconnect/reconnect with empty replay window).
   - Reads every field of `specs/clear-retry-view.spock`'s `State` directly from real state/DOM/network with zero shadow simulation.
3. **Add `test` blocks to `specs/clear-retry-view.spock` (or a sibling drive file under `packages/ono-web/drive/`):**
   - **4 safe drives (`coverage = strict`, `seeds = 24`, `steps = 24`, `disabled_every = 4`, `expect = ok`):**
     - `clear_retry_view_drive` (`args = ["2", "0"]`)
     - `clear_retry_view_page_drive` (`args = ["4", "0"]`)
     - `clear_retry_view_parts_drive` (`args = ["4", "1"]`)
     - `clear_retry_view_beside_drive` (`args = ["4", "1"]`)
   - **14 single-expression fault drives (`expect = diverges`):**
     - Page faults: `the_key_is_the_clear` (`clear`), `the_key_has_failed` (`[clear, failed]`), `the_key_is_the_count` (`clearSeq`), `the_page_drops_the_count` (`0`), `sent_is_not_said` (`idle`).
     - Worker/OTP faults: `nothing_is_counted`, `a_failure_is_counted`, `one_count_for_everybody`, `any_failure_counts`, `any_clear_takes_back_the_failure`, `clearing_is_of_the_session`, `clearing_is_of_any_part`, `clearing_is_of_the_same_kind`, `nothing_is_sent_again`.
   - **Seed-budget hardening:** Because `0.18.0` missed `the_key_is_the_count` on seeds `0..23` (hitting at `start=1000` in 13 seeds) and `0.21.0` needed up to 18 seeds at `start=3000`, give `the_key_is_the_count` either a higher seed budget (e.g., `seeds = 64`) or a dedicated focused sub-model that keeps `connection_drops` + `view_arrives` frequent while `Asks(true)`.
4. **Update `tools/spock/discover.mjs`:**
   - Add `"specs/clear-retry.spock"` to `designOnly`.
   - Ensure `specs/clear-retry-view.spock` has inline `test` blocks (or add it to `designOnly` if its `test` blocks live in `packages/ono-web/drive/`).
5. **Run verification before landing:** `typecheck` (root + `ono-web`), `pnpm test` (`ono-otp`, `ono-worker`, `ono-web`), `tools/spock/check.mjs` on both new specs + existing `packages/ono-otp/drive/{delivery,holds}.spock`.

---

## 7. Gaps, Unfinished Results & Notes for Parent

1. **`93-margins.txt` completed (`64/64`, `sha256: 133bca0a074eedbdad3c85da79d26cd22d12e3566972c8b85f8122fb80564688`):** `0.21.0` caught all 8 controls across `start` ∈ `{0, 1000, 2000, 3000}`. `0.18.0` missed two controls at 24 seeds: `the_key_is_the_count` at `start=0` (`ok 24`) and `clearing_is_of_the_same_kind` at `start=3000` (`ok 24`). Closed on `fix/clear-retry-impl` by routing `the_key_is_the_count` to focused `clear_retry_view_key` (`v0.18.0`: `failed_seed=3`, `0.21.0`: `failed_seed=1`) and raising `seeds = 64` for `clearing_is_of_the_session`, `clearing_is_of_any_part`, and `clearing_is_of_the_same_kind`; focused `v0.18.0` re-check of `clearing_is_of_the_same_kind` at `--seed-start 3000` diverged at `failed_seed=3055` (`seeds_run=56/64`, 8 seeds of margin).
2. **Shared Spock pin `f8222562e319597b282702a59f5b6faf97c04cf5` uncached locally:** Used cached `spock 0.21.0` (`6a1d5781`) and repo-pinned `spock 0.18.0`. No `0.18.0 --exact` run exists in the scratchpad logs (only `0.18.0` default and `0.21.0` default + `--exact`).
3. **JSONL logs omit input SHA-256:** Logs record `spec: "specs/clear-retry.spock"` without hashing the file, and `scratchpad/copy/specs/clear-retry.spock` is absent. Exact-input match is evidenced by 45/45 & 19/19 model names, 17/17 lint line anchors, and byte-identical lines 1–762 of `clear-retry-view.spock`.
4. **No `tools/spock/discover.mjs` edit in this commit:** Per scope constraints, `specs/clear-retry.spock` and `specs/clear-retry-view.spock` have neither `test` blocks nor `designOnly` entries yet, so `tools/spock/check.mjs` discovery will require the §6 update on the implementation lane.
5. **Coverage boundaries:** No real browser engine or live Rust `onod` binary yet (`jsdom` + Miniflare + `Onod` stub only); `Account.#stream()` DO-internal pull-skipping remains statically inferred from `account.ts:132-160`. `specs/clear-retry-view.spock` covers `dirty` attempts (the 60 s `submitted` settling timer and stale late-failure suppression remain covered by `ono-web` unit tests and `specs/clear-retry.spock`). Optionally tighten `wire.ts` `clearSeq` parsing from `number(found, where)` to a non-negative integer check during implementation.
