# RFD 0021: Roles that all projects share

- Status: Draft. Revised after the second model review. Independent review pending.
- Date: 2026-12-31
- Builds on [RFD 0018](RFD0018-who-holds-a-role.md) (roles) and [RFD 0020](RFD0020-leads-and-spawned-roles.md) (leads, spawned roles, the team file)

## Summary

Two things that an agent is told have nothing to do with each other:

- **What a role is.** `research` is the same job everywhere. It belongs to the account.
- **What a project is.** Its instructions and its memory. They belong to the project.

A project member receives the project instructions followed by the texts of its roles. Each has its own allowance. Editing one part leaves the other alone.

Today a role's text is stored in each project, so whoever improves `research` has to copy it from project to project, and the copies drift apart.

For example, two projects, Atlas and Harbor, use the same account roles. `eng` says to run the affected tests and `research` says to cite primary sources. Atlas asks its members to use the simulator. Harbor asks them to use a test device. An Atlas member holding both roles gets the simulator instruction, then `eng` and `research` in name order. A Harbor member holding `eng` gets the device instruction and the same `eng` text. Updating `eng` changes both assignments. Editing Atlas leaves Harbor alone.

Each project can have its own single holder of the `research` inbox. Two more Atlas members can work as `research` without receiving its mail. Neither becomes a Harbor member. Assigning work never grants project membership. Under section 4 a projectless request for that role fails without changing the session.

## 1. Today

| What | Where |
|---|---|
| A custom role's text | `Project.workerRoles[name]`, whole, for each project |
| Who holds it | `Project.roleBindings[name]` |
| Whether a role exists | Whether the project has a text for it (`isDefined`) |
| The limit | The project's name and texts and the role's text have 8,000 characters together, as JSON. So a longer project text can make a role impossible, and the other way round |

The limit comes from Claude Code, which takes at most 10,000 characters of context from a hook. That both share it is `ono`'s own choice.

## 2. What is stored

```ts
type State = {
  // ... as today
  roles?: ReadonlyMap<string, { text: string }>;        // by name, for the account
};
```

- `Project.roleBindings` stays: a project says who holds a role there. That is no text.
- **Every role of the account can be given to somebody in every project**, without setting it up there.
- **There is no role text in a project**, and no addition to one. What is special about a project is in its instructions, which all its agents read. Another job is another role, with a name of its own.
- The names follow the rules of today. `orchestrator` and `worker` are none: their texts are about the project and stay there.

## 3. What an agent is told

`instructionsFor` starts with the project name and shared instructions. Workers also get the worker instructions. The orchestrator gets the orchestrator instructions instead. A lead other than the orchestrator gets neither of those two additions. Then come the applicable role texts, each once, with a heading such as "For the research role only:". Taking or losing a lead changes the reader immediately.

Use the team list and capability negotiation of RFD 0020 §6. Even when an older `onod` needs the wire value `worker` for a named lead, keep the lead's text and list and omit the project's worker instructions. That host omits the lead contract and may add its usual reporting hint. Reserve the contract space even then. Select the wire value at delivery so that reconnecting to a different host does not change the stored assignment.

**Each part has an allowance of its own** (decided by the user on 2026-12-31).

| | At most | Checked when |
|---|---|---|
| The project's name and texts, for each kind of reader | 6,000 | A project's text or name is changed, or it comes back from the archive |
| All that one session is told because of its roles | 3,000 | A role's text is changed, or a role is given |

- Lengths are counted as today, as JSON. Claude Code takes at most 10,000 characters from a hook. Both parts and what `onod` puts around them (about 430) stay below that.
- **So a change of a role is refused only for roles, and a change of a project only for that project.**
- No role's text is longer than 3,000, so one role alone always fits a session that leads nobody.
- **`onod` adds a contract of about 1,300 for the orchestrator, and for each lead (RFD 0020).** It counts toward the 3,000 of whoever is told it, and so does a lead's list of the team. So an orchestrator has room for 1,600 of other roles. For a lead it is counted while nobody holds it too, or it could be stored and given to nobody. `ono-otp` counts 1,400 for the contract, and a test in `ono-harnesses` keeps it below that.
- The longest role text that is drafted today, but for the lead of engineering, has about 1,500.

A second hook for the roles was the first design. Two hooks run at the same time, in either order, and each would have to know what the other has said, also after a compaction, a restart of `onod` and the loss of the last role. The review of its model found four ways to get that wrong. Shorter limits need none of it.

## 4. Changing a role

