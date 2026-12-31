# RFD 0018: who holds a role

- Status: Reviewed on 2026-12-31, apart from what the user decided on that day: option C in section 4, and that roles compose (section 2). Both were reviewed once, and changed after that: what a session is told now fits on every path (sections 2 and 3), and archiving the project follows the rule for the last holder (section 4). A1 and A2 are implemented. “Today” in each section describes the code before that part. A2 awaits independent review
- Date: 2026-12-30
- Two parts that can be reviewed, built and landed apart:
  - **A1, sections 1 to 3: what "holds the role" means.** It needs to know nothing of who calls, and comes first
  - **A2, section 4: who may change a role.** The user chose option C. It only refuses steps that A1 allows, and changes nothing in A1
- Model: the sections A1 (`role_holder`, and `role_texts` for the lengths) and A2 (`who_may_change`) of [`specs/custom-worker-roles.spock`](../../specs/custom-worker-roles.spock). What is above them there has the texts of two custom roles, and what `onod` is sent. The drive for C is `from_above_drive`
- Checked against `main` at `c95ed6c`, and again at `90e6899`. "Tried" means a script that drove the real `ono-otp`, with `onod` and the clock made up

## Summary

Today the orchestrator's role becomes vacant when its session ends, and a custom role goes on naming the ended session. This gives both one meaning:

1. **One function in `ono-otp` says who holds a role**: a session, or nobody. Prompts to the role, what a session is told, hints, writes in the role's name and `projects_get` all ask it. What clears a role, or refuses because somebody has it, goes by what is stored instead (section 3).
2. **A session holds a role only if** it was given the role, belongs to the project, has not ended and is not archived, and the project is not archived.
3. **Who had it last is stored apart**, for `ono restart` only. It is forgotten once anybody is given the role or it is taken away.
4. **Roles compose.** A session can have several roles of its project at once, the orchestrator's among them. Each role still has one holder at most. Today a session has one role.
5. **Only the orchestrator and the user change roles** (section 4).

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

- **Roles compose, and everything goes role by role.** To give, take away, lose, suspend or restart one role leaves the others of that session where they are. So whoever hands over the orchestrator's role keeps `eng`, if it had that, until that is given away too. Today `promote` takes the custom role away, and `assignRole` refuses the orchestrator and a session with another custom role. All three go.
- **A session is told of all its roles**: the shared text, then that for the orchestrator or for workers, then that of each custom role, by name in alphabetical order. The assignment goes on saying `orchestrator` or `worker`, so `onod` needs no change. The orchestrator is not told what is for workers.
- **What a session is told has to fit.** Today every role's text is checked alone, and that is not enough for two. All texts of a project together would be too strict, since most are never on one session. So:
  - To give a role is refused if the session's texts would not fit together any more, and the answer says so. That holds for `projects_orchestrate`, `projects_role` and an adoption with the role.
  - **To hand over the orchestrator's role is also refused if the former orchestrator could not be told any more.** It becomes a worker, so it is told the text for workers in place of its own, beside its custom roles, and that can be longer. The answer names the session and its custom roles: one of them has to go first, or a text has to become shorter. If the former one does not answer any more, to end its session does it too, since it is told nothing then.
  - To change a text, or the project's name, is refused if somebody who has several roles, also suspended ones, could not be told any more. The check of each role alone stays, so a session without a custom role can always be given the orchestrator's, and hand it over.
  - A restart gives back what fits beside what the new session has already, the orchestrator's role first, then the others by name. What does not fit stays with its last holder, and the answer names it.
  - To take a role away, to suspend it, or to move a session makes nothing longer that was not checked alone. A role that comes back after it was suspended was counted all the time.
  - An upgrade after a rollback has nobody to refuse. It keeps what fits, in the same order (section 3, point 6).
