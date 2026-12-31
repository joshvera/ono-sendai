# RFD 0020: leads, spawned roles and the team file

- Status: Draft. Accepted as a design at `793a371`, after four rounds with one critic. Four gaps in the wording that the last round named are closed since. Nothing is modeled or built
- Date: 2026-12-31
- Changes [RFD 0018](RFD0018-who-holds-a-role.md): the orchestrator's role follows a lead (section 3)
- Builds on [RFD 0002](RFD0002-supervision-and-model-selection.md) (supervision), [RFD 0005](RFD0005-role-timer-and-silence.md) (timers), [RFD 0010](RFD0010-restart.md) (restart) and [RFD 0017](RFD0017-role-inbox.md) (a role's inbox)
- Checked against `main` at `892bf5c`

## Summary

Today a project has one role that others report to, the orchestrator's. So a second lasting agent, such as one for research, cannot have a team of its own that survives its tab.

1. **A lead is a fixed role with a team.** Reports, messages and timers of the team go to the role, so they follow it from one session to the next. A project can have several.
2. **The orchestrator is one of the leads.** It also hears of agents that belong to no lead, and of trouble with the other leads.
3. **A spawned role is a template.** Any number of agents up to a maximum are started from it, and nobody holds it. Each belongs to one lead.
4. **An agent that a lead spawns reports directly to that lead. Any other reports directly to the orchestrator.**
5. **One file describes the team.** `ono team plan` shows what would change, and `ono team apply` changes it in one step, while the agents run.

### Decided by the user on 2026-12-31

- The duties of the orchestrator are split in two: lead, and orchestrator. The orchestrator is a lead as well.
- `eng` and `research` are fixed. The roles below them are spawned.
- Point 4 above.

- The orchestrator hears when another lead is blocked, has failed or is silent (section 3). Otherwise nobody but the user would notice that `research` hangs. The price: a question that `research` asks the user can wake `eng` too.
- The team file is TOML, with the crate `toml` as a new dependency of `ono`. JSON has no comments, and YAML's usual crate for Rust is no longer maintained.
- The roles of the first team: [`docs/teams/ono-sendai`](../teams/ono-sendai/README.md).

The rest is proposed here. Section 9 lists what is open.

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
| Lifetime | Survives its tab | An agent is for one task. Its lead deletes it after that (section 5) |
| Who gives it work | The user, another lead, the role's inbox | The lead that it belongs to |
| Can be bound with `projects_role` | Yes | No |
| Can have an inbox | Yes | No. An offer goes to its lead |

- A lead is a custom role of today with a mark. Its text, holder, last holder and inbox stay where they are.
- All roles of a project share one set of names, and a spawned role belongs to exactly one lead. So **its name says which lead**.
- A custom role that is neither stays possible, and works as today.
- **A session has one lead's role at most.** To give it a second one is refused. A restart gives none back to a successor that has another one by then, and its answer says so. If a session was the last holder of two, it gives back the orchestrator's, and none if the texts of that one do not fit.
- **Whoever gets a lead's role belongs to no lead any more**, and its supervisions for its former lead and for the orchestrator go. One that somebody made for a session by name stays.
- A spawned agent, one with a template, can get no fixed role at all. Other custom roles still compose, as in RFD 0018.
- What a spawned agent has learned ends with it. What has to last, such as a backlog or measurements to compare with, belongs in files or issues. The texts of the roles have to say where.

### What is stored

```ts
type Project = {
  // ... as today. The text of a lead is in workerRoles, its holder in roleBindings, its last one in lastHolders.
  team?: {
    orchestrator: string;                            // one of leads
    leads: Record<string, { vacantSince: number | null; toldVacant: boolean }>;
    spawns: Record<string, Spawn>;                   // not in workerRoles, so nobody can bind one or offer it a task
    asLeft: { holders: Record<string, string>; digest: string };   // whether an older ono-worker has run since (section 8)
  };
};
type Spawn = { lead: string; text: string; max: number; harness?: Harness; model?: string; effort?: Effort };
type Session = { /* ... */ belongs?: { project: string; lead: string; spawn?: string } };   // whom it belongs to, and its template
type Target = { session: string } | { orchestratorOf: string } | { leadOf: string; lead: string };
```

**`belongs` counts only while the session is in that project and the project has that lead.** An older `ono-worker` can move a session, also one that has ended, and leaves `belongs` as it was. Without the project in it, the session would belong to a lead of the same name in another project. Below, `lead` and `spawn` of a session mean what counts.

**A project without `team` works as today**, in all that follows.

## 3. Lead and orchestrator

| Duty | Whose |
|---|---|
| Signals of its team: completed, blocked, failed, silent | Each lead's |
| Prompts to its team that are stuck, or wait behind a long turn | Each lead's |
| Prompts and timers that wait for the next holder | Each lead's |
| Instructions for leading a team (section 6) | Each lead's |
| Its session cannot be deleted while it has the role | Each lead's |
| All of the first two, for agents that belong to no lead | The orchestrator's |
| Another lead is blocked, has failed or is silent, a prompt to it is stuck or waits, or its role is vacant | The orchestrator's |
| Who may give and take roles (RFD 0018, A2, not built) | The orchestrator's and the user's |

**The orchestrator's role is no longer given to a session. It follows from the lead that the project names**: whoever holds that lead is the orchestrator. With a team, `holderOf(project, "orchestrator")` is `holderOf(project, team.orchestrator)`, and nothing stores it apart. So the two cannot come apart when a session ends, is suspended, is restarted or hands over.

- `Project.orchestrator` is still written, as a copy for an older `ono-worker` and for clients. No step reads it while there is a team.
- `lastHolders` has no entry for the orchestrator while there is a team.
- **Their texts count as one.** The holder of that lead is told `orchestratorInstructions` and the lead's text. Whether they fit together is checked also while the lead is vacant, and a restart or an upgrade gives back both or none.
- `projects_orchestrate` gives a session that lead.
- `projects_role` with `session: null` is refused for that lead. It can be handed over, or its session can end.

**To name another lead** moves the project's duties and no team. It is refused if that lead is vacant while the present one is held, since the project would lose its orchestrator, and if the new holder's texts would not fit. A prompt to the orchestrator is stored as one for its lead, so it stays with that lead. What waits for `{ orchestratorOf }`, such as signals, goes to the new one, apart from what is about itself, and what waits for a lead stays with that lead. From then on the former orchestrator is a lead of whose trouble the new one hears.

**A lead's finished turns wake nobody.** The orchestrator hears of each other lead's `blocked`, `failed` and `silent` alone. **No supervision is stored for that. It follows from the team**, so it is right at once when a lead is handed over or another one becomes the orchestrator's. Only who was told of a silence is kept, with the silence and by role. **For that, the orchestrator and the lead that the project names are one role**, kept under the lead's name while there is a team. The same goes for prompts that are stuck or wait. Otherwise one session would hear of the same thing twice when an agent without a lead is given to the orchestrator's own. Whoever reads of a silence because it asked by name counts as told for the role it holds. When another lead becomes the orchestrator's, an unread report of an agent without a lead goes to it: from then on the new one counts as told and the former one not, and the report goes if the new one knew already. So a role hears of it once, also if the lead is replaced, another one becomes the orchestrator's, or the team is removed. The trouble goes by who was given the lead, also while the project is archived, so that none is lost there. It cannot be turned off with `agents_unsupervise`. That is new for lasting custom roles, which are supervised for everything today. The orchestrator itself reports to nobody, as today.

**Whoever loses a lead's role** and stays in the project is a worker that belongs to no lead. It is told what is for workers then, which can be longer, so a handover is also refused if that would not fit (`checkFormer` does this for the orchestrator today).

## 4. Whom an agent reports to

ono cannot see which agent calls `agents_create`. It goes by what the call names:

| The call has | It belongs to | It reports to |
|---|---|---|
| `role: "formalizer"` | The lead of that spawned role | That lead |
| `lead: "research"` | That lead, without a template | That lead |
| `supervisor`: the session that holds a lead of this project | That lead | That lead, and not that session alone |
| `supervisor`: another session | No lead | That session, as today |
| `supervisor: null` | No lead | Nobody, as today |
| none of these | No lead | The orchestrator, as today |

- **So a lead has to name the role, or itself.** Its instructions say so (section 6). If it forgets, the agent reports to the orchestrator until `agents_update` with `lead` puts it right. That replaces the supervision for the orchestrator. The same call turns the supervision for the lead on again after `agents_unsupervise`. Signals that wait already stay where they are.
- More than one of `role`, `lead` and `supervisor` in a call is refused.
- `agents_update` with `lead` is refused for an agent with a template, since the template says its lead, and for whoever holds a lead.
- `agents_supervise` stays what it is: one more session that hears of a worker. It does not change whom the worker belongs to.
- **This is about where reports go, and gives no right.** A wrong name sends reports to the wrong lead and lets nobody do more than today. So it needs no verified caller. Once `ono mcp` can say which session calls, a call from a lead's tab that names nothing can go to that lead by itself.
- An agent that a *spawned* agent starts belongs to no lead unless the call names one.
- Subagents inside a harness are not ono's agents. They report to the agent that started them, and ono does not count them.

**What the agent keeps.** `agents_wake`, `ono restart` and a park (RFD 0014) pass `lead` and `spawn` on. To move the session to another project removes both, and its supervision for the lead. If its template is gone when it is woken, it keeps its lead alone. If the lead is gone too, it belongs to none.

**When a supervisor's session ends**, what it supervised moves to the worker's lead. If the worker belongs to none, it moves to the orchestrator of the supervisor's own project, as today. A supervisor in no project leaves it as it is, as today too, but a worker with a lead goes to that lead also then. If the worker holds a lead itself, it just goes, since the orchestrator hears of that worker's trouble anyway. Its waiting signals go the same way.

### A lead that is vacant

- Its team's signals, its prompts and its timers **wait for the next holder**. They do not go to the orchestrator, and the agents go on.
- **The orchestrator is told once**, five minutes after the role became vacant: which lead, since when, and how many of its agents are blocked or have failed. If the role is filled before that is read, the message goes. While the project is archived nobody is told, and the five minutes start again when it comes back. The report then names that time. `ono restart` waits for the tab's rest before it closes the tab, and asks for the new one right after, so its waiting time does not count.
- A lead that nobody has held yet is not reported.
- If the vacant lead is the orchestrator's own, there is nobody to tell. That is so today.
- While the project is archived every lead is suspended: no clock runs, and nothing is sent. When it is back, each lead gets what waited for it, as the orchestrator does today.

### Prompts and timers

- A prompt to the session that holds a lead is stored for the role, as for the orchestrator today. `delivery: "turn"` stays for that session alone.
- It still names a session. So a vacant lead cannot be prompted, as with the orchestrator today. The inbox is the way to leave something for a role.
- `projects_timer_set` and `projects_timer_cancel` take an optional `lead`. Without it they mean the orchestrator, as today. Names are unique for each lead. The limit of 20 stays one for the project.

### What has to change in the code

Every place that knows only `{ orchestratorOf }` as a role:

| Place | What it has to do |
|---|---|
| `recipient`, `addressee`, `sameTarget` (`draft.ts`) | Know `{ leadOf }`, also for a project that is archived |
| `isAboutItsReader` (`mailbox.ts`) | A lead does not hear of itself |
| `place` (`mailbox.ts`), `end` (`roles.ts`) | Mail and supervisions of a session that has ended go to the worker's lead |
| `promote`, `beginsToRead`, `untell` (`roles.ts`), `untell` (`stuck.ts`) | Run for each lead that is handed over, and when another lead is named as orchestrator. A report of a lead's silence that is dropped unread also clears `toldSilence` |
| `stuck.ts`, `waiting.ts` | Tell the worker's lead. They skip each prompt for a role today, because its reader would hear of itself. **For a lead other than the orchestrator that is wrong: the orchestrator has to hear of it** |
| `prompt`, `create`, `wake`, `remove` (`agents.ts`), `update`, `refile`, `assignRole` (`projects.ts`) | The rules above, and the protection from being deleted |
| `restart.ts`, `upgrade.ts` | The orchestrator's lead counts as one role with two texts |
| `timers.ts`, `silence.ts`, `wakes.ts` | Take the lead as a reader |
| `applyRolePatch` (`projects.ts`) | `projects_update` cannot delete a role that is a lead, or add one with the name of a template |
| `toldWaits`, and `told` and `follow` in `stuck.ts` | They remember what a *project* was told. It has to be the reader's role, or a new lead never hears of a prompt that the old one knew of. The entry of a prompt for a role also has to follow its holder. What was told of a stuck prompt stays for each pair of holder and reader, so nobody is told again when a former holder gets the lead back |
| `supervision.ts`, `agents.ts` in `ono-mcp` | Show and compare the new target |
| `view.ts` in `ono-worker` | Take `team` out, since the rest of a project is passed on as it is, and count each lead's waiting mail |

## 5. Starting a spawned agent

`agents_create` with `role` and a prompt takes `harness`, `model` and `effort` from the template. What the call says itself wins. The workspace always comes from the call, since each agent needs a checkout of its own.

- **The agent is told** the shared text, that for workers, and that of its spawned role. If the text changes later, it is told again.
- **`max` counts the agents with this template that have not ended**, also those that are still starting. Parked ones do not count, since they have no process.
- **Nothing ends a finished agent by itself.** It keeps its place until it is deleted or parked, and parking is off today. So a lead has to delete an agent once nothing can come back to it, and its instructions say so.
- **At the maximum the call is refused** with `role_full`. The answer names the agents of this role and says which are idle. ono does not queue the call: an agent that waits unseen is worse than a lead that knows.
- The same `idempotencyKey` gets the first answer again, before anything is counted.
- `agents_wake` counts as a start. A prompt that reopens a parked agent does not, so the number can be above `max` for a while.
- A lower `max` ends nobody.
- `max` is a limit for one role. The limits of the machine and of the quota are not ono's, and stay above it.

`max: 1` is a way to have one lander at a time. **It does not make it the only one that can push to `main`.** Only Git's own permissions can.

## 6. What a lead is told

`onod` gives the orchestrator a contract today: delegate, do not poll, what the signals mean, when to set a timer (`context.rs`). Nearly all of that is about leading a team. So:

- Each lead gets that contract, with the project's duties only for the orchestrator.
- `ono-otp` puts a short list ahead of the lead's own text: the lead's name, its spawned roles with their `max`, and the names of the other leads. It also says to name `role` or `lead` with each start, and to delete an agent once nothing can come back to it, for an executor after its commit has landed. It is made from the stored team, so it cannot fall out of step with it.
- A lead is not told what is for workers. It gets no `report_status`, since nobody hears how its turns went.
- **All of it counts toward the 8,000 characters**, also in the checks of RFD 0018, section 2. The list is short, but it can make a text too long that fits today. Then the change is refused, and the answer says by how much.

An assignment on the wire says `orchestrator` or `worker`. It gets a third value, `lead`, for an `onod` that says it knows `leads`. **`ono-otp` decides that when it sends, and not when it stores**, so an older `onod` that connects later is sent `worker`. What `onod` does for the orchestrator besides, it does for leads as well: compacting at 150,000 tokens, no park, and `ono restart`.

**With an `onod` that does not know it**, a lead has its text and the list, but not the contract. It is told to use `report_status`, which does no harm. And `ono restart` does not find it: it has to be woken with `agents_wake` and given the role again.

**`ono restart` means every lasting role** (decided by the user on 2026-12-31). New mods, MCP servers and versions concern all of them, not the orchestrator alone.

| Command | Restarts |
|---|---|
| `ono restart PROJECT` | Whoever holds a lead or another custom role of the project, and is open on this machine |
| `ono restart PROJECT --role NAME` | The holder of that role alone |
| `ono restart --all` | The same as the first, for each project. It replaces `--all-orchestrators` |

- It is one approval with one password, and it lists all sessions with their roles, and why one cannot be restarted.
- They are restarted one after the other, **the orchestrator last**, so that somebody hears if another lead does not come back. A failure or a refusal does not stop the rest.
- A session with several roles is restarted once, and gets all of them back.
- **Spawned agents are not restarted.** They go on, and what they report waits for their lead.
- It is so without a team as well: the orchestrator and the holders of custom roles. `ono-otp` allows both already (`restartable`). `onod` has to ask it who holds a role, since an assignment on the wire says only `worker` for a custom one.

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

A custom role that is neither lead nor spawned has a section of its own, `[roles.NAME]`, with a `text`. The first real file is [`docs/teams/ono-sendai/team.toml`](../teams/ono-sendai/team.toml).

- Paths are relative to the file. It can lie anywhere. **In a public repository it must not hold private details**, and neither must the texts. ono puts it nowhere by itself.
- Unknown keys, missing texts, a name that is used twice and an `orchestrator` that is no lead are errors, and each names its place in the file.
- The file has no holders. Who holds a lead is a fact of the running project, changed with `projects_role`.
- It has none of the project's three instruction texts (shared, for the orchestrator, for workers). They stay in `projects_update`, and `apply` leaves them alone.

| Command | Does |
|---|---|
| `ono team export PROJECT DIR` | Writes the file and the texts from the running project. **A plan made from that shows no change** |
| `ono team plan FILE` | Shows what `apply` would change, and everything that would be refused. Changes nothing |
| `ono team apply FILE` | Shows the plan, asks, and changes it |
| `ono team remove PROJECT` | Goes back to a project without a team (section 8) |

**`apply` is one step in `ono-otp`.** The command `projects_team_set` carries the whole team and the digest of the one that the plan was made from, texts included. The digest covers all roles of the project, also the custom ones that are neither lead nor spawned, since `apply` can remove those. `projects_get` returns it. If it has changed since, the step is refused and the plan has to be made again. It does not cover holders, so the step looks again at everything that would be refused. The directory's `revision` does not serve here: it rises with every session of the account that is started. Otherwise all of it holds, or none. So nobody sees half a team.

**The running project is what counts, not the file.** An agent can change a text with `projects_update`, and the next plan shows that as a difference. Nothing watches the file.

### The first team of a running project

In the same step, and in this order:

1. **The lead that is named as orchestrator goes to the present orchestrator** if nobody holds it. If nobody is the orchestrator, whoever holds that lead becomes it. If both are vacant, the last orchestrator becomes that lead's last holder, so that a restart that is under way still works.
2. **Another custom role that becomes a lead keeps its holder.** If that holder belonged to a lead, that ends, and so does its supervision for the orchestrator's role. The orchestrator hears of its trouble, as section 3 says. A supervision that somebody made for one session by name stays, also if that is the orchestrator's: `agents_unsupervise` ends it. A role that is vacant and has a last holder counts as vacant from this step on. The default supervision of the present orchestrator goes too, or it would wake the next one.
3. **An agent that was supervised by the session of a lead now belongs to that lead.** Its supervision becomes one for the lead, with its options, with what that session was told, and with its waiting report. One for the orchestrator goes, since it was there by default. Holders of leads are left out of this: no lead belongs to another.
4. All other agents belong to no lead and go on reporting to the orchestrator.
5. Prompts that wait for one of these sessions stay for that session. New ones are for the role.

It is refused in an archived project, as `projects_role` is, and with the names if

- the present orchestrator and the holder of the lead that is named are two sessions,
- one session would have two leads, or
- an agent is supervised by the sessions of two leads. `agents_unsupervise` settles that first.

**A custom role that becomes a lead later** follows points 2, 3 and 5, but takes no agent from another lead: that one stays where it is, and the supervision stays one for the session. A lead that becomes a plain custom role again is a lead that is removed and a custom role that is added, so it has to be given up first. Its last holder stays.

### What a change does to running agents

| Change | Effect |
|---|---|
| A text | Whoever has it is told again |
| `harness`, `model`, `effort` | From the next start on |
| `max` | From the next start on. Its lead's list changes, so it is told again |
| `orchestrator` | The project's duties move, and what waits for them. Both sessions are told |
| A new lead | It is vacant until somebody is given it, unless it was a custom role with a holder (above). No session is started. The other leads' lists change, so they are told again |
| A new spawned role | Can be started at once. Its lead is told |
| A spawned role goes to another lead | Its running agents go along and report to the new one. What waits for the old lead stays there |
| A spawned role is removed | Refused while an agent of it has not ended, also a parked one. The plan names them |
| A lead is removed, or becomes a plain custom role | Refused while it is held or suspended, has spawned roles or agents, is the orchestrator's, has anything waiting for it, or is needed by an open task (RFD 0017) |
| Another custom role is not in the file | Removed, with the same refusals as today. The plan says so |
| A fixed role becomes a spawned one | Refused while it is held. Its session has to give it up first |

**`apply` never closes a tab.**

### Who may apply

Today anybody with the account's token can change roles and texts, so `projects_team_set` is open to the same callers. When RFD 0018's A2 is turned on, naming the orchestrator's lead and removing a lead follow its rule: the orchestrator or the user. Otherwise this command would be a way around it. For `ono team apply` the user's word is then an administrator's password, as for `ono restart`, since an agent can run `ono` too.

## 8. The model, versions and the order of work

### To be checked in Spock, before code

A new spec, with two leads, one spawned role each and four sessions:

- (a) An agent that belongs to a lead reports to whoever holds it, and to nobody else unless they asked.
- (b) An agent that belongs to no lead and names no supervisor reports to the orchestrator.
- (c) No signal is lost or told twice to one session through a handover, a vacancy, a restart, an archived project, a move, or a spawned role that changes its lead.
- (d) Whoever holds the orchestrator's lead is told that it is the orchestrator, and nobody else is.
- (e) No lead hears of its own turns.
- (f) Of each stuck prompt somebody hears who is not its reader, unless it is the orchestrator's own or the role that would hear of it is vacant.
- (g) No start and no wake goes above `max`.
- (h) `apply` does all or nothing. A plan from an older team changes nothing.
- (i) The first team moves no holder. Every agent that a role heard of is still heard of by the role that sections 3 and 4 name.
- (j) The orchestrator is told of each vacancy that lasts, at most once.
- (k) After `ono team remove` no lead target is left, no prompt is typed into a second tab, and each former lead is supervised by the orchestrator, or after an upgrade by somebody.
- (l) A project without a team behaves as today.
- (m) No session has two leads, and none that has one belongs to another.
- (n) After another lead is named as orchestrator, (a) to (f) hold, and nobody was told anything twice.
- (o) After any steps of the older code, the upgrade ends in a state in which (a) to (n) hold, and no prompt is gone without a trace.

Each gets a control that breaks without its rule. At least these: the reports of a vacant lead go to the orchestrator; the orchestrator is stored apart and a restart gives back one of the two; a session that is named as supervisor is stored in place of its lead; a prompt for a role is never reported as stuck; `max` does not count agents that are starting; `apply` ignores the digest; an attempt that is out is given to somebody else by `remove`; a restart gives a second lead; the trouble of leads is a stored supervision, and stays as it was when the orchestrator changes; the upgrade keeps a team although the older code has changed something; a removal leaves former leads without a supervision. Every rule is then driven against the code.

`custom-worker-roles.spock` changes where the orchestrator's role moves alone, and `role_texts` where the list and the pair of texts add to the length. `stuck-prompt.spock` and `waiting-prompts.spock` get a second reader.

### Steps

| Step | Contains | Useful alone because |
|---|---|---|
| 1 | Leads in `ono-otp` and `ono-mcp`: section 2 without `spawns`, sections 3 and 4, and `projects_team_set` and its removal | `research` has a team whose reports follow the role. Limits: section 6, "an `onod` that does not know it" |
| 2 | `lead` on the wire, the contract for leads, and `ono restart` for all lasting roles, with `--role` and `--all` | A lead can be restarted, and knows how to lead |
| 3 | Spawned roles: `spawns` in `projects_team_set`, `role` in `agents_create`, `max` | A lead starts agents with one word |
| 4 | `ono team` | The team is a file |

Until step 4 the team is set with the MCP tool `projects_team_set`.

### Versions and rollback

- Steps 1 and 3 deploy `ono-worker` alone. Step 2 deploys `ono-worker` first and `onod` after it.
- `crates/ono-handoff` reads `orchestrator` and `roleBindings`, which keep their meaning.
- **An older `ono-worker` cannot read a lead's target. So before a rollback the team is removed from each project**, with `ono team remove` or `projects_team_set` with `team: null`. A setting of `ono-worker` that refuses new teams is turned on first, so that none comes in between. The removal is one step:
  - Leads become plain custom roles with their texts and holders, and the orchestrator stays who it is.
  - **Each former lead's holder but the orchestrator gets the supervision for the orchestrator that every worker has by default.** None was stored while there was a team.
  - If nobody is the orchestrator, the last holder of its lead becomes the orchestrator's last holder too, unless there is one. Otherwise a restart would give back the lead alone.
  - Supervisions, waiting signals and timers of leads become the orchestrator's. A timer's note names the lead that it was for. A signal about its new reader is dropped, and so is one of a silence or a stuck prompt that the orchestrator was told of already. A report of a vacancy goes.
  - No session belongs to a lead any more. What was told of prompts that wait or are stuck is kept for the orchestrator.
  - Prompts for the orchestrator's lead become the orchestrator's, whether they wait or are on their way.
  - Of the other leads, a prompt or a timer's message that is on its way or unconfirmed, also at a former holder, becomes one for the session that it was sent to, with several attempts that of the latest. A waiting one becomes one for the lead's present holder.
  - It is allowed in an archived project, so that a rollback can always be prepared.
  - It is refused while prompts without an attempt wait for a vacant lead other than the orchestrator's, and names them: they have to be cancelled, or the lead filled.
  - Templates are dropped, so export the team first. Their agents go on, and are told what is for workers.
- After that nothing is left that an older one does not know, and nothing that could be out of date when the new one comes back. The team is applied again then.
- **If somebody rolls back without that**, lead mail stays unread until the new one is back, and the older one may have changed what the team rests on. **Then the upgrade removes the team.** It does not try to repair it, so there is one end state:
  - **How it knows.** With each step the new code keeps `asLeft`: who holds each lead, and a digest of the project's roles, holders and last holders, of its three instruction texts, of which sessions belong to it and have not ended, and of their supervisions. An older one leaves that as it was. When the state is loaded, the two are compared. If they agree, nothing that matters here has changed and the team stays, so an ordinary start changes nothing. The digest names the version of its rule, and is compared by that rule and before any other step of the upgrade. Otherwise a new version that counts differently would remove every team.
  - **What it does.** The same as the removal above, with `Project.orchestrator` as the one that counts. It can refuse nothing, so prompts for a vacant lead go to the shelf, where those for a session that has ended go today, for 7 days.
  - Who held a lead by `asLeft` gets the default supervision too, if it is still in the project, is not the orchestrator and nobody supervises it. A supervisor that has ended does not count. The older code took the role away and gave it none.
  - A supervision for a lead is dropped if its worker is not in the project any more, and so is the worker's `belongs`. One for the orchestrator is left as the older code left it. If the orchestrator then supervises a worker twice, the two become one that hears whatever either heard.
  - It is written to the log, with the team as it was, so that it can be applied again.
- **No prompt for a lead is typed a second time by that, also if the team stays.** The older code finds nobody for such a target, takes that for a handover and puts a prompt that was typed back into the mailbox. The digest does not see it, since mail is not in it. So a prompt for a lead carries the attempt at the lead's present holder, as long as that one is out or a person is asked about it, and otherwise none. It is the whole attempt with its key and not the session alone, since `onod` frees a tab only for the key that it knows. That follows from the state after each step, so it is right after a handover too. When the state is loaded, one that still carries it and has no attempt becomes unconfirmed at that session, and a person decides. If that session has ended, it goes to the shelf. Whoever asks for the submission sees that too. If the team goes, such a prompt becomes one for that session, so `resend` types it there and not for a new orchestrator. So does one whose attempt is still out at a session that is not the orchestrator any more: it may have read the prompt, and the older code does not note that. This goes before the rule that prompts for the orchestrator's lead become the orchestrator's. If somebody decided while the older code ran, or `onod` reported late that the prompt was taken, they are asked once more.
- **A limit:** if the orchestrator is vacant during such a rollback, a restart by the older code gives back its lead alone. The upgrade then leaves the project without an orchestrator and says so in the log. It gives nobody that role on a guess.

## 9. Open

For a probe, before step 2: whether an older `onod` can still read its own log if that has an assignment with `lead` in it. `Role` in `event.rs` has no value for what it does not know.

A limit that stays for now: if a lead forgets to name itself, the orchestrator gets the reports of that agent (section 4). ono cannot do better before it can tell who calls.

## Not in this RFD

- To prompt a role by its name. A submission is known by its agent and request ID, so its key, its lookup and its cancel would all need a second form.
- One session with several leads. Nobody needs it, and prompts to such a session would not say which role they are for.
- `lead` in `agents_adopt`. `agents_update` does it afterwards.
- Budgets of tokens for each role. ono has no reliable count for every harness.
- Rules about who may prompt whom (section 6).
- Starting a lead's session by itself when the role is vacant.
- Teams across projects.

## Prior art

- [neural-swarms](https://github.com/avbiswas/neural-swarms) describes a swarm in one YAML file: agents, whom each may message, what each may write, templates that an agent may spawn from, and budgets. Its rules are fixed when a run starts. Taken from it: one file, templates with a maximum. Not taken: fixed rules, since a team here runs for weeks, and permissions to message, which it can enforce because every message goes through its own process.
- [An org chart by @poteto](https://x.com/poteto/status/2138126085673914706) has a researcher and an engineering manager side by side below a person, three roles below each, and agents that are spawned on demand below those. Here the middle row is spawned as well, by the user's decision. Earlier posts add blinded reviewers and audits.