| Call | Does |
|---|---|
| `roles_list` | Every role with its text, its digest, and who holds it in which project |
| `roles_set` | Creates or changes one, for all projects, in one step. An empty text is refused |
| `roles_remove` | Refuse while any team names the role or an open agent works as it. Also refuse for a holder or open task unless that project has its own surviving legacy definition. Check all projects, including archives. |
| `projects_role` | As today: gives a role to a session of the project, or takes it away |

- **`roles_remove` takes a digest too**, and forgets who held the role last, but not where an old text keeps the role. The first release allows it, since it stores nothing new. Without a digest, `roles_set` only creates.
- `roles_set` takes the digest of the text that it was made from. If somebody has changed the role since, it is refused. Agents read, change and write a text, so without this one of two changes would be lost unseen.
- Check the resulting allowance for each affected holder, including suspended holders, and each open worker. Name all violations. A last holder counts too, subject to the recovery rule in section 5. A session that ended and only worked as a role does not count.
- It tells everybody who works as the role as well, not only the holder.
- A task can be given to a role of a project only if somebody holds it there or was its last holder. Every role exists in every project now, so its name alone says nothing. Before the first role of the account, the rule of today holds.
- After it, everybody who holds the role in any project is told, as after `projects_update` today. The answer names them.
- `projects_get` goes on showing the text of the roles that are held there, but not as something to change.

**What must not be in a role's text**: anything about one project. It is told to agents of all projects, public ones too. ono cannot check that, so the descriptions of the tools say it.

**Who may.** Keep the existing caller checks for project bindings, including self-release. Authority over one project alone cannot authorize an account-wide definition change. Reserve account writes for the user or an orchestrator the user has explicitly authorized for that scope. Check authority against the state before the command.

### Many agents with one role

Each role has at most one inbox holder per project. That mixes two things (the user, 2026-12-31: "I'd expect any role we can spawn to be held by multiple tabs"):

- **The text** says how to do a job. Any number of agents can do the same one at once: five reviewers, three formalizers.
- **The address** is for what is sent to a role and not to an agent: its inbox, its timers, whoever takes over from it. That needs one holder, or the same message would be read twice or by the wrong one.

So:

- **`agents_create` takes `role`.** The agent works as that role: it is told the role's text, and each change of it. Any role of the account will do, in every project, for any number of agents. It needs no team and no lead.
- `agents_update` with `role` does the same for an agent that is open already, and with `null` ends it. `role` cannot be changed for a session that has ended, is being deleted or is parked, or in an archived project. `null` is allowed in the first release. So an agent in an archived project keeps the role from being removed, until it ends or the project is back. An agent works as one role at most, and that counts toward its 3,000.
- In a project whose team spawns the role (RFD 0020), it has no holder at all: `projects_role` and a task for it are refused there, since what is sent goes to the lead. What happens when a team begins to spawn a role that somebody holds is in RFD 0020, section 7.
- Resolve membership before applying the role. A create must supply or independently resolve an active project. An update requires an existing member of that project. Reject a projectless request without creating a membership, changing a binding or assigning an inbox. The role has to be the account's, not only an old text of the project (section 5).
- **It is not the holder.** It gets nothing that is sent to the role, and `projects_role` gives and takes the address as today. A project can have a holder of `formalizer` and three more agents that work as one.
- It keeps the role through a wake, a restart and a park, by its name. If the role is gone when it is woken, or has become a lead there, it works as nothing, and the answer says so. In an archived project nobody is woken.
- In a move to another project it keeps it too, since the role is the account's. That is refused if the role is a lead there, or if that project's team has a `max` for it and no room (RFD 0020). A move out of all projects ends it.
- A restart gives a session back its lead or the orchestrator's role first, then what it works as, then the other roles that it held, by name, as far as they fit. What does not fit is vacant, and the answer names it. **If somebody has woken the conversation already, the session keeps what it has by then**, also what it works as, and gets back only what fits beside that.
- **`ono restart` is for whoever holds a role** (RFD 0020, section 6). An agent that only works as one is not restarted by it, and `agents_wake` keeps what it works as. A restart may exceed a `max`. A fresh restore drops incompatible spawned work before giving a lead and reports the loss. An already awake spawned worker keeps the work and cannot take the lead.
- Its supervision is what the call says, as today.
- `agents_list`, `ono ls` and `roles_list` show who works as what.
- A deleting holder cannot be newly promoted. A lead (RFD 0020) is the exception: `role` with the name of a lead of this project is refused, since its text is about a position that one has. And a role becomes no lead while an open agent of the project works as it.
- Whoever holds a role and works as the same one is told its text once, and it counts once.
- An archived project takes nothing from it: it still works as the role, and that still counts.
- Stored as `Session.worksAs?: string`.