- **No tool hands over several roles in one step.** Two calls do, and each state in between is a valid one. The custom roles go first: after the orchestrator's role is given away, its former holder can give nothing any more, and the new one has to do the rest. In this order the length of the former one's texts is in nobody's way either.
- **Lost**: the session ends, is moved out or erased, or somebody else is given the role. The role is vacant. Only an end leaves a last holder. All of these also work on a role that is suspended.
- **Suspended**: the session is being deleted, or the project is archived. Nobody holds the role, and the session is told so. If the deletion fails or the project comes back, and nobody else was given the role, it has it again. No role can be given in an archived project. `projects_get` shows a suspended role as vacant, so whatever is refused because of it has to say why.
- **Restart** opens the conversation again in any case. The new session gets each role of which the old one is still the last holder, if the project is not archived and the texts fit. If it gets none, it is a worker. Asked again later, it can still get it. **If the new session's tab never opens**, that session is forgotten, and the old one is the last holder again of every role that the new one had. Otherwise one failed restart would lose them for good. With the code of today an orchestrator can be restored again after that.
- **Forgotten**: the last holder, once anybody gets the role (also if they lose it again), `projects_role` says `session: null` (also of a vacant role), the role is deleted, or the session is moved out or erased.
- **Deleting a custom role** is refused while it is held or suspended. A last holder is no reason to refuse any more.
- **Deleting the orchestrator's session** is refused, also in an archived project, as today.

The model checks for both roles alike: a holder runs, in a project that does; everybody names the same one; each session is told all that it has, and it fits; at most one believes that it has a role; to give one role moves no other; a restart gives back what was lost, takes nothing from a holder and makes nothing up; a removal lasts; and nobody stays stored who could not have the role again. Three sessions, one project and two roles, the orchestrator's and a custom one, are checked in full (12,672 states, 9,152 from a state that today's code has stored, and 9,152 from one that an older `ono-worker` has changed after a rollback). Each rule has a control that breaks without it.

The length has a model of its own, `role_texts`, with two custom roles, a real length for each text, and the same three sessions. It goes through every step above, and once back to today's code and forward again. Always: what everybody is told fits, or will once the role is not suspended any more; each role alone fits; nobody is stored who has ended or moved; and neither a restart nor the upgrade leaves out what would fit. Each of the checks has a control: the one of the new holder, of the former orchestrator, of a changed text, of a changed text while a role is suspended, of the restart, and of the upgrade. The lengths go from 0 to 2, with a limit of 2 (4,407,888 states, checked in full).

## 3. A1: what the code change will be

Not before this is reviewed, and after the branch that is changing `roles.ts` now.

1. `holderOf(state, project, role)` in `ono-otp`, for the orchestrator and custom roles. **A step that only asks who holds a role asks it. A step that clears a role, or refuses because somebody has it, reads the stored fields** (`orchestrator`, `roleBindings` and `lastHolders`). For a suspended role `holderOf` says nobody, and such a step would leave the session stored.

   | Asks `holderOf` | |
   |---|---|
   | `recipient` (`draft.ts`), and through it the mailbox, wakes, silence, stuck and waiting prompts | who gets the role's mail |
   | `prompt` (`agents.ts`) | whether a prompt to this session is the role's |
   | `update` (`projects.ts`), where it tells the members again | what each is told |
   | `assignmentFor`, `customRoleOf` (`assignment.ts`) | which roles. Today `customRoleOf` returns the first one that it finds. Both have to go by all of them |
   | `orchestrate`, `assignRole` (`projects.ts`), `checkRole` and `agrees` (`adoption.ts`) | whether somebody has it, and `expectedSession` |
   | `restartable`, `restored` (`restart.ts`) | where the role is |
   | `projects_get`, `projects_list`, `view.ts` | what is shown |

   | Goes by what is stored | If it asked `holderOf` |
   |---|---|
   | `end` (`roles.ts`) | a session that ends while it is deleted, or in an archived project, would stay stored and not become the last holder |
   | `refile` (`projects.ts`), for `projects_move` and `projects_create` with `sessions` | it would keep the role of the project that it left, and have it again when it comes back. It has to clear all custom roles, and today it clears the first one |
   | `assignRole` with `session: null` | the role would come back after it was taken away. It clears the last holder too, so a vacant role is no reason to return early |
   | `applyRolePatch` (`projects.ts`), when a role is deleted | a suspended role could be deleted |
   | `remove` (`agents.ts`), for an orchestrator | the orchestrator of an archived project could be deleted. `isOrchestrator` is asked here today, and by `end` and `refile`, so it cannot simply become `holderOf` |
   | `promote` (`roles.ts`), `assignRole` with a session, `restart` | they write the fields. `restart` goes by `lastHolders`, not by the role in the old session's assignment, which says `worker` if it ended while the role was suspended |
   | `erase` (`host.ts`) | it clears `roleBindings` today, and has to clear `lastHolders` too |
   | `neverThere` (`host.ts`), which is `end` and then `erase` | it has to give the last holder back (section 2) |

