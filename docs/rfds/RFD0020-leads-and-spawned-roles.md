# RFD 0020: leads, spawned roles and the team file

- Status: Draft, for review. Nothing is modeled or built
- Date: 2026-12-31
- Changes [RFD 0018](RFD0018-who-holds-a-role.md): the orchestrator's role follows a lead (section 3)
- Builds on [RFD 0002](RFD0002-supervision-and-model-selection.md) (supervision), [RFD 0005](RFD0005-role-timer-and-silence.md) (timers), [RFD 0010](RFD0010-restart.md) (restart) and [RFD 0017](RFD0017-role-inbox.md) (a role's inbox)
- Checked against `main` at `892bf5c`

## Summary

Today a project has one role that others report to, the orchestrator's. So a second lasting agent, such as one for research, cannot have a team of its own that survives its tab.

1. **A lead is a fixed role with a team.** Reports, messages and timers of the team go to the role, so they follow it from one session to the next. A project can have several.
2. **The orchestrator is one of the leads.** It hears of what concerns the whole project, and of agents that belong to no lead.
3. **A spawned role is a template.** Any number of agents up to a maximum are started from it, and nobody holds it. Each belongs to one lead.
4. **An agent that a lead spawns reports directly to that lead. Any other reports directly to the orchestrator.**
5. **One file describes the team.** `ono team plan` shows what would change, and `ono team apply` changes it in one step, while the agents run.

### Decided by the user on 2026-12-31

- The duties of the orchestrator are split in two: lead, and orchestrator. The orchestrator is a lead as well.
- `eng` and `research` are fixed. The roles below them are spawned.
- Point 4 above.

The rest is proposed here. Section 9 lists what the user still has to decide.

## 1. What there is today

| Part | Today | Consequence |
|---|---|---|
| Whom an agent reports to | `Target` is `{ session }` or `{ orchestratorOf: project }` (`contract.ts`). Without a `supervisor`, `agents_create` takes the second | Only the orchestrator's reports follow a role |
| A supervisor that is a session | When it ends, its supervisions move to `{ orchestratorOf }` for good (`end` in `roles.ts`) | A team moves to the orchestrator when its lead is replaced |
| A prompt | To the orchestrator's session it is stored for the role, except with `delivery: "turn"`. To the holder of a custom role it is for that session alone (`prompt` in `agents.ts`) | A message to `research` does not reach the next holder |
| Timers | `{ orchestratorOf }` only | Only the orchestrator can remind itself |
| Custom roles | One holder at most, with a text (`workerRoles`, `roleBindings`) | Right for a lead. Two agents cannot be started from one role |
| Lasting custom roles | They are supervised by the orchestrator like any worker | Each finished turn of `research` can wake `eng` |
| Who calls | A call to `/mcp` has the account's token and no session (RFD 0018, section 4) | ono cannot see who starts an agent (section 4) |

## 2. The kinds of role

| | Fixed: a lead | Spawned |
|---|---|---|
| What it is | A position | A template |
| Agents | One holder at most | From none to `max` |
| Lifetime | Survives its tab. `ono restart` gives it back | An agent ends with its task |
| Who gives it work | The user, another lead, the role's inbox | The lead that it belongs to |
| Can be bound with `projects_role` | Yes | No |
| Can have an inbox | Yes | No. An offer goes to its lead |

- A lead is a custom role of today with a mark. Its text, holder, last holder and inbox stay what they are.
- Leads and spawned roles share one set of names in a project. So **a spawned role's name says which lead it belongs to**.
- A spawned role belongs to exactly one lead.
- A custom role that is neither stays possible, and works as today.
- What a spawned agent has learned ends with it. What has to last, such as a backlog or measurements to compare with, belongs in files or issues. The texts of the roles have to say where.

## 3. Lead and orchestrator

| Duty | Whose |
|---|---|
| Signals of its team: completed, blocked, failed, silent | Each lead's |
| Prompts and timers that wait for the next holder | Each lead's |
| Instructions for leading a team (section 6) | Each lead's |
| Its session cannot be deleted while it has the role | Each lead's |
| Signals of agents that belong to no lead | The orchestrator's |
| Prompts that are stuck or wait behind a long turn, for all agents of the project | The orchestrator's |
| A lead's role is vacant | The orchestrator's |
| Who may give and take roles (RFD 0018, A2, not built) | The orchestrator's and the user's |

**The orchestrator's role is attached to a lead, not to a session.** The project names that lead. Whoever holds it is the orchestrator:

- To hand over `eng` hands over both, in one step. The same holds when its session ends, is suspended or is restarted.
- To name another lead moves the project's duties, and no team. It is refused if the present orchestrator's role is held and the other lead is vacant, since the project would be without one.
- `projects_orchestrate` gives a session the lead that is named, and so both. While no lead is named it works as today.

**In the stored state they stay two roles with one holder**: `Project.orchestrator` and an entry in `roleBindings`, always written together. An older `ono-worker` reads that as a session with two roles.

**A project without a lead works as today.** Its orchestrator is the only one that agents report to.

**A lead reports to nobody**, and so its turns wake no other lead. That is new for lasting custom roles. The orchestrator hears only that a lead is vacant. If a session loses its last lead and stays in the project, it is a worker again and reports to the orchestrator.

One session can hold several leads. It gets the reports of both teams, and each team stays with its own role when one of them is given away.

## 4. Whom an agent reports to

ono cannot see which agent calls `agents_create`. It goes by what the call names, in this order:

| The call has | It belongs to | It reports to |
|---|---|---|
| `role: "formalizer"` | The lead of that spawned role | That lead |
| `lead: "research"` | That lead, without a template | That lead |
| `supervisor`: a session that holds a lead of this project | That lead | That lead, and not that session alone |
| `supervisor`: another session | No lead | That session, as today |
| `supervisor: null` | No lead | Nobody, as today |
| none of these | No lead | The orchestrator, as today |

- **So a lead has to name the role, or itself.** Its instructions say so (section 6). If it forgets, the agent reports to the orchestrator, and `agents_supervise` or `lead` with `agents_update` puts it right.
- `role` and `lead` together are refused unless they agree. So is `role` or `lead` with a `supervisor`.
- If a session that is named as `supervisor` holds several leads, the call is refused and the answer names them.
- **This is about where reports go, and gives no right.** A wrong name sends reports to the wrong lead and lets nobody do more than today. So it needs no verified caller. Once `ono mcp` can say which session calls, a call without any of these from a lead's tab can go to that lead by itself.
- An agent that a *spawned* agent starts belongs to no lead unless the call names one. So it reports to the orchestrator.
- Subagents inside a harness are not ono's agents. They report to the agent that started them, and ono does not count them.

`agents_adopt` takes `lead` too, but not `role`: a person started that agent, so no template applies.

**What the agent keeps.** The session stores its spawned role or its lead. `agents_wake`, `ono restart` and a park (RFD 0014) pass it on. Moving the session to another project removes it.

**When a supervisor's session ends**, what it supervised moves to the lead that the worker belongs to, or else to the orchestrator.

### A lead that is vacant

- Its team's signals, its prompts and its timers **wait for the next holder**. They do not go to the orchestrator, and the agents go on.
- **The orchestrator is told once**, five minutes after the role became vacant: which lead, since when, and how many of its agents are blocked or have failed. The delay covers `ono restart`. If the role is filled before the message is read, the message goes.
- If the vacant lead is the orchestrator's own, there is nobody to tell. That is so today.
- As today, a prompt is refused with `mailbox_full` once too many wait. Signals are not refused.

### Prompts to a lead

- `agents_prompt` takes `projectId` and `role` in place of `agentId`. That works for a vacant lead too, and does not miss a handover between a look and the prompt.
- With the `agentId` of a session that holds one lead, the prompt is for the role, as for the orchestrator today. If it holds several, it is for the orchestrator's lead, or else for the first by name. `role` says it exactly.
- `delivery: "turn"` stays for the session alone. With `role`, `turn` is refused if nobody holds it.

### Timers

`projects_timer_set` and `projects_timer_cancel` take an optional `role`, which has to be a lead. Without it they mean the orchestrator, as today. Names are unique for each lead. The limit of 20 stays one for the project.

## 5. Starting a spawned agent

`agents_create` with `role` and a prompt takes the rest from the template: `harness`, `model` and `effort`. What the call says itself wins. The workspace always comes from the call, since each agent needs a checkout of its own.

- **The agent is told** the shared text, that for workers, and that of its spawned role. If the text changes later, it is told again.
- **`max` counts the agents of this role that have not ended**, also those that are still starting. Parked ones do not count, since they have no process.
- **At the maximum the call is refused** with `role_full`, which names the agents. ono does not queue it. An agent that waits unseen is worse than a lead that knows.
- `agents_wake` counts as a start. A prompt that reopens a parked agent does not, so the number can be above `max` for a while.
- A lower `max` ends nobody.
- `max` is a limit for one role. The limits of the machine and of the quota are not ono's, and stay above it.

`max: 1` is a way to have one lander at a time. **It does not make it the only one that can push to `main`.** Only Git's own permissions can.

## 6. What a lead is told

`onod` gives the orchestrator a contract today: delegate, do not poll, what the signals mean, when to set a timer (`context.rs`). Nearly all of that is about leading a team. So:

- Each lead gets that contract, with the project's duties only for the orchestrator.
- `ono-otp` puts a short list ahead of the lead's own text: the lead's name, its spawned roles with their `max`, and the other leads with a hint to use `role` with `agents_prompt`. It is made from the stored team, so it cannot fall out of step with it.
- A lead is not told what is for workers. It gets no `report_status`, since nobody hears how its turns went.
- **All of it counts toward the 8,000 characters**, also in the checks of RFD 0018, section 2. The list is short, but it can make a text too long that fits today. Then the change is refused, and the answer says by how much.

An assignment on the wire says `orchestrator` or `worker`. It gets a third value, `lead`, only for an `onod` that says it knows `leads`. An older one is sent `worker`: such a lead has its text and the list, without the contract. What `onod` does for the orchestrator besides, it does for leads as well: compacting at 150,000 tokens, no park, and `ono restart`.

### Who may talk to whom

Any agent can prompt any other today, and ono cannot see who does. So this RFD has no rule about it that could be enforced. The texts say:

- Leads talk to each other directly. Tasks between them go through the inbox.
- Agents of the same lead may ask each other.
- Between teams, a question goes through the leads. A lead can give one of its agents the ID of an agent in the other team.

A list of allowed partners in the file would look like a guarantee and be none. It can come once callers are verified.

## 7. The team file

```toml
project = "ono-sendai"
orchestrator = "eng"

[leads.eng]
text = "eng.md"

[leads.eng.spawns.executor]
max = 4
harness = "claude-code"
model = "opus"
text = "executor.md"

[leads.eng.spawns.lander]
max = 1
text = "lander.md"

[leads.research]
text = "research.md"

[leads.research.spawns.formalizer]
max = 2
text = "formalizer.md"
```

- Paths are relative to the file. It can lie anywhere. **For a public repository keep it elsewhere**, since the texts can hold private details. ono puts it nowhere by itself.
- Unknown keys, missing texts, a name that is used twice and an `orchestrator` that is no lead are errors, and each names its place in the file.
- The file has no holders. Who holds a lead is a fact of the running project, changed with `projects_role`.
- It also has no project instructions and no text for workers in the first version. They stay in `projects_update`, and `apply` leaves them alone.

| Command | Does |
|---|---|
| `ono team export PROJECT DIR` | Writes the file and the texts from the running project |
| `ono team plan FILE` | Shows what `apply` would change, and what would be refused. Changes nothing |
| `ono team apply FILE` | Shows the plan, asks, and changes it |

**`apply` is one step in `ono-otp`.** The command `projects_team_set` carries the whole team and the revision that the plan was made from. If the project has changed since, it is refused and the plan has to be made again. Otherwise all of it holds, or none. So nobody sees half a team.

**The running project is what counts, not the file.** An agent can change a text with `projects_update`, and the next plan shows that as a difference. Nothing watches the file.

### What a change does to running agents

| Change | Effect |
|---|---|
| A text | Whoever has it is told again |
| `harness`, `model`, `effort` | From the next start on |
| `max` | From the next start on |
| `orchestrator` | The project's duties move, and what waits for them. Both sessions are told |
| A new lead | It is vacant until somebody is given it. No session is started. Nobody is told of a vacancy before it was held once |
| A new spawned role | Can be started at once. Its lead is told |
| A spawned role goes to another lead | Its running agents go along and report to the new one. What waits for the old lead stays there |
| A spawned role is removed | Refused while an agent of it has not ended |
| A lead is removed | Refused while it is held or suspended, has spawned roles or agents, is the orchestrator's, or is needed by an open task (RFD 0017) |
| A custom role is not in the file | Removed, with the same refusals as today |
| A fixed role becomes a spawned one | Refused while it is held. Its session has to give it up first |

**`apply` never closes a tab.**

### Who may apply

Today anybody with the account's token can change roles and texts, so `projects_team_set` is open to the same callers. When RFD 0018's A2 is turned on, naming the orchestrator's lead and removing a lead follow its rule: the orchestrator or the user. Otherwise this command would be a way around it. For `ono team apply` the user's word is then an administrator's password, as for `ono restart`, since an agent can run `ono` too.

## 8. The model, versions and the order of work

### To be checked in Spock, before code

A new spec, with at least two leads, one spawned role each and four sessions:

- (a) An agent that belongs to a lead reports to whoever holds it, and to nobody else unless they asked.
- (b) An agent that belongs to no lead and names no supervisor reports to the orchestrator.
- (c) No signal is lost or told twice through a handover, a vacancy, a restart, or a spawned role that changes its lead.
- (d) The holder of the orchestrator's lead is the orchestrator, in every state.
- (e) No lead hears of its own turns.
- (f) No start goes above `max`.
- (g) `apply` does all or nothing, and a plan from an older revision changes nothing.
- (h) A project without leads behaves as today.
- (i) The orchestrator is told of each vacancy that lasts, at most once.

Each gets a control that breaks without its rule. At least these: the reports of a vacant lead go to the orchestrator; a handover moves only one of the two roles; a named session is stored in place of its lead; `max` does not count agents that are starting; `apply` ignores the revision. Every rule is then driven against the code.

`custom-worker-roles.spock` changes where it lets the orchestrator's role move alone, and `role_texts` where the list adds to the length.

### Steps

| Step | Contains | Useful alone because |
|---|---|---|
| 1 | Leads: the target `{ role, project }`, `lead` in `agents_create`, `agents_adopt` and `agents_update`, prompts and timers for a lead, vacancy, the orchestrator's lead | `research` can have a team that survives its tab |
| 2 | Spawned roles: templates, `role` in `agents_create`, `max` | A lead starts agents with one word |
| 3 | `projects_team_set` and `ono team` | The team is one file |
| 4 | `lead` on the wire, and the contract for leads in `onod` | Leads need no copy of the contract in their text |

Until step 3, a lead is marked and the orchestrator's lead is named with `projects_update`.

### Versions and rollback

- Steps 1 to 3 need `ono-worker` alone, and `ono` for the file. Step 4 deploys `ono-worker` first and `onod` after it.
- **An older `ono-worker` cannot read the new target.** It would take a supervision or a waiting message for a lead as one for a session, and find none. So a rollback after the first lead is marked needs a step back first: all targets of leads are written as `{ orchestratorOf }`, and then the older one is deployed. The orchestrator then hears of all teams, as today.
- `crates/ono-handoff` reads `orchestrator` and `roleBindings`, which keep their meaning.

## 9. Open

For the user:

1. **The format of the file.** This text uses TOML. It allows comments, and needs the crate `toml`, a new dependency of `ono`. JSON would need none and has no comments. YAML's usual crate for Rust is no longer maintained.
2. **Should the orchestrator hear when another lead's turn fails or is blocked?** This text says no: a lead that is blocked waits for the user, and its tab shows that. Nobody else would notice.

For the model or a probe:

3. Whether five minutes is long enough for `ono restart` with `--wait`, which can take up to an hour. A restart that is under way might have to hold the message back.
4. What a second `onod` host changes. Everything here is in `ono-otp`, so nothing is expected.

## Not in this RFD

- Budgets of tokens for each role. ono has no reliable count for every harness.
- Rules about who may prompt whom (section 6).
- Starting a lead's session by itself when the role is vacant.
- Teams across projects.

## Prior art

- [neural-swarms](https://github.com/avbiswas/neural-swarms) describes a swarm in one YAML file: agents, whom each may message, what each may write, templates that an agent may spawn from, and budgets. Its rules are fixed when a run starts. Taken from it: one file, templates with a maximum. Not taken: fixed rules, since a team here runs for weeks, and permissions to message, which it can enforce because every message goes through its own process.
- [An org chart by @poteto](https://x.com/poteto/status/2138126085673914706) has a researcher and an engineering manager side by side below a person, three roles below each, and agents that are spawned on demand below those. Here the middle row is spawned as well, by the user's decision.
