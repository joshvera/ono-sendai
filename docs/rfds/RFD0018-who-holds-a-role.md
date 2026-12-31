# RFD 0018: who holds a role

- Status: Draft, for review by a different model. Nothing is built
- Date: 2026-12-30
- Two parts that can be reviewed, built and landed apart:
  - **A1, sections 1 to 3: what "holds the role" means.** It needs to know nothing of who calls, and comes first
  - **A2, section 4: who may change a role.** Options for the user, nothing decided. It only refuses steps that A1 allows, and changes nothing in A1
- Model: the sections A1 (`role_holder`) and A2 (`who_may_change`) of [`specs/custom-worker-roles.spock`](../../specs/custom-worker-roles.spock). What is above them there is still the shipped code
- Checked against `main` at `c95ed6c`. "Tried" means a script that drove the real `ono-otp`, with `onod` and the clock made up

## Summary

Today the orchestrator's role becomes vacant when its session ends, and a custom role goes on naming the ended session. This gives both one meaning:

1. **One function in `ono-otp` says who holds a role**: a session, or nobody. Prompts to the role, what a session is told, hints, writes in the role's name and `projects_get` all ask it.
2. **A session holds a role only if** it was given the role, belongs to the project, has not ended and is not archived, and the project is not archived.
3. **Who had it last is stored apart**, for `ono restart` only. It is forgotten once anybody is given the role or it is taken away.

## 1. A1: what there is today

| Case (tried) | Orchestrator | Custom role |
|---|---|---|
| Its session ended | vacant | `projects_get` still names it |
| Its session is being deleted, and still runs | cannot happen, the deletion is refused | still named, without a host, and still told that it has the role |
| Its project is archived | still named, and still gets the role's mail | still named and told |
| A ends, B gets the role, A is restarted | A is reopened as a worker | the restart is refused, A stays closed |
| A ends, B gets the role and ends too, A is restarted | **A gets the role**, though B had it since | refused |

**Who reads `roleBindings`:**

| Reader | How | What a change does to it |
|---|---|---|
| `onod`, `ono-harnesses`, `ono` | Not at all. An assignment says only `orchestrator` or `worker`, and a custom role is part of its text | Nothing, also for an older one |
| The viewer | Not at all. `view.ts` takes the field out | Nothing, **if a new field is taken out as well**: the rest of a project is passed on as it is (tried) |
| MCP clients, through `projects_get`, `projects_list` and the answers to changes | `roleBindings[role]`, or no key | See below |
| `crates/ono-handoff` | The same, then `agents_get`, because an ended session can be named | Works unchanged: no key beside a known role already means vacant. `null` would be unreadable to it |
| The stored state | `Project.roleBindings` | An upgrade when it is read (section 3) |

So for clients **a vacant custom role has to stay an absent key, never `null`**. Two things change for them. An ended session is not named any more. And `expectedSession` with an ended session is refused, because the role is vacant: a client that hands over from an ended holder has to say `null`. The bare `{ id, sessionId }` without a host is gone.

`ono restart` itself only finds orchestrators: `onod` picks them by the assignment's role. `ono-otp` can restore a custom role, but nothing in `ono` asks it to yet.

## 2. A1: the rules

- **Lost**: the session ends, is moved out or erased, or somebody else is given the role. The role is vacant. Only an end leaves a last holder.
- **Suspended**: the session is being deleted, or the project is archived. Nobody holds the role, and the session is told so. If the deletion fails or the project comes back, and nobody else was given the role, it has it again. No role can be given in an archived project.
- **Restart** opens the conversation again in any case. The new session gets the role if the old one is still the last holder, the project is not archived and the new session has no other role. Otherwise it is a worker. Asked again later, it can still get it.
- **Forgotten**: the last holder, once anybody gets the role (also if they lose it again), `projects_role` says `session: null` (also of a vacant role), the role is deleted, or the session is moved out or erased.
- **Deleting a custom role** is refused while it is held or suspended. A last holder is no reason to refuse any more.