2. `Project.lastHolders`, by role. `end` moves the role there. For a custom role that has to raise `revision` too, which it does not today.
3. `projects_get` and `projects_list` answer with the holders already worked out, because `wireProject` cannot see the whole state. `view.ts` takes `lastHolders` out.
4. Archiving a project and bringing it back, and deleting a session and failing to, tell its holders again. **The mail of the role waits while the project is archived.** Today the orchestrator goes on getting it. Bringing the project back has to send what waited, except what is about the holder itself: with nobody to compare it to, that is stored while the project is archived, and `dropOwnMail` runs only in `promote` today. And `update` tells a session only if its name or text has changed. It has to compare the role too, or an orchestrator without a text of its own is never told that its role is suspended.
5. `restart` follows section 2, role by role. `RestartAnswer` says for each role whether the new session has it. `restored` needs another sentence for "vacant, but somebody had it since".
6. `upgrade.ts` moves a stored custom role of an ended session to `lastHolders`. An orchestrator that ended before the upgrade has no last holder, so a restart that is under way during the deploy has to be finished by hand. If `ono-worker` is rolled back, the older one does not know `lastHolders` and keeps it as it was. It can be out of date after rolling forward again. So the upgrade keeps an entry only if its session is still there, has ended and belongs to the project, the role is still defined, and nobody is stored for it. It cannot see that the role was taken away, or that somebody had it and lost it, in between: the rollback note says to check those. **An older one also tells an orchestrator nothing of its custom roles**, so the upgrade puts every assignment together anew and tells whoever has another one. Two more things can be left by an older one, and the upgrade puts them right first:
   - **A custom role that names a session of another project, or none.** It clears one custom role of a session that moves, and leaves a second one. The upgrade drops it.
   - **More roles than fit.** It checks each role alone when a text changes. And when it makes a worker with two custom roles the orchestrator, it takes only one of them away. The upgrade goes through what is stored, suspended or not: each session keeps the orchestrator's role, then the custom ones by name, each if it still fits. Any other is vacant, without a last holder, since its session has not ended. Its session is told so with the new assignment, `projects_get` shows the role as vacant, and the rollback note says to look for such roles and to give them anew.
7. The first model of the spec changes with it (`end`, `erase`, `wake`, `restart`), and `role_holder` gets a drive, with at least these mutants of the code: an ended session still holds a custom role, the last holder is taken for the current one, a restart takes the role from a new holder, one for each row of the second table above, and those for roles that compose: `promote` takes the custom role away, only one role is told, a restart gives back only one, the upgrade leaves a role with a session that has moved, and each of the checks of the length is left out: the new holder, the former orchestrator, a changed text, also for a suspended role, the restart and the upgrade. The shipped part of the spec says that a session has one custom role and an orchestrator none, so `ONE_ROLE_PER_WORKER` and `PROMOTE_VACATES_CUSTOM_ROLE` go there, with their controls. `specs/handoff-recovery.spock` and its drive say that a custom role goes on naming an ended session, so they change too.

### Versions and rollback

Only `ono-worker` is deployed, with `ono-otp` and `ono-mcp` in it. `onod`, `ono` and `ono-web` need nothing, before or after: an assignment is what it was, and `onod` ignores the new `roles` in the answer to a restart. So the rule that `ono-worker` goes first when something on the wire changes is kept by itself.

| | |
|---|---|
| Before the deploy | Let each `ono restart` finish. An orchestrator that has ended before the upgrade has no last holder, so its restart opens the conversation without the role. The answer says so, and `projects_orchestrate` gives it by hand |
| At the deploy | A custom role of an ended session is vacant, with that session as its last holder. Whoever has a suspended role is told that nobody has it now |
| MCP clients | An ended, archived or suspended holder is not named any more. `expectedSession` with an ended session is refused: for a vacant role it is `null` |
| `crates/ono-handoff` | Reads the answers of both. An older one still names a custom holder that has ended, so it goes on asking `agents_get` |
| Rollback | The older code reads all that is stored, and keeps `lastHolders` as it was. It tells an orchestrator nothing of its custom roles from the next change on, takes the first custom role from a session that becomes the orchestrator, and again prompts the orchestrator of an archived project. A role whose holder ended before the rollback stays vacant, and `ono restart` gives back only what the older code finds: the orchestrator's role, by what the session was told last |
| Forward again | The upgrade puts right what it can see (point 6). **By hand, for each project with custom roles:** |
| | 1. Was a role taken away while the older one ran, or given to somebody who has lost it since? Then `ono restart` of the last holder from before would give it back. `projects_role` with `session: null` forgets that one. For the orchestrator's role there is no such call: give it to somebody, or erase the ended session |
| | 2. Is a custom role vacant that somebody had? The upgrade drops what does not fit, and a role of a session that has moved. Shorten a text if need be, and give it anew with `projects_role` |
| | 3. Was a restart under way? Finish it by hand, as at the deploy |