RFD 0020's spawned roles build on this. They add which lead such an agent belongs to, and a `max` for whoever wants one. That an agent works as a role is stored once, here.

## 5. From today's projects

ono does not guess which texts are the same role. So each project keeps its old texts where they are, in `workerRoles`, and **an old text in a project wins there** over the account's role of the same name, also for agents that only work as the role. Nobody is told anything new by the deploy.

**The first role of the account begins the new rules**, for all projects at once. Until then the limit is the 8,000 of today and `projects_update` writes old texts as today.

- That first `roles_set` is refused if any active project exceeds 6,000 for a reader, any active legacy role exceeds 3,000, or the roles of a holder or last holder together exceed 3,000 in an active project. The answer names each, with how much is too much. Every live assignment must fit from that moment. This one step looks at both, and after it neither can refuse the other. The new rules stay when the last role is removed again: no `roles` in the state means that they never began, and an empty map that they did.
- `projects_create` follows them too: the same limits, and no `workerRoles`.
- What runs at each load (`rolesPutRight`) takes no role away for a length from then on.
- Keep the predecessor and its link to a pending successor even if every role transferred and neither session has `worksAs`. On definitive failure to open, return only addresses the successor still holds as last-holder entries for the ended predecessor. Include independent grants during this attempt in the same project. Leave clears, transfers to other holders and open tasks intact. A real successor that ran and ended keeps its own history.
- Persist eligibility with the open attempt. A change of project at either end, including assigning a projectless successor as orchestrator, cancels handback for that attempt even if both sessions later converge. For example, after both move from Atlas to Harbor, a new Harbor grant becomes vacant on failure. Report that vacancy without making the Atlas predecessor its last holder. Keep the original restart note and its close project separate. RFD 0020 governs retry after a move back. An unknown open result authorizes neither a handback nor a second open.
- Name the projects and readers that would exceed either allowance before activation. The user chooses any text changes. Migration never truncates a text or unbinds a holder.
- With the setting on, `projects_update` can remove old texts. The only exception for editing one is recovery of an oversized archived project, below.

### Recovering an over-limit project

A failed open can leave an ended session as the last holder of roles totaling 5,000. The session receives no live assignment. Permit a change from 5,000 to 4,000 or an equal-size correction while that historical total exceeds 3,000. Reject an increase. Check every other affected reader independently. A restore gives back only what fits in the order in section 4 and names the remaining vacancies. Keep the persisted last holder for each omission so that a later repair can make it eligible. An over-limit historical total alone does not block unarchiving. A live or suspended reader must fit before it can receive the assignment.

At first activation every active project's current and suspended assignments must fit. Archived projects stay dormant until they pass their return checks. While archived, they still constrain account edits. Check their affected holders even though the inbox is suspended.

An authorized project editor can use `projects_update` to repair an archived project in stages. Check permission against the project before the edit. Keep the project archived during repair. Preserve bindings, work, tasks and queued mail. Continue to refuse assignments, unassignments, starts, wakes and restarts, including restoration onto an already awake successor.

- For project instructions that still exceed 6,000 after the edit, shorten only fields contributing to the excess. Check every reader. For example, reducing shared plus orchestrator instructions from 8,000 to 7,000 is progress. A change that also pushes the worker total over 6,000 fails atomically.
- For roles, shorten an existing offending legacy text or remove it. This permission cannot create legacy definitions. The explicit First-release writeback for a downgrade in section 6 is a separate operation. Reject removal if a holder, open task or team would lose its required definition. A team always needs its account definition.
- Compute the effective assignment after the whole edit, including shared texts exposed by any removals. Reject new or increased excess for any reader, even if another reader benefits. A changed current or suspended bundle that still exceeds its allowance must shrink. Apply the non-growing rule above to historical totals. For example, dropping a 4,000 local text to expose a 3,000 shared text beside a 1,400 contract leaves 4,400. Permit that reduction while archived. Reversing the relative lengths would increase excess and must fail.
- Check project texts, individual roles and every current and suspended assignment again on return. Report each remaining excess. A repair does not itself restore the project.

For example, an archived orchestrator with a 1,400 allowance reserved for its contract and a 2,000 legacy role needs to reduce the role to at most 1,600, including its heading and encoding. The user can fix the local text without changing the account definition, deleting the session or moving it. When several roles contribute, allow successive reductions while the project remains archived.

For example, Harbor may already have a local `research` text when the account creates `research`. Harbor readers continue to see only the local definition. Removing the local text switches them to the account definition in one step. Neither text is appended to the other. The inbox holder, pending mail and tasks keep their addresses. A failed switch changes nothing.

