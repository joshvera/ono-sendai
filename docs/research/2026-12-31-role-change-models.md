# The models of a role change

How a role change gets from an agent's tab to the account, as three models, and how the code will be held to them. They replace the models of `9b43647e`. **Nothing here is built.** The code is as it was at `1a55ec90`, and four models show where it has to change.

- Date: 2026-12-31
- The rule: [RFD 0018 §4](../rfds/RFD0018-who-holds-a-role.md), option C, and `Guarded` in [`specs/custom-worker-roles.spock`](../../specs/custom-worker-roles.spock)
- [`specs/role-change-otp.spock`](../../specs/role-change-otp.spock): overlapping deletes, and who may change a role by which command. `ono-otp`
- [`specs/role-change-worker.spock`](../../specs/role-change-worker.spock): who speaks over `/mcp` and over an onod's connection, and what is answered. `ono-worker`
- [`specs/role-change-protocol.spock`](../../specs/role-change-protocol.spock): what a caller of `change_role` may conclude from its answer. `ono mcp handoff` and `onod`

## How they judge

No broken branch sets a flag about itself. A verdict comes from two things that no fault can reach:

- **The states before and after**, and who really spoke. That is worked out from the request and the state, apart from what the code believes.
- **What really happened**, kept beside what was stored or said: which deletes the host has answered, and whether the worker acted on a message.

The rule is checked both ways. Nobody changes a role without a say in it, and nobody who has a say is refused. A refusal is right only if the same command by the viewer would have touched a role in which the speaker has no say. The models of `9b43647e` lacked the second half, so they passed while they refused what the rule allows.

## What the shipped code does

Probed at `1a55ec90` with the real `ono-otp`, and the real worker in Miniflare.

| Asked | Answer |
|---|---|
| The holder of a custom role clears it, moves itself out, creates a project with itself and a bystander, or deletes itself | Done, each of them |
| The holder moves itself and the orchestrator | Refused as a whole. Nobody moves |
| The orchestrator gives a role to an agent of another project | `not_a_member`. For the orchestrator's role, `session_in_other_project` |
| Anybody deletes the orchestrator, also it itself | `orchestrator_protected`. Once it has handed over it is like any other |
| A tab of another host, or an older tab | "This is not a current tab of this project on this host." The connection stays |
| A tool that is not on the list | The connection is closed with 4400, without an answer |
| A delete | Answered only once the host has answered. Its roles are suspended from the start |
| `projects_create` without `sessions`, from a tab | Done. It touches nobody |
| A late failure of one delete, after another was confirmed and the session has ended | **The session is no longer archived.** The same after an archive by hand |
| An archive by hand of an ended session, while an earlier delete has no answer | **It waits for that one, and reports its failure as its own** |

The last one is new. `#hostAnswer` takes the last unanswered delete of that session for its own.

Whether the ended session is archived decides where it is listed. Its last roles stay either way, and `ono restart` gives them back in both cases.

## What has to change in the code

Each is a model that fails today.