The older one was tried with states from here: 9,384 random steps of the code of `0ba99f8` beside what the drive of `role_texts` takes for it, and 1,600 upgrades of what it had left. There was no difference.

### What the code does that is not said above

- **An attempt at a prompt to the orchestrator that is out when the project is archived stays with that session.** If it went back to the mailbox, it could be typed again into the same tab once the project is back.
- **Whoever is restarted gets nothing if its successor had the role and ended by itself.** The successor is the last holder then, and the one to restart.
- `restored` cannot tell "somebody had it since" from "it ended before the upgrade". Its sentence names both.
- The viewer shows an archived project without an orchestrator.

## 4. A2: who may change a role

**Decided by the user on 2026-12-31: C, the orchestrator**, and roles compose, so that `eng` can be the orchestrator. A, B and D stay below as what it was compared with.

**What C promises: no agent can give itself a role, except the orchestrator.** That one can have any custom role of its project, and so can a script or a subagent in its tab. No other agent can give itself any, and none can take the orchestrator's role. This is what the handoff records and the inbox rest on once their writes are turned on: whoever forges a write from a tab has the roles of that tab, and in the orchestrator's tab those of the whole project.

Roll out `ono mcp handoff` with `change_role` to orchestrator tabs before enabling this rule at the worker. Otherwise no orchestrator could hand over anything. A tab proves its identity again on each call. A role change needs no handoff store.