For each role, by hand: `roles_set` with the common text, put what is about a project into its instructions, then remove the old text in each project (`projects_update` with `workerRoles: { research: null }`). If the account has the role, that needs no vacancy: the holder stays and is told the account's text. Apply the effective limits and recovery rules above to holders, last holders and those working as the role. Refuse if the account lacks a role that the project's team names. `roles_list` names the projects that still have an old text. When none is left, the field and this section go away.

## 6. Two releases, and rollback

Decided by the user on 2026-12-31: what is new is first understood and only then used.

| Release | Does |
|---|---|
| First | Knows everything of this RFD that can be stored, and obeys it. The calls that would store it (`roles_set`, `role` in `agents_create` and `agents_update`) are refused by a setting |
| Second | Turns the setting on |

- **A rollback goes from the second to the first, and nobody notices** but whoever wants to change a role. No text, holder or worker of a role is lost, since both have the same rules.
- **It goes no further once the account has a role.** Older code takes a role away from its holder if the project has no text for it (`rolesPutRight` in `upgrade.ts`). To go there all the same: with the first release running, restore all missing local definitions required below. While the setting is off, `projects_update` can do that, within the limits of section 3. The older code does not know which agents work as a role without holding it, and forgets it when it wakes one.
  - Before that, each project is checked by the older code's own rule, 8,000 for everything together, since the new limits allow more. Whatever does not fit is shortened first. Check every project, including archived ones, for each current or suspended holder, last holder and role needed by an open inbox task. Restore a missing local definition for each such name, even when the inbox has no holder. Preserve existing local definitions. Block the downgrade while any required name is missing or the older limit fails. Remove teams first under RFD 0020 section 8.
  - In particular, after a task is offered to `research`, clearing both its holder and its last holder does not discharge the task. A downgrade still has to leave the project able to assign `research` and service that task.
  - **Only for First to Today**, settle every pending resume that could still run failed-open handback. Today compares current projects and cannot honor the cancellation in section 5. Keep First serving until a definitive host result is recorded. A timeout or disconnect leaves the attempt pending. Refusal leaves the command, address and origin-bound restart note intact. A verified successful open need not end before cutover.
  - Fence new admissions during the final inventory and cut over on that same state. If the snapshot changes, invalidate the receipt and check again. Keep the team, task, length and other restart compatibility checks. First understands cancellation, so Second can return to First while a resume is pending.
  - Before going forward again, each project is checked by the limits of section 3, since nothing has kept them meanwhile. A text that was written back wins in its project until it is removed.
- The runbook for a rollback says so, and its first command looks whether the account has roles.
- Whatever is added to the stored state later follows the same two steps.

This replaces copies of the account's texts in every project for older code, which had to fit an older limit, be told apart from what people wrote, and be put right afterwards. Most of what the review of the first model found was about them.

## 7. The model

- (a) What a session is told is its project's texts and the account's texts of the roles that it holds there, both of the present revision, or it is to be told so. Also when suspended, restarted, moved, or given the role at the same moment.
- (b) **Independence**, from the first role on: no change of a role changes or refuses anything of a project's texts, and no change of a project's texts changes or refuses anything of a role.
- (c) A change of a role reaches everybody who holds it in every project, in one step. Two changes from the same text: one is refused.
- (d) What anybody is told fits in the hook. That includes the contract and the list of a lead, and what each session is told after a move, a wake, a restart or a transfer. No call goes above an allowance.
- (e) No change of a text changes who holds a role, or who works as one.
- (f) The deploy tells nobody anything new. The first role of the account moves nobody and is refused if anything is too long. Removing an old text loses no holder, no waiting mail and no open task.
- (g) A rollback to the first release and back changes nothing for anybody.

- (h) Any number of agents work as one role. Each is told its present text, none of them gets what is sent to the role, and starting or ending one changes nothing for the holder or the others.

Each gets a control without its rule, and drives against the code. In the drives the shared text, the orchestrator's and the workers' are three texts of different lengths, since each reader has another sum.

### Implementation and replay

The model in [shared-roles.spock](../../specs/shared-roles.spock) checks the account and project boundaries. Its length units are approximate. The drives must use the actual serialized assignment, including headings, escaping, the team list and the contract. The role names in the Atlas and Harbor example correspond to `Critic` and `Research` in the two-project model.

Use the following order for implementation. Each step needs independent review and a Spock drive against the actual transition and persisted state before landing.