The model checks for both roles alike: a holder runs, in a project that does; everybody names the same one; each session is told what it has; at most one believes that it has a role; a restart gives back what was lost, takes nothing from a holder and makes nothing up. Three sessions, one project and two roles are checked in full (6,372 states, and 3,910 from a state that today's code has stored). Each rule has a control that breaks without it.

## 3. A1: what the code change will be

Not before this is reviewed, and after the branch that is changing `roles.ts` now.

1. `holderOf(state, project, role)` in `ono-otp`, for the orchestrator and custom roles. These ask it and stop reading the fields: `recipient` (`draft.ts`), `isOrchestrator`, `promote` and `end` (`roles.ts`), `customRoleOf` (`assignment.ts`), `orchestrate`, `assignRole`, `update` and `refile` (`projects.ts`), `checkRole` (`adoption.ts`), `restart.ts`, and `view.ts`.
2. `Project.lastHolders`, by role. `end` moves the role there. For a custom role that has to raise `revision` too, which it does not today.
3. `projects_get` and `projects_list` answer with the holders already worked out, because `wireProject` cannot see the whole state. `view.ts` takes `lastHolders` out.
4. Archiving a project and bringing it back, and deleting a session and failing to, tell its holders again. **The mail of the role waits while the project is archived.** Today the orchestrator goes on getting it. Bringing the project back has to send what waited.
5. `restart` follows section 2 for both roles. `restored` needs another sentence for "vacant, but somebody had it since".
6. `upgrade.ts` moves a stored custom role of an ended session to `lastHolders`. An orchestrator that ended before the upgrade has no last holder, so a restart that is under way during the deploy has to be finished by hand. If `ono-worker` is rolled back, the older one does not know `lastHolders` and keeps it as it was. It can be out of date after rolling forward again, so the upgrade drops an entry whose role has a holder, and the rollback note says to check the others.
7. The first model of the spec changes with it (`end`, `erase`, `wake`, `restart`), and `role_holder` gets a drive, with at least these mutants of the code: an ended session still holds a custom role, the last holder is taken for the current one, a restart takes the role from a new holder. `specs/handoff-recovery.spock` and its drive say that a custom role goes on naming an ended session, so they change too.

## 4. A2: who may change a role, for the user to decide

**Today anybody can.** A call to `/mcp` reaches the account as `{ account, role }`, with `mcp` for every agent and `viewer` for the person (`access.ts`). `account.ts` uses that role only for reading transcripts. No command gets it, and none hears of a session. So any agent can give itself any role, or take one from its holder.

### What a rule may go by

The caller is a verified fact, or it is not known. There are three kinds:

| Caller | Who verifies it | Today |
|---|---|---|
| The user | `ono-worker`, by the viewer's sign-in or token | Known at `/mcp`, but not passed on to the command. The viewer can hand over the orchestrator's role, and has nothing for custom roles |
| A session | `onod`, from the calling process (`ono mcp`), and `ono-worker`, which takes a host's word only for that host's own sessions | Not for role changes. The check itself accepts the main agent of a Codex in a tab with `--no-daemon` too ([probe](../research/2026-12-30-codex-caller.md)). It cannot tell a subagent of Claude Code from its main agent |
| **Only the account's token**, over the remote endpoint | nobody | Every agent's call |

A session that a call merely names is never believed. In the model that is a mutant, and it breaks B and C.

### The options

| | A. Anyone (today) | B. Vacancies | C. From above | D. Only the user |
|---|---|---|---|---|
| The orchestrator's role is given by | any agent | its holder or the user. **If vacant, any agent** | its holder or the user | the user |
| A custom role is given by | any agent | its holder, the orchestrator or the user. If vacant, any agent | the orchestrator or the user. Its holder can give it up | the user |
| An agent can give itself a role | yes | yes, a vacant one | no | no |
| An agent can take a role from its holder | yes | no | no | no |
| **A call with only the token** | may do anything | refused, or may only fill a vacancy | refused | refused |
| Goes on while the user is away | yes | yes | yes, until the orchestrator is gone. Then `ono restart` or the user | no. Each handover waits |
| Has to be built first | nothing | verified sessions | verified sessions | only the viewer's role passed on to commands, and a control for custom roles in the viewer |

- With **B**, whoever asks first becomes the orchestrator of a project without one, and can then hand out its custom roles.
- With **C**, one role is the weak point: whoever is the orchestrator decides about the rest. That is close to how projects work today.
- **D needs no verified session**, because no agent may do it, whichever it is. So it could come before the rest, also as a step on the way to C.
- `ono restart` is not affected. An administrator approves it, and it gives a role back only to its last holder.

### The remote endpoint

It is the way around B, C and D unless it follows the rule: any agent has the token, and could call it directly. The model shows that for each of them. "Refused" above means:

- `projects_orchestrate`, `projects_role` and an adoption with `orchestrator: true` are refused with only the token, and so are the side doors below. Everything else goes on as today, also moving or deleting a session that holds no role.
- **Every agent uses that endpoint today, orchestrators included.** So under C an orchestrator can hand over nothing until its tab has `ono mcp`, and that has to come first. An agent without `onod` on its machine can never do it.
- The viewer's calls come through the same endpoint and go on, as the user's. So no agent may be given a viewer's token.
- Under B, a call with only the token could still be let fill a vacancy. That takes nothing from anybody. Under C it would let an agent give itself a role.

### The side doors

These take a role away as well, so they follow the same rule: moving a holder out of the project, deleting it, archiving the project, and making the holder of a custom role the orchestrator. Without that, B, C and D are all broken in the model.

None of this stops a hostile process of the same user, or an agent that talks the orchestrator into a handover.
