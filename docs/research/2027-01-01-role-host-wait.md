# M2: `#hostAnswer` wait contract for deletes, replays, and timeouts (Option A)

Design, offline probe evidence, Spock models, Option A implementation (`packages/ono-worker/src/otp.ts`), focused regression tests, and real Miniflare drives for **M2** of `REVIEW-role-worker.md` at `18b85324` and `REVIEW-role-host-wait.md` (`51e80137`).

- Date: 2027-01-01
- Base commit: `18b853245e5a6cbb8e2f89f451465263d8487967` (spec baseline `51e80137dc3c9a4124fa6909efeda4c721684887`)
- Spec & inline drives: [`specs/role-host-wait.spock`](../../specs/role-host-wait.spock)
- Implementation: [`packages/ono-worker/src/otp.ts`](../../packages/ono-worker/src/otp.ts)
- Regression tests: [`packages/ono-worker/test/host-wait.test.mjs`](../../packages/ono-worker/test/host-wait.test.mjs)
- Miniflare driver: [`packages/ono-worker/drive/role-host-wait.mjs`](../../packages/ono-worker/drive/role-host-wait.mjs)
- Preserved lane ownership: **no edits** to `specs/role-change-worker.spock`, `tools/spock/discover.mjs`, `packages/ono-worker/test/support/*`, or `packages/ono-mcp/*`.

## 1. Existing contracts audited & Option A decision