| Model | Change |
|---|---|
| `shipped` in `role-change-otp` | A confirmed archive is kept until every other delete of that session has its answer. See below |
| `archive_waits_for_another` in `role-change-worker` | `agents_delete` waits only for a command that this very call has sent, and that is in the effects of its step |
| `tab_before_hello` in `role-change-protocol` | `Request::ChangeRole` waits for the tab, then for hello, and only then asks `reader()`. All of it shares one 10 s budget (`WORKER_ANSWERS`, strictly below the worker's 30 s `HOST_WAIT_MS` delete timeout — not `adapter_limits().with_ono` = 50 s). **Implemented in `crates/onod/src/daemon.rs`.** |
| `poses_for_nobody` in `role-change-protocol` | `ask_worker` checks `gone(stream)` and `!has_time()` **under the engine lock** inside `change(shared, \|engine\| ...)` right before `engine.pose(question)`, also when hello was there already. Eliminates the lock-wait race window. **Implemented in `crates/onod/src/daemon.rs`.** |

For the last two, main's `daemon/inbox.rs::ready()` gives the structure (`wait_for_tab`, then `wait_for_hello` + `gone` with `worker_clock`), while `Request::ChangeRole` keeps the 10 s `WORKER_ANSWERS` budget (not `with_ono` = 50 s) so the post-pose wait stays strictly below `otp.ts`'s `HOST_WAIT_MS` (30 s).

### A certain archive stays

`pendingHostCommands` has `confirmed` for each command already. That is enough, and **nothing new is stored**:

1. A delete that the host confirmed stays there as confirmed, also after the end, as long as another delete of that session is unanswered.
2. An archive by hand of an ended session is done at once. If a delete is unanswered and none is confirmed, it is kept as one more confirmed delete. No host ever gets it, since only unconfirmed ones are sent again.
3. A failure takes its own entry away. The session is archived no longer only if no delete is left at all. That holds for a live session, which then has its roles again, and for one that has ended.
4. Once the session has ended and nothing is unanswered, the confirmed ones go as well.
5. A confirmed erase erases, now or at the end, whatever else is open. Later answers change nothing.

**Going back to an older release is safe**, and was probed with a state that the design had stored. The code at `1a55ec90` keeps the session archived. Main at `61bc00b6` takes it back on a late failure, as it does today. Neither sends the confirmed one again. One entry can be left over in both, and nothing acts on it.

A prototype in a scratch copy passes the existing tests that it touches, and follows the model (see "What was checked"). It is no part of this branch.

## What was decided

1. **A role change in the worker is one step.** In the review, nothing came between the check of the caller and the transition in 150 of 150 tries, and with an added wait of 2 ms something did in all 150. So `worker` is one step. `yields` is a worker with a wait added there. It shows that the second look is right, and that a handover by the viewer in that time counts. **Its drives, the sound one as well, run on a worker with that wait**, and say nothing of the shipped one beyond the code that both run.
2. **"In no project" between hello and `assign` is accepted.** `hello` says that an agent which a person started is adopted, and not in which project. `assign` follows, for each live session. A call in between is refused with "in no project" (`can_be_refused_before_assign`). Nothing was sent, so trying again is safe, and reads and the inbox do the same. **So the race at the start is narrower, and not closed.** onod could tell "no assignment yet" from "no project" and wait. That would be a change for all three.
3. **Hello is waited for 2 s.** A worker that says nothing for so long, or says something else first, counts as an old one. Then an agent that a person started is refused as not adopted.
4. **A lost connection is always "unknown"**, also for a question that was still in the queue and never went out. onod could tell. It does not, and that is the safe side (`can_be_unsure_though_not_sent`).
5. **"Unknown outcome" from the worker stays unknown.** It comes as an `error`, but it is no refusal.
6. **An agent that is in no project may be taken in from a tab.** The orchestrator can hand over to one, and `here()` only looks at the project that the command names. An agent of another project is refused.

## What became of the findings

| Finding | Now |
|---|---|
| High 1: the authority models refuse what the rule allows | `nobody_is_overruled` in both. Controls `holder_cannot_leave` (the old rule), `ended_archive_needs_say`. Witnesses `holder_can_resign`, `…_move_itself`, `…_create_with_itself`, `…_delete_itself`. The batch with the orchestrator is refused as a whole: `partial_batch` |
| High 2: accepted steps do nothing | Moves, new projects, deletes, ends and failures change the state, targets are checked, and the last answer is part of the state. A tool that is not listed ends the connection: `unlisted_parses`, `unlisted_tool` |
| High 3: "uncertain" is not told from "nothing happened" | `refused_means_nothing_happened` and `done_means_applied`. Steps of their own for a client that leaves before, in and after the queue, for the time limit, and for an answer without `error`. Controls `lost_is_refusal`, `timeout_is_refusal`, `hangup_is_refusal`, `unknown_is_refusal`, `missing_error_is_refusal`, `missing_error_is_done` |
| Medium 1: hello and `assign` are one | Two steps, with `pending`, an agent that is not listed, a worker that says something else first, the 2 s, and the wait for the tab. Decision 2 |
| Medium 2: two phases that the worker does not have | Decision 1. Controls `no_second_look`, `replaced_socket_writes`, `here_on_arrival`, `authority_on_arrival`, and the witness `can_change_hands_in_flight` |
| Medium 3: the archive lacks its other half | `failure_restores`, for a live and an ended session, with `never_restores` and `never_restores_ended`. What is stored is above. Pending erases and answers after the erase are steps |
| Medium 4: mutants that report themselves | See "How they judge". The launch arguments of Codex and the hook `vouch` are out of the model |
| Low 1: coverage that was only claimed | `anybody_can_retry_an_adoption` has its step. The two controls in `custom-worker-roles.spock` are still to be written, see the plan. `command.name === change.name` has no control: the parser gives one name, and the tool table runs that one. It is a second lock |
| Low 2: main has moved on | See "Against main" |

From the review of the rule: the missing models are these, and the drives are planned below. The order of `reader()` and hello, and the look at the client, are `tab_before_hello` and `poses_for_nobody`. The late second failure is `shipped`.

## The drives that are planned

None exists. Every mutant changes one expression of the source, and each of those occurs exactly once at `1a55ec90`. Main's text differs in some, so that has to be checked again after the rebase.

| Drive | What is real | What the driver plays | Mutants |
|---|---|---|---|
| `packages/ono-otp/drive/role-deletes.mjs`, model `deletes` | `transition`, through `world.ts` | The host's answers, also twice and after the erase | Of `host.ts` and `agents.ts`, one for each control of part 1. **The code before the change has to fail as `shipped`** |
| `packages/ono-otp/drive/role-account.mjs`, model `account` | `transition` with a real `caller`, two hosts, a resumed tab | The tabs and the host | Of `role-changes.ts`: who holds (`suspended_has_say`, `restoring_has_say`), `to === null` (`holder_can_transfer`, `holder_cannot_leave`), `workerOf` (`old_tab_speaks`), the host (`other_host_speaks`), `...last` (`last_is_unprotected`). Of `projects.ts`: `refile`, and the check of a dropped role. Of `adoption.ts` and `agents.ts`: the check of an adoption, of its retry and of an erase |
| `packages/ono-worker/drive/role-changes.mjs`, models `worker`, `move_destinations`, `yields` | The Worker in Miniflare, as `test/support/worker.mjs` bundles it, with composable `patching()` in `breaking.mjs` | Two onods, the viewer and a token | Of `access.ts` and `account.ts`: the caller of `/mcp`, `#workerOn`, `ended`, the project in `current()`, the five answers of `here()` (including `skips_here_destination` and `only_null_move`), the caller that is passed on. Of `protocol.ts`: the list of tools. Of `otp.ts`: the answers to a delete (`delete_answers_early`, `failure_is_success`; `archive_waits_for_another` pending M2) |
| The same with deterministic pause gate (`role-changes-entry.mjs`), model `yields` | The same Worker with a deterministic pause gate between arrival `current()` and `callTool()` (no arbitrary sleeps) | Also a handover, a resumed tab, an ended tab and a new connection (`4409`) meanwhile | `current()`, `retired`, `here()`, `skips_here_destination` and the caller, each taken before the wait |
| `crates/onod/drive/role-change.spock` + `crates/onod/examples/role_change.rs` (**implemented**) | The daemon, over its IPC socket, with `RexServer`, fake WebSocket worker, and paused `WorkerClock` | The worker's end of the WebSocket, the tab in Rex, the client, and `WorkerClock` | All 15 `onod` mutants in `crates/onod/drive/mutant.mjs`: `tab_before_hello`, `skips_tab_wait`, `poses_for_nobody`, `missing_error_is_done`, `missing_error_is_refusal`, `lost_is_refusal`, `timeout_is_refusal`, `replays`, `sends_twice`, `forgets_nothing`, `keeps_features`, `inbox_is_enough`, `needs_inbox`, `asks_for_strangers`, `reuses_request` |
| `crates/ono/drive/role-change-mcp.spock` + `crates/ono/drive/role-change-mcp.mjs` (**implemented**) | `ono mcp handoff` over stdio. Base: main's `record-mcp.mjs` | onod's socket | All 4 `ono` mutants in `crates/onod/drive/mutant.mjs`: `cancel_stays_open`, `unknown_is_refusal` (`crates/ono/src/mcp_server.rs` `if changing \|\| writing`), `hangup_is_refusal`, `retries_after_hangup` |

- The models that are driven set `KEEPS_ANSWERS`.
- In each, the driver works out the verdict itself from what it reads before and after, and who it let speak. It never copies the model's.
- `onod` closes a tab and the session ends in two messages. `worker` and `account` have one step for both, and the driver sends both. Their order is in `deletes`.
- Cases that a walk seldom reaches get a model of their own: a confirmed delete, then the end, then a failure; and an answer to an earlier call while the next one waits.

**Ordinary tests**, since a model adds nothing: an answer without `error` does not parse and one with `null` does; the schema of `change_role` refuses other fields and tools without a connection to onod; a role change needs neither the inbox nor a store; Codex gets `ono mcp handoff` also if its report tool is not ready; `vouch` leaves `change_role` out. The last two have source mutants on main already (`codex_handoff_launch`, `no_claude_vouch`).

**Still to be written in `custom-worker-roles.spock`**: real controls `holder_can_transfer` and `anybody_can_drop_a_role` for the drive `from_above`, with their entries in `mutations.mjs`. Here they are in `account`.

## Against main

Compared with `61bc00b6`. Nothing was rebased.

- Five files conflict: `ono-harnesses/src/lib.rs`, `ono-harnesses/src/report.rs`, `ono/src/mcp_server.rs`, `onod/src/engine/deciding.rs` and `onod/src/ipc.rs`. All three specs and this note are new there.
- Keep main's launch of Codex and its `vouch`, which leaves `change_role` out already.
- Take the wait structure and `worker_clock` from main's `ready()`, while keeping `WORKER_ANSWERS` (10 s) as the single total budget for `Request::ChangeRole` (rather than `adapter_limits().with_ono` = 50 s) so the post-pose reply wait stays strictly below `otp.ts`'s `HOST_WAIT_MS` (30 s). Check `gone(stream)` and `!has_time()` inside `ask_worker`'s `change(shared, |engine| ...)` engine-lock critical section right before `engine.pose(question)`.
- `hello` has one feature more there, `records`. It is independent of `role_changes` in both directions, as the inbox is here (`inbox_is_enough`, `needs_inbox`).
- Main forgets every confirmed archive, and its first failure restores. So the whole of part 1 is a change there.
- `tools/spock/discover.mjs` on main throws for a spec that has neither a `test` nor an entry in `designOnly`. At the rebase, each of the three needs one, until its drive is there.

## What was checked

Spock 0.21.0, built from `74bd177d1e5e6f3e5429b30f288bd98eb78ea900`, and the repo's v0.18.0. Both give the same verdict for every model, with the cache off and no limit reached.

| Spec | Models | Hold | Fail as expected | Largest |
|---|---|---|---|---|
| `role-change-otp` | 44 | 4 | 40 | `account`, 235,930 states, depth 15, 1 min |
| `role-change-worker` | 33 | 4 | 29 | `worker`, 299,536 states, depth 20, 1 to 4 min |
| `role-change-protocol` | 27 | 3 | 24 | `call`, 6,740 states, depth 20 |

- "Fail as expected" are the witnesses that something can happen, and the negative controls. Each fails on the property that it names.
- `account`, `worker` and `yields` do not keep the last answer in the state (`KEEPS_ANSWERS`), nor does the worker keep renames. Both are judged in the step, and nothing reads them later. No bound was made smaller. **A drive has to keep them.**
- 33 more single changes to the intact models, none of them a named fault, were tried by hand: 32 are caught. The one that was not (removing `queued: false` from `let down = ...` in `Daemon::hangs_up`) is a no-op mutation for `FAULT == Sound`, because `down.told(Unsure)` (`specs/role-change-protocol.spock:138`) immediately resets `queued: self.call.queued && FAULT == ForgetsNothing` (`false`). Moreover, `hangs_up()` does not prevent subsequent `connects()` steps, so a real fault that keeps `queued: true` past `hangs_up()` (`told()` / `ForgetsNothing`) allows `connects()` -> `is_sent()` after `phase == Ended` and is caught by `nothing_is_sent_after_the_end`. There is no invariant gap.
- The prototype of part 1 followed the model `deletes` in 150 random runs of 14 steps, and the code at `1a55ec90` diverged from it. That was a scratch driver, and is no drive of this repo.
- **Not checked:** the code of the other three changes, which does not exist yet, and every drive in the table above.

## What the models leave out

- Everything beyond their bounds: three deletes of one session, five agents (four in the worker) and two roles, one new project, one call at a time and one earlier answer.
- `role-change-worker` has no second delete of a session that is being closed. That is part 1 of `role-change-otp`.
- Between onod's last look at the client and the question in the queue there is no step. A client that leaves in those microseconds counts as one that left later: its change can still be made, and it hears nothing.
- A message that a replaced connection still had under way is ignored before it is parsed (`account.ts`). That was read, and not probed. `replaced_socket_writes` has the later case, in which the message was taken before.
- A subagent or a shell in the tab speaks as its tab, as the RFD says.
- Progress. That each call ends rests on its limits of time, which are steps here and no promise.
- The three are apart. What holds between them is the caller `{ host, tab }` and the three kinds of answer.