1. Teach `packages/ono-otp/src/contract.ts`, `upgrade.ts`, `assignment.ts` and `holders.ts` to read both formats with creation disabled. Round-trip absent and empty maps, existing bindings, suspended holders, task-only roles and last holders. Exercise both rollback paths in section 6. A mutant ignoring a task-only name must fail before any downgrade writes.
   - Roll back to First with a team intact. Before Today, require a fresh inventory showing no remaining team, even if all definitions and lengths fit. Drive `teams.ts` with an unattempted prompt for a vacant non-orchestrator lead. Removal must refuse atomically. Cancel the prompt or fill the vacancy, remove the team and check queued and retained mail, `inFlight` and `unresolved` attempts for orphaned lead targets or duplicate delivery. Recheck task-only names and the old 8,000 limit against that same state and start the old reader. A mutant skipping the team check must fail. The shared model checks the release gate. The team drive owns the prompt and removal transaction.
   - Persist a pending resume in Atlas. Move the predecessor to Harbor and back. Reload `pendingHostCommands` via `packages/ono-worker/src/store.ts`, return to First and refuse Today despite short local texts and no team. Compare the persisted command, cancellation, holder and restart note before and after refusal. Race a new open against inventory. Under First, settle failure and verify vacancy, then repeat with uninterrupted eligibility and verify handback. Also cover confirmed success. After the other gates pass, start Today and reconnect the host. No pending command or late result may reverse the settled outcome. A mutant omitting the pending-resume guard must fail.
2. Add account operations and the effective-text lookup in `transition.ts`, `queries.ts` and `projects.ts`. Use the caller checks in `role-changes.ts`. Replay two competing digests and a stale removal. Test unauthorized account writes and compare state after refusal. Drive Atlas and Harbor through a shared edit and a legacy replacement with queued mail and an open task. Mutate the lookup to append both definitions and the update to notify only one project.
3. In `agents.ts` and `roles.ts`, replay create, update, move, wake, restart and failed open. Use a projectless agent, two workers and one holder, and a different holder in the other project. Verify the actual mailbox reader, assignment revision and unchanged membership. Mutants giving a worker the address or losing the predecessor on a failed open must fail. Replay the archive repair and historical excess cases from section 5, including refusal of increases and reporting every omitted role.
   - Drive the authorized and denied `projects_update` paths with archived readers and real serialized lengths. Check partial instruction and role reductions, a longer fallback, combined removals, a task with no holder, and a team behind a legacy text. Compare persisted bindings, history, task and mailbox contents across refusal and reload. Confirm activation refuses a suspended excess in an active project. Keep the archive guards in force through the final repair and verify explicit return. Try to restore a historical bundle twice, with a repair between attempts. The second attempt must still see what the first omitted.
   - Drive `restart.ts` through the definitive result in `host.ts`. Reload persisted state between grant and failure. Check the predecessor, link, holders, last holders and tasks after an independent grant made after the open request, an explicit clear, a transfer to a third session, moves of either endpoint, projectless orchestration through `projects.ts` and both moves to Harbor. Reject a mutant comparing only current project IDs. In the RFD 0020 `onod` drive check durable note retention through failure and reconnection, no duplicate open while uncertain, retry on return and terminal cleanup after a verified open and genuine end. Exercise live Rex on macOS where required.
4. Test assignment limits immediately below, at and above each boundary. Deliver the hook in `ono-harnesses` for an ordinary worker, a named lead and the orchestrator. Give and remove the lead and reconnect both old and new `onod` versions. Check the actual encoded project (6,000), role (3,000) and hook (10,000) amounts including headings, JSON escaping, the list and the 1,400 contract reserve in the role allowance even for a vacant lead. A mutant giving the named lead worker instructions must fail on both wire versions. Keep new team creation off until section 8 holds.

## 8. The usual team, later

After RFD 0020, step 4. Who leads and which roles each lead can spawn, with their `max`, is not about a project either, so an account can have one usual team that a new project starts with. It holds names of roles and numbers, no texts. That gets its own section and model when it is built.

**Many agents with one role comes with the first step of this RFD**, not with steps 3 and 4 of RFD 0020.

Activate the account role limits before enabling team creation in RFD 0020 step 1. The compatibility release may read teams with creation disabled. Every team role, including a lead covered by an old project text, requires an account definition. Recheck on every team change. A project can keep a legacy text for that name during migration, but that text alone cannot qualify it for a team.

A lead holder cannot work as a spawned role. To exercise restart above a worker limit, let a plain `critic` inbox holder work as `research`. Another worker fills the last place while the holder is down. Restart can restore the holder above the limit. A new start remains blocked.

## Not in this RFD

- Holders for the whole account. A session belongs to one project, and so does its role there.
- Project instructions that several projects share. The global files of each harness have those today.
- Versions of a role's text.