| Source | Contract |
|---|---|
| [`packages/ono-worker/src/otp.ts:1-2`](../../packages/ono-worker/src/otp.ts#L1-L2) | *"Commands that a host has to carry out wait for its answer, for a while. The state keeps what was asked, so giving up waiting loses nothing."* |
| [`packages/ono-worker/README.md:185,226-227`](../../packages/ono-worker/README.md#L226-L227) | 30 s bounded wait for opens, adoptions, deletes, and configurations; after 30 s the worker returns what is known while keeping the pending command in force. |
| [`packages/ono-mcp/src/errors.ts:47-55,186`](../../packages/ono-mcp/src/errors.ts#L47-L55) | `ContractError { code: "unavailable" }` maps to `agentUnavailable` with `retry: "safe"` for `agents` tools (`agents_delete`, `agents_create`) and `retry: "afterBackoff"` for `extension` tools (`agents_adopt`, `agents_wake`, `agents_configure`). |
| [`docs/rfds/RFD0014-idle-parking.md:69`](../rfds/RFD0014-idle-parking.md#L69) | `#hostAnswer` looks up commands under the worker (`workerOfCommand`) and matches `host_result` by both `pending.request` and `pending.session` (the tab the command was sent with, not the worker ID). |
| [`packages/ono-worker/test/tabs.test.mjs:233-262`](../../packages/ono-worker/test/tabs.test.mjs#L233-L262) | Explicit regression test: `agents_wake` replayed while a multi-tab worker's second tab (`"second"`) is being opened **must wait** for that in-flight `agents_wake` command and report its `ok` or `failed` outcome. |
| [`packages/ono-worker/test/adoption.test.mjs:98-120`](../../packages/ono-worker/test/adoption.test.mjs#L98-L120) | When an older `onod` without `adopt` connects while `agents_adopt` waits, `failUnanswerable` deletes the pending entry and `#hostAnswer` wakes up fast with `agentUnavailable` (`"too old to adopt"`). |
| [`packages/ono-worker/test/hosts.test.mjs:69-102`](../../packages/ono-worker/test/hosts.test.mjs#L69-L102) | `host_result` naming a wrong session is ignored; overlapping `agents_delete(erase)` keeps unconfirmed commands in `pendingHostCommands` until answered by the owning host. |

**Independently approved Option A (implemented):**
- Preserve the existing 30 s bounded-wait current-state / accepted-while-pending contract across all five callers without returning `unavailable` (which would falsely signal `retry: "safe"` in MCP and `Refused(ByWorker)` in `onod`, violating `refused_means_nothing_happened`).
- Document explicitly in [`packages/ono-worker/README.md`](../../packages/ono-worker/README.md) that:
  - Live `agents_delete(archive)` returns `status: "archived"` after 30 s while the delete stays pending; live `agents_delete(erase)` returns `{}` while the session still exists as `archived` in storage; direct WS `role_change_result` returns `{ error: null }` after 30 s (for normal `ono mcp handoff` calls, `onod`'s 10 s timeout reports unknown first).
  - Because the command stays in `pendingHostCommands`, a late `host_result: failed` from `onod` unarchives the session and restores its suspended roles.

## 2. `#hostAnswer` split-selection implementation (`packages/ono-worker/src/otp.ts`)

The five callers of `#hostAnswer` fall into **two distinct contracts**:

| Caller | Emits `host_command`? | `#hostAnswer` selector | Why |
|---|---|---|---|
| `agents_delete` (`archive` / `erase`, live) | Yes (fresh `request` per call) | `#emittedHostCommand(applied, "agents_delete")` | Isolates overlapping live deletes by emitted `request` |
| `agents_delete` (`archive` / `erase`, ended) | **No** (`archiveEnded` / `erase` + `settleDeletes`) | `#emittedHostCommand` -> `undefined` (returns at once) | Fixes Probe 3a–3e bug where ended archive/erase waited on an earlier live delete and propagated its failure |
| `agents_configure` (live) | Yes (always when `applied.ok`) | `#emittedHostCommand(applied, "agents_configure")` | Isolates overlapping live configures by emitted `request` |
| `agents_adopt` (first & replay while `pending`) | First: yes; replay: no | `#replayHostCommand(applied, agentId, "agents_adopt")` | Preserves Probes M2-1a–c so pending replays observe `ok`, `failed`, or older-`onod` drop |
| `agents_wake` (first & replay while opening / `Tab2`) | First: yes; replay: no | `#replayHostCommand(applied, id, "agents_wake")` | Preserves `tabs.test.mjs:233-262` (`WakeTab`) and Probes M2-2a–b |
| `agents_create` (first & replay with same key + digest) | First: yes; replay: no | `#replayHostCommand(applied, session.id, "agents_create")` | Preserves Probe M2-3 so pending replays observe `ok` or `failed` (and `creations` cleanup) |

Hardening applied per `REVIEW-role-host-wait.md` L3:
- `#hostAnswer` accepts `Pick<HostCommand, "request" | "session" | "command"> | undefined` (compatible with both emitted effects and stored `pendingHostCommands` entries).
- `#emittedHostCommand` filters by `effect.type === "host_command" && effect.command.name === name`.
- `input.type === "host_result" && input.request === pending.request && input.session === pending.session` is checked strictly **before** `!this.#state.pendingHostCommands.has(pending.request)` (critical for live `erase` after `ended`, Probe M2-6).
- The `"too old to adopt"` vanish fallback is guarded by `pending.command.name === "agents_adopt"`, matching `host.ts:436`.

## 3. Resolution of `REVIEW-role-host-wait.md` Findings

| Finding | Resolution |
|---|---|
| **M1** (`discover.mjs` error without `test` or `designOnly`) | Added inline `test` blocks directly in [`specs/role-host-wait.spock`](../../specs/role-host-wait.spock); `node tools/spock/discover.mjs` passes with zero edits to `tools/spock/discover.mjs`. |
| **M2** (`agents_create` replay & overlapping `agents_configure` missing) | Added `Create` to `ReplayOp` (`can_replay_create_and_succeed`, `can_replay_create_and_fail`, `create_replay_effects_only`), added `ConfigureWait` (`configure_wait`, 3 witnesses, 7 negative controls), and paired real Miniflare drives + regression tests for both. |
| **M3** (Option A tensions & direct `BrokenFailure` control on README model) | Added `readme_delete_timeout_as_failure` directly on `delete_wait_readme_timeout`, targeted the real Miniflare delete drive at `delete_wait_readme_timeout` with `drive_readme_delete_timeout_as_failure`, and documented `erase` `{}` / WS `error: null` / late-failure risk in [`packages/ono-worker/README.md`](../../packages/ono-worker/README.md). |
| **L1** (stale Spock pin citation) | Updated pin disclosure below for shared pin `3755fb792ef05c6e81129f356942cb8c9998a13f`. |
| **L2** (stale comments in spec) | Fixed `delete_wait_shipped_timeout` -> `delete_wait_readme_timeout` and `DelCaller` slots 0, 1, and 2 comments in [`specs/role-host-wait.spock`](../../specs/role-host-wait.spock). |
| **L3** (helper type, effect filter, vanish guard) | Implemented `Pick<HostCommand, "request" | "session" | "command">`, `effect.command.name === name` filter, and `pending.command.name === "agents_adopt"` vanish guard in [`packages/ono-worker/src/otp.ts`](../../packages/ono-worker/src/otp.ts) and mirrored in `specs/role-host-wait.spock`. |

## 4. Offline Miniflare probe evidence (base `18b85324`, not duplicated)

Prior probes in `~/.gemini/antigravity-cli/brain/f3f58bf2-b718-4b31-9f2d-fdd82cc55e6b/scratch/probe-evidence.txt` (Probes 3a–3e) confirmed ended `agents_delete(archive)` and ended `agents_delete(erase)` both waited on earlier live deletes and propagated their failure.

Additional non-duplicative offline probes (`scratch/probe-m2-host-wait.mjs`, SHA-256 `4cd6d3bae95034720eabc7a0891ea573ae8e602fc88fc2344b6e9cbf98de8698`; output `scratch/probe-m2-evidence.txt`, SHA-256 `f1d66e3a24c5efaa7d4bf975cdb805840c0153cfcb6597f800724160bdf9729d`) verified:
- **M2-1a/b/c:** `agents_adopt` pending replay waits for `ok`, `failed`, and older-`onod` drop.
- **M2-2a/b:** `agents_wake` pending replay on an ended session waits for `ok` and `failed`.
- **M2-3:** `agents_create` pending replay waits for `failed` (and clears `creations`).
- **M2-4a/b/c:** Option A timeout behavior (`HOST_WAIT_MS = 120` in-memory override): `create`/`adopt`/`wake` return `status: "starting"`; live `archive` returns `status: "archived"` / WS `error: null`; live `erase` returns `{}` while still `archived`; late `failed` restores `status: "idle"` and suspended roles.
- **M2-5:** Overlapping live deletes (`archive` + `erase`) isolate by emitted request.
- **M2-6:** Live `erase` when `ended` precedes `host_result: ok` returns `{}` without triggering the adoption vanish fallback.

## 5. Verification results (Mac `heavy`, offline)

### 5.1 Spock model checks (`specs/role-host-wait.spock`)

- Spec SHA-256: `a81f5c329f43df741b53d8f86eafcfe13a238c4e34c89933670b4df7acd182ee`
- **Shared Spock pin fallback disclosure:** `3755fb792ef05c6e81129f356942cb8c9998a13f` is **not cached** in `/Users/vera/.cache/spock` or `/Users/vera/.cache/axo/spock`, and no Spock build or network download was performed. All 61 models (4 safe models checked in full: `delete_wait` 1,700 / depth 9, `delete_wait_readme_timeout` 1,700 / depth 9, `replay_wait` 89 / depth 6, `configure_wait` 86 / depth 7; 24 witnesses; 33 negative controls; 0 unchecked obligations; 0 differences between binaries) were checked on both cached binaries and validated with [`tools/spock/check-spock-reports.mjs`](../../tools/spock/check-spock-reports.mjs):

| Binary | Version | Binary SHA-256 | Flags | Result | JSONL Log SHA-256 |
|---|---|---|---|---|---|
| `/Users/vera/.cache/spock/spock-6a1d5781` (cached 0.21.0 fallback) | `spock 0.21.0` | `a2b1e93a3b074e8b4e885a34e170de6c32fd5d609bc84b559b2e62d5723c8a45` | `check --no-cache --exact --json specs/role-host-wait.spock` | 61/61 passed (4 safe, 57 expected counterexamples) | `6244d03e8e68873d8d194f9bb0036dbb22e7a3feedf5927f60cf3eb02c1c5dfe` |
| `/Users/vera/.cache/axo/spock/v0.18.0/darwin-arm64/spock` (repo-pinned) | `spock 0.18.0` | `7aaa4dc04544bcb17d54abf99d56afa216df696837de91ac653f748840ef9b13` | `check --no-cache --json specs/role-host-wait.spock` | 61/61 passed (4 safe, 57 expected counterexamples) | `f1d7bd9c24a15410101688a588e5847a25392a0f5758a6914512ba7945832182` |

### 5.2 Real Miniflare drives (`packages/ono-worker/drive/role-host-wait.mjs`)

Executed via `heavy run --memory 4 --cores 4 -- node tools/spock/check.mjs --drives-only specs/role-host-wait.spock` (repo-pinned `spock 0.18.0`, real `workerd` + SQLite DO storage, deterministic `HOST_WAIT_MS` timer hooks, FIFO host-WS `ask_unresolved` sync barrier, partial-boot cleanup guard):

- **Result:** **28 passed, 0 failed** (173.47 s)
  - Sound strict-coverage drives (`expect = ok`):
    - `delete_wait_drive` (`delete_wait_readme_timeout`, 24 runs, `actions 5/5`, `fields 10/10`)
    - `replay_wait_drive` (`replay_wait`, 24 runs, `actions 6/6`, `fields 14/14`, cycling `Adopt`/`WakeNew`/`WakeTab`/`Create`)
    - `configure_wait_drive` (`configure_wait`, 16 runs, `actions 3/3`, `fields 5/5`, cycling `Tab1`/`Tab2`)
  - Paired source-mutant drives (`expect = diverges`): **25/25 diverged as expected** (10 delete mutants including `shipped_find_last`, `shipped_ended_archive_waits`, `shipped_ended_erase_waits`, `readme_delete_timeout_as_failure`, `delete_checks_worker_not_tab`, `delete_checks_presence_before_result`; 9 replay mutants including `replay_effects_only`, `adopt_replay_effects_only`, `wake_replay_effects_only`, `create_replay_effects_only`, `replay_checks_worker_not_tab`, `replay_ignores_vanish`, `replay_timeout_as_failure`; 6 configure mutants including `configure_waits_for_first`, `configure_checks_worker_not_tab`, `configure_timeout_as_failure`).

### 5.3 Focused regression tests, discovery, and typecheck

- **Red-on-base confirmation** (`packages/ono-worker/test/host-wait.test.mjs` against unmodified `otp.ts` at `51e80137`): **4 pass, 2 fail** — both ended-delete tests (`ended agents_delete (archive)...` and `ended agents_delete (erase)...`) failed because ended deletes waited on the earlier live delete.
- **Green after `otp.ts` fix:**
  - `packages/ono-worker/test/host-wait.test.mjs`: **6/6 pass** (3.84 s)
  - `packages/ono-worker/test/adoption.test.mjs`: **10/10 pass**
  - `packages/ono-worker/test/tabs.test.mjs`: **24/24 pass** (including multi-tab `agents_wake` replay `ok` & `failed`)
  - `packages/ono-worker/test/role-changes.test.mjs`: **14/14 pass**
  - `packages/ono-worker/test/hosts.test.mjs`: **30/31 pass** (1 pre-existing failure at `hosts.test.mjs:85` — `pendingHostCommands.length` `2 !== 1` — introduced by `f5a56803` `role-deletes` retaining confirmed deletes while an unconfirmed delete remains; unrelated to `otp.ts` and left untouched outside M2 scope)
- **Discovery:** `node tools/spock/discover.mjs` exited 0 (lists `specs/role-host-wait.spock` in both `drives` `rest` and `specs` `rest-2`); `node --test tools/spock/discover.test.mjs`: **3/3 pass**.
- **Typecheck:** `pnpm run typecheck` (`tsc --noEmit`): **exit 0**.

## 6. Remaining verification gaps

1. **Shared Spock pin `3755fb792ef05c6e81129f356942cb8c9998a13f` not cached locally:** Checked on cached `spock-6a1d5781` (`0.21.0 --exact`) and repo-pinned `v0.18.0`; re-run on `3755fb79` once cached in the shared environment.
2. **Pre-existing `packages/ono-worker/test/hosts.test.mjs:85` failure (`2 !== 1`):** Stale assertion from before `f5a56803` (`role-deletes`, which retains confirmed deletes in `pendingHostCommands` until all unanswered deletes settle). Out of M2 scope (`otp.ts` does not mutate `pendingHostCommands`); left for `role-deletes` / integration cleanup.
3. **Full `packages/ono-worker` test suite (`local.test.mjs`, etc.) & other lanes (`role-worker-drive`, `role-change-worker.spock`):** Outside M2 scope; untouched to preserve lane ownership.