**Without a team file**, the orchestrator and a custom role can be given independently, even to the same session. [RFD 0020 §3](RFD0020-leads-and-spawned-roles.md#3-lead-and-orchestrator) changes this for teams. The named lead supplies the orchestrator through `holderOf`. Its compatibility copy confers no authority and has no separate last holder. A handover gives the lead, which cannot be cleared with `session: null`. Other leads gain no right to assign roles. Changing which lead is named will also need the role check.

**Today anybody can.** A call to `/mcp` reaches the account as `{ account, role }`, with `mcp` for every agent and `viewer` for the person (`access.ts`). `account.ts` uses that role only for reading transcripts. No command gets it, and none hears of a session. So any agent can give itself any role, or take one from its holder.

### What a rule may go by

The caller is a verified fact, or it is not known. There are three kinds:

| Caller | Who verifies it | Today |
|---|---|---|
| The user | `ono-worker`, by the viewer's sign-in or token | Known at `/mcp`, but not passed on to the command. The viewer can hand over the orchestrator's role, and has nothing for custom roles |
| A session | `onod`, from the calling process (`ono mcp`), and `ono-worker`, which takes a host's word only for that host's own sessions | Not for role changes. **It proves a tab, not who in it calls** ([probe](../research/2026-12-30-codex-caller.md)). The main agent of a Codex in a tab with `--no-daemon` passes it too, but `report::whose` still refuses Codex and Pi. A subagent passes as well, until what [RFD 0017](RFD0017-role-inbox.md), section 3, says about telling it apart is built. So can a command of the agent's own shell, and no rule on ancestry stops that. Codex's default sandbox does |
| **Only the account's token**, over the remote endpoint | nobody | Every agent's call |

A session that a call merely names is never believed. In the model that is a mutant, and it breaks B and C.

### The options

| | A. Anyone (today) | B. Vacancies | C. From above | D. Only the user |
|---|---|---|---|---|
| The orchestrator's role is given by | any agent | its holder or the user. **If vacant, any agent** | its holder or the user | the user |
| A custom role is given by | any agent | its holder, the orchestrator or the user. If vacant, any agent | the orchestrator or the user. Its holder can give it up | the user |
| An agent can give itself a role | yes | yes, a vacant one | only the orchestrator, a custom one | no |
| An agent can take a role from its holder | yes | no | no | no |
| An agent can take a suspended role | yes | no, only the orchestrator a custom one | no, only the orchestrator a custom one | no |
| An agent can make `ono restart` find the role gone for good | yes | **yes**, it fills or clears the vacancy | no, only the orchestrator for a custom one | no |
| **A call with only the token** | may do anything | refused, or may only fill a vacancy | refused | refused |
| Goes on while the user is away | yes | yes | yes, until the orchestrator is gone. Then `ono restart` or the user | no. Each handover waits |
| Has to be built first | nothing | verified sessions | verified sessions | only the viewer's role passed on to commands, and a control for custom roles in the viewer |

- With **B**, whoever asks first becomes the orchestrator of a project without one, and can then hand out its custom roles.
- With **C**, one role is the weak point: whoever is the orchestrator decides about the rest. That is close to how projects work today.
- With **B and C** the line runs between tabs. An agent cannot pass for the one of another tab, but a subagent of the orchestrator can act as the orchestrator until subagents are refused, and what its shell starts can after that too. The model takes a session as one caller.
- **D needs no verified session**, because no agent may do it, whichever it is. So it could come before the rest, also as a step on the way to C. Its price: an orchestrator can no longer archive its project, or delete or move a worker that has a custom role.
- **What is protected is what is stored**: who was given the role, also while it is suspended, and who had it last. `holderOf` says nobody for a suspended role. A rule that asked it would let anybody move the session of an archived project's orchestrator out, even with D.
- A suspended holder has no say, since it does not hold the role. In an archived project only the user can take a role away. An agent that is being deleted can still call until its tab is closed.
- `ono restart` asks for none of this. An administrator approves it, and it gives a role back only to its last holder. **With C and D no agent can take the role from its last holder**, apart from the orchestrator a custom one. With B a vacancy is anybody's, also in the seconds of a restart, as today.
- **An agent can still make a restart give nothing back for now**, also with C and D: it wakes the ended conversation first (`agents_wake`) and moves the new session out of the project or deletes it, or it makes a text longer. The last holder stays stored. So the restart is asked for again once that session has ended or the text is shorter, and its answer says what is in the way. That robs nobody, so there is no rule against it.

### The remote endpoint

It is the way around B, C and D unless it follows the rule: any agent has the token, and could call it directly. The model shows that for each of them. "Refused" above means:

- `projects_orchestrate`, `projects_role` and an adoption with `orchestrator: true` are refused with only the token, and so are the side doors below. Everything else goes on as today, also moving or deleting a session that has no role, and had none last.
- **The token outlives the session.** It is the account's, so a process that an ended agent has left running can still call with it. The model lets it.
- **Every agent uses that endpoint today, orchestrators included.** So under C an orchestrator can hand over nothing until its tab has `ono mcp`, and that has to come first. An agent without `onod` on its machine can never do it.
- The viewer's calls come through the same endpoint and go on, as the user's. So no agent may be given a viewer's token.
- Under B, a call with only the token could still be let fill a vacancy. That takes nothing from anybody. Under C it would let an agent give itself a role.

### The side doors

These take a role away as well, so they follow the same rule, each for a held and a suspended role:

- moving the session out of the project: `projects_move`, and **`projects_create` with `sessions`**, which moves them out of their old project. Both go through `refile`, so the check belongs there
- deleting it (`agents_delete`)
- archiving the project (`projects_update`). **This also counts who had a role last**: a restart gives nothing back in an archived project, so otherwise anybody could archive it between the end of the tab and the restart. The price: once the orchestrator's session has ended, only the user can archive the project until somebody has the role again.

To make the holder of a custom role the orchestrator was one too. It is none any more, since that takes no role away.

And these wipe who had it last, so with C and D they are refused to the same callers: moving out or erasing (`agents_delete` with `erase`) that ended session, deleting the vacant custom role (`projects_update`), and `projects_role` with `session: null`. Archiving the ended session wipes nothing and stays open.

Without that, B, C and D are all broken in the model.

### What this does not cover

- **What a role says.** Anybody with the token can still change `orchestratorInstructions`, `workerInstructions` and the texts of `workerRoles` with `projects_update`, and so tell a holder what to do. A2 is about who holds a role. Whether its text needs the same rule is a question of its own.
- Bringing an archived project back stays open to all. It gives roles only to those who had them.
- A hostile process of the same user, or an agent that talks the orchestrator into a handover.
