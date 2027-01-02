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
| Agents | One holder at most | Any number, or up to `max` if it is given |
| Lifetime | Survives its tab | An agent is for one task. Its lead deletes it after that (section 5) |
| Who gives it work | The user, another lead, the role's inbox | The lead that it belongs to |
| Can be bound with `projects_role` | Yes | No |
| Can have an inbox | Yes | No. An offer goes to its lead |

- A lead is a custom role of today with a mark. Its holder, last holder and inbox stay where they are.
- All roles of a project share one set of names, and a spawned role belongs to exactly one lead. So **its name says which lead**.
- A custom role that is neither stays possible, and works as today.
- **A session has one lead's role at most.** To give it a second one is refused. A restart gives none back to a successor that has another one by then, and its answer says so. If a session was the last holder of two or more, which a wake that failed can bring about, it gives back the orchestrator's, or else the first by name, and before any other role. It gives back none if that one does not fit beside a role that the successor was given meanwhile. The others stay vacant, and the answer names them.
- **Whoever gets a lead's role belongs to no lead any more**, and its supervisions for its former lead and for the orchestrator go. One that somebody made for a session by name stays.
- Whoever holds a lead works as no spawned role and belongs to no lead. Other custom roles still compose, as in RFD 0018.
- What a spawned agent has learned ends with it. What has to last, such as a backlog or measurements to compare with, belongs in files or issues. The texts of the roles have to say where.

**That several agents can have one role does not need any of this.** RFD 0021 gives every role of the account to any number of agents, without a team. A spawned role adds the lead that they belong to, a `max` if somebody wants one, and what they are started with. Its text is the account's. With that:

- A role that this project's team spawns can have no holder and no tasks here, though the account has it. `projects_role` and an offer look at the team for that.
- The team file names roles and has no texts, and neither has the digest of a plan. A text is changed with `roles_set`, which has a digest of its own. So a new text makes no plan stale.

### What is stored

```ts
type Project = {
  // ... as today. The text of a lead is the account's (RFD 0021), its holder in roleBindings, its last one in lastHolders.
  team?: {
    orchestrator: string;                            // one of leads
    leads: Record<string, { vacantSince: number | null; toldVacant: boolean }>;
    spawns: Record<string, Spawn>;                   // not in workerRoles, so nobody can bind one or offer it a task
  };
};
type Spawn = { lead: string; max?: number; harness?: Harness; model?: string; effort?: Effort };
type Session = { /* ... */ belongs?: { project: string; lead: string } };   // whom it belongs to. As what it works is worksAs (RFD 0021)
type Target = { session: string } | { orchestratorOf: string } | { leadOf: string; lead: string };
```

**`belongs` counts only while the session is in that project and the project has that lead.** A move takes the mark away, so this is a safety: without the project in it, one that was left would belong to a lead of the same name in another project. Below, the `lead` of a session means what counts.

**That an agent was started from a template is stored nowhere.** It works as a role of the account (RFD 0021), and it belongs to a lead. The template says what a start takes from it, and how many may work as the role. So a changed template changes no agent that runs.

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

- `Project.orchestrator` is still written, as a copy for clients. No step reads it while there is a team.
- `lastHolders` has no entry for the orchestrator while there is a team.
- **Their texts are counted apart** (RFD 0021): `orchestratorInstructions` with the project, for each kind of reader, whoever that is at the moment. The lead's text, the contract and the list of section 6 count toward the 3,000 for roles, for each lead, vacant ones too. So no handover and no other orchestrator is ever refused for a length, and a restart gives back both.
- `projects_orchestrate` gives a session that lead.
- `projects_role` with `session: null` is refused for that lead. It can be handed over, or its session can end.

**To name another lead** moves the project's duties and no team. It is refused if that lead is vacant while the present one is held or suspended, since the project would lose its orchestrator. A prompt to the orchestrator is stored as one for its lead, so it stays with that lead. What waits for `{ orchestratorOf }`, such as signals, goes to the new one, apart from what is about itself, and what waits for a lead stays with that lead. From then on the former orchestrator is a lead of whose trouble the new one hears.

**A lead's finished turns wake nobody.** The orchestrator hears of each other lead's `blocked`, `failed` and `silent` alone. **No supervision is stored for that. It follows from the team**, so it is right at once when a lead is handed over or another one becomes the orchestrator's. Only who was told of a silence is kept, with the silence and by role. **For that, the orchestrator and the lead that the project names are one role**, kept under the lead's name while there is a team. The same goes for prompts that are stuck or wait. Otherwise one session would hear of the same thing twice when an agent without a lead is given to the orchestrator's own. Whoever reads of a silence because it asked by name counts as told for the role it holds. When another lead becomes the orchestrator's, an unread report of an agent without a lead goes to it: from then on the new one counts as told and the former one not, and the report goes if the new one knew already. So a role hears of it once, also if the lead is replaced, another one becomes the orchestrator's, or the team is removed. The trouble goes by who was given the lead, also while the project is archived, so that none is lost there. It cannot be turned off with `agents_unsupervise`. That is new for lasting custom roles, which are supervised for everything today. The orchestrator itself reports to nobody, as today.

**Whoever loses a lead's role** and stays in the project is a worker that belongs to no lead, and is told what is for workers.

## 4. Whom an agent reports to

ono cannot see which agent calls `agents_create`. It goes by what the call names:

| The call has | It belongs to | It reports to |
|---|---|---|
| `role: "formalizer"` | The lead that spawns this role | That lead |
| `role` and `lead` | The lead that is named | That lead. So `research` can start a reviewer of its own, though `eng` spawns that role |
| `lead: "research"` | That lead | That lead |
| `supervisor`: the session that holds a lead of this project | That lead | That lead, and not that session alone |
| `supervisor`: another session | No lead | That session, as today |
| `supervisor: null` | No lead | Nobody, as today |
| none of these | No lead | The orchestrator, as today |

- **So a lead has to name the role, or itself.** Its instructions say so (section 6). If it forgets, the agent reports to the orchestrator until `agents_update` with `lead` puts it right. The same call turns the supervision for the lead on again after `agents_unsupervise`. Signals that wait already stay where they are.
- `supervisor` together with `role` of a spawned role, or with `lead`, is refused.
- `agents_update` with `lead` works for every agent but one that holds a lead, and with `null` it belongs to none. The supervision for its former lead of this project, or for this project's orchestrator, is replaced by the one for the new lead, or it would report to two. One for a session, or for another project's orchestrator, stays. Naming its own lead turns the supervision on again.
- **Neither `lead` nor `role` can be changed** for a session that has ended, is being deleted or parked, or in an archived project. A session that is being deleted has its roles only suspended, and has them again if that fails, so what it is stored to hold counts everywhere. As a supervisor it counts as the lead that it is.
- **Where two supervisions of one worker become one**, in a first team, a removal or when a supervisor ends, it hears whatever either heard. It lasts for one turn only if both would have ended with the same turn.
- `agents_supervise` stays what it is: one more session that hears of a worker. It does not change whom the worker belongs to.
- **This is about where reports go, and gives no right.** A wrong name sends reports to the wrong lead and lets nobody do more than today. So it needs no verified caller. Once `ono mcp` can say which session calls, a call from a lead's tab that names nothing can go to that lead by itself.
- An agent that a *spawned* agent starts belongs to no lead unless the call names one.
- Subagents inside a harness are not ono's agents. They report to the agent that started them, and ono does not count them.

**What the agent keeps.** `agents_wake`, `ono restart` and a park (RFD 0014) pass its lead and its role on. If the lead is gone when it is woken, it belongs to none. A move to another project ends that it belongs to a lead, and its supervision for the lead. It keeps its role (RFD 0021), so in a project that spawns the role it counts there: the move is refused with `role_full` if there is no room, and otherwise it belongs to the role's lead. Who was told of a stuck prompt to it is forgotten with a move, as today, also if it comes back.

**When a supervisor's session ends**, what it supervised moves to the worker's lead. If the worker belongs to none, it moves to the orchestrator of the supervisor's own project, as today. A supervisor in no project leaves it as it is, as today too, but a worker with a lead goes to that lead also then. If the worker holds a lead itself, it just goes, since the orchestrator hears of that worker's trouble anyway. Its waiting signals go the same way.

### A lead that is vacant

- Its team's signals, its prompts and its timers **wait for the next holder**. They do not go to the orchestrator, and the agents go on.
- **The orchestrator is told once**, five minutes after the role became vacant: which lead, since when, and how many of its agents are blocked or have failed. If the role is filled before that is read, the message goes. While the project is archived nobody is told, and the five minutes start again when it comes back. The report then names that time. `ono restart` waits for the tab's rest before it closes the tab, and asks for the new one right after, so its waiting time does not count. **A tab that never opened does not count as filling the role**, or each failed try of a restart would start the five minutes anew and tell the orchestrator again.
- A lead that nobody has held yet is not reported.
- If the vacant lead is the orchestrator's own, there is nobody to tell. That is so today.
- While the project is archived every lead is suspended: no clock runs, and nothing is sent. When it is back, each lead gets what waited for it, as the orchestrator does today.

### Prompts and timers

- A prompt to the session that holds a lead is stored for the role, as for the orchestrator today. `delivery: "turn"` stays for that session alone.
- It still names a session. So a vacant lead cannot be prompted, as with the orchestrator today. The inbox is the way to leave something for a role.
- `projects_timer_set` and `projects_timer_cancel` take an optional `lead`. Without it they mean the orchestrator, as today. Names are unique for each lead. The limit of 20 stays one for the project. A timer without `lead` is the orchestrator's and goes with that role when another lead is named. One with `lead` is that lead's and stays with it, also if it is the orchestrator's own.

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

- **The agent is told** the shared text, that for workers, and that of its role. If the text changes later, it is told again.
- **`max` counts every agent of the project that works as the role and has not ended**, whoever started it and whenever, also those that are still starting or being deleted. Parked ones do not count, since they have no process.
- **Nothing ends a finished agent by itself.** It keeps its place until it is deleted or parked, and parking is off today. So a lead has to delete an agent once nothing can come back to it, and its instructions say so.
- **At the maximum the call is refused** with `role_full`. The answer names the agents of this role and says which are idle. ono does not queue the call: an agent that waits unseen is worse than a lead that knows.
- The same `idempotencyKey` gets the first answer again, before anything is counted.
- `agents_wake` counts as a start, by what the team says at that moment. A prompt that reopens a parked agent does not, and neither does `ono restart`, which has closed the tab itself. So the number can be above `max` for a while. In an archived project nobody is woken, as nobody is started there.
- A lower `max` ends nobody.
- **`agents_update` with `role` counts like a start** if this project's team spawns the role: it is refused with `role_full`, and otherwise the agent belongs to the role's lead, unless the call names another. With `null` it stays with its lead.
- An agent that worked as the role before the team spawned it counts too, but stays with whom it reports to.
- `max` is a limit for one role. The limits of the machine and of the quota are not ono's, and stay above it.

`max: 1` is a way to have one lander at a time. **It does not make it the only one that can push to `main`.** Only Git's own permissions can.

## 6. What a lead is told

`onod` gives the orchestrator a contract today: delegate, do not poll, what the signals mean, when to set a timer (`context.rs`). Nearly all of that is about leading a team. So:

- Each lead gets that contract, with the project's duties only for the orchestrator.
- `ono-otp` puts a short list ahead of the lead's own text: the lead's name, its spawned roles with their `max`, and the names of the other leads. It also says to name `role` or `lead` with each start, and to delete an agent once nothing can come back to it, for an executor after its commit has landed. It is made from the stored team, so it cannot fall out of step with it.
- A lead is not told what is for workers. It gets no `report_status`, since nobody hears how its turns went.
- **All of it counts toward the 3,000 characters for roles** (RFD 0021), with 1,400 for the contract. If a change makes it too long, the change is refused, and the answer says by how much.

An assignment on the wire says `orchestrator` or `worker`. It gets a third value, `lead`, for an `onod` that says it knows `leads`. **`ono-otp` decides that when it sends, and not when it stores**, so an older `onod` that connects later is sent `worker`. What `onod` does for the orchestrator besides, it does for leads as well: compacting at 150,000 tokens, no park, and `ono restart`.

**With an `onod` that does not know it**, a lead has its text and the list, but not the contract. It is told to use `report_status`, which does no harm. And `ono restart` does not find it: it has to be woken with `agents_wake` and given the role again.

**`ono restart` means every lasting role** (decided by the user on 2026-12-31). New mods, MCP servers and versions concern all of them, not the orchestrator alone.

| Command | Restarts |
|---|---|
| `ono restart PROJECT` | Whoever holds a lead or another custom role of the project, and is open on this machine |
| `ono restart PROJECT --role NAME` | The holder of that role alone |
| `ono restart --all` | The same as the first, for each project. It replaces `--all-orchestrators` |

- **`ono-otp` makes the list**: which session holds which roles of which project, and which role is the orchestrator's. An assignment on the wire says only `worker` for a custom role. `onod` leaves out what is not open on its machine, and adds its own refusals. `onod` asks only an `ono-otp` that says in the hello that it knows the question, since an older one closes the connection.
- It is one approval with one password. It lists all sessions with their roles, and why one cannot be restarted. **The approval holds the sessions and the roles that were shown**, and is used once.
- **Right before each close `onod` asks again and compares the names.** Without an answer nothing is closed. Nor does a turn begin, which holds back mail, once the caller is gone. A session that holds none of the roles that were shown is not closed. With `--role NAME` only that role counts, so whoever has lost it is not closed, also with another role.
- `onod` works on one session at a time. A refusal does not stop the rest. **It closes no further session of a project until the last one is back**, or a person says to go on without it. That is looked at before each turn and again right before the close. A new session that ends before its turn is over is not back. The other projects of `--all` go on.
- **To go on without it is a new `ono restart`**: its list shows what is still down, and its approval covers going on. The note of the one that is down stays, and it is tried further.
  - `onod` works on one `ono restart` at a time. If the first one still waits for a session that is down, the new one takes its place, and the first one says so and closes nothing more. If it is in the middle of a turn, the new one waits for the end of that turn.
  - The approval covers what its list showed as down. One that went down after the list is waited for. One whose tab may still be closed is not shown as down.
  - A session that was restarted since the list was made is refused: the approval names the old one.
- **The orchestrator goes last in its own project**, also with `--all`, so that somebody hears if another lead does not come back. It is whoever is the orchestrator at that moment, looked at before each turn and before the close, and not who it was when the list was made. A session that becomes it while it waits goes to the end. Whoever holds none of the roles that were shown waits for nobody, and is refused at its turn. Otherwise the orchestrators of two projects could wait for each other for ever.
- A session with several roles is restarted once, only within the project that it was in, and gets back all that nobody else has by then. Not given back: a role that is gone or that the team spawns by now (the team counts as it is when the session comes back, not as the note names it), a second lead (section 2), a role that somebody took away meanwhile, and one whose text does not fit any more.
- **The answer says of each role where it is**: each that was shown and each that the session held when it was closed. "Not known" is said only if `ono-otp` did not answer. If the end of a tab is not reported in time: "still held by this session, its tab is closed, its end is not reported yet". A role that is vacant because its text does not fit is told apart from one that somebody took away. It names the commands to finish by hand: `projects_orchestrate` for the orchestrator's, `projects_role` for any other. RFD 0010, section 5, has only the first.
- **The caller.** The tab in which `ono` runs is refused, and the others go on. That goes by the `ono` that starts the restart, not only by the one that made the list. If `ono` goes away while `onod` waits, nothing more is closed. A session that is closed already is finished.
- Between the last question and the close, a handover cannot be seen. Then the session is closed and opened again without the role, and the answer says so.
- **Spawned agents are not restarted.** They go on, and what they report waits for their lead.
- It is so without a team as well: the orchestrator and the holders of custom roles.
- **With an older `ono-otp` nothing is restarted**, and `ono` says that `ono-worker` has to be updated first, since it cannot give the names. If it is replaced by an older one while a restart runs, no further tab is closed, and what is noted waits for the newer one.

**A restart that has begun is finished** (asked for by the user on 2026-12-31). The conversation, the waiting mail and the last holder of a role survive a failure today, but nothing goes on with the restart: it is only in the memory of `onod` (RFD 0010, section 7), the worker is asked for half a minute, and the tab is opened once. So a role can stay vacant until a person notices. Instead **`onod` keeps a note of it on its disk**. Only the `onod` of that machine can open the tab, so nobody else could go on anyway.

- **The note is written before the close is sent**, in one step with the last checks: the session, its project, and the roles that were shown. If it cannot be written, nothing is closed.
- **Once the session has ended and `ono-worker` knows it, `onod` asks `ono-otp` to restore it**, as today, and goes on asking after each start and each new connection. It makes no difference whether `ono` is still there.
- **To restore is one step in `ono-otp`, and asking again changes nothing.** It wakes the conversation, unless somebody has woken it already, and gives an open successor in the same project the roles that nobody else has and that fit. It goes by who held what last, and not by the note. A successor that never got a tab does not count, so it is tried again.
- **The note goes when `ono-otp` has answered and the successor has a tab**, whatever became of each role: the answer says that. It also goes if the session was deleted, or if somebody woke the conversation and it has ended again since.
- **If the tab surely did not open, it is tried again**, with growing pauses, and at once after a new connection. After three failures a person is told. It goes on every 15 minutes.
- **If it is not known whether a tab opened, it is not opened a second time**, since two tabs could go on with one conversation. `onod` settles that with the key of the open, as today, or a person does (`ono settle`). A person is told.
- **A tab that did open is not opened again**, whether somebody closed it, it crashed or the machine stopped. `onod` cannot always tell these apart. If it ends before the agent is ready, a person is told.
- An archived project opens nothing. A person is told, and it goes on when the project is back. If the transcript is gone, a person is told and the note goes, since nothing can be restored.
- **If Rex does not say whether it closed the tab**, the close can still come later. So the note stays until Rex answers, the session ends, Rex itself was started anew, or an hour has gone by. If the session ends in that time it is restored, also if a person closed it: one tab too many is better than one that is lost. After that hour, a person is told that nothing was closed.
- If the session ends between the note and the close, it is restored too.
- **To tell a person** is one message to the orchestrator, or if it is the one that is down, to another lead, and a line in `ono ls` and `ono doctor`. It is told once for each reason, so a new reason is told as well.
- **No wake and no restart opens a conversation that is open already.** That goes by every session of the same conversation, and not only by the direct successor as today. Those that went on with a session are not enough either: S is woken as A, A ends, S is woken again as B, and then a wake of A would open what B has open. A wake goes on from the newest one that had a tab. **So each session stores the first one of its conversation**, `Session.first?: string`, copied at each wake. `resumedFrom` alone does not do, since an erased session breaks the chain. A session without it, from before, is looked up through `resumedFrom` once, when the state is loaded. See the third fault below.
- `ono ls` shows each note, and `ono restart --forget SESSION` drops one. That opens and closes nothing.
- An older `onod` leaves the file alone. A newer one goes on with it by the same rules.

Two things remain. If the machine is off, nobody can open its tabs, and only the vacant role is seen (section 4). And if a tab opened, was closed by hand, and `onod` heard of neither, the key says that there is none, and it opens once more.

The first design kept the note in `ono-otp`. Then both had to agree on whether a close had been sent, could still come, or was dropped, and on who had closed the new tab. The review of its model showed that `onod` cannot know the last two.

Three faults of today have to go with it, all found by the model:

1. `restartable` answers `same` if the session holds any role. So one that hands over the orchestrator's role while `onod` waits, and keeps another, is closed all the same.
2. `restored` answers `new` without an error if the new session holds any role. So one of several that went to somebody else is not mentioned. The field `roles` has it right, but `onod` does not read it.
3. `agents_wake` and `ono restart` look only at the direct successor (`agents.ts`, `restart.ts`). If a session was woken twice in a row, a wake of the first one opens its conversation in a second tab, and a restart also gives that one the role. `onod` stops this only for Claude Code, and only once the other process is registered.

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

[leads.eng.spawns.executor]
max = 4
harness = "claude-code"
model = "opus"

[leads.eng.spawns.lander]
max = 1

[leads.research]

[leads.research.spawns.formalizer]
max = 2
```

The file has no texts: they are the account's (RFD 0021), and a role that the account does not have is an error. A custom role that is neither lead nor spawned need not be in it. The first real file is [`docs/teams/ono-sendai/team.toml`](../teams/ono-sendai/team.toml).

- Paths are relative to the file. It can lie anywhere. **In a public repository it must not hold private details.** ono puts it nowhere by itself.
- Unknown keys, a name that is used twice and an `orchestrator` that is no lead are errors, and each names its place in the file.
- The file has no holders. Who holds a lead is a fact of the running project, changed with `projects_role`.
- It has none of the project's three instruction texts (shared, for the orchestrator, for workers). They stay in `projects_update`, and `apply` leaves them alone.

| Command | Does |
|---|---|
| `ono team export PROJECT DIR` | Writes the file from the running project. **A plan made from that shows no change** |
| `ono team plan FILE` | Shows what `apply` would change, and everything that would be refused. Changes nothing |
| `ono team apply FILE` | Shows the plan, asks, and changes it |
| `ono team remove PROJECT` | Goes back to a project without a team (section 8) |

**`apply` is one step in `ono-otp`.** The command `projects_team_set` carries the whole team and the digest of the one that the plan was made from, without texts but with who the orchestrator's lead is. "No team" has a digest too. `projects_get` returns it. If it has changed since, the step is refused and the plan has to be made again. It does not cover holders, so the step looks again at everything that would be refused. **It judges by what is left after the whole step**, so a lead can go in the step that gives its spawned roles to another, once it has no agents. It checks itself that the orchestrator and the lead of each spawned role are leads, whatever sent it. A step that is refused changes nothing at all, last holders included. The directory's `revision` does not serve here: it rises with every session of the account that is started. Otherwise all of it holds, or none. So nobody sees half a team.

**The running project is what counts, not the file.** An agent can change the team with `projects_team_set`, and the next plan shows that as a difference. Nothing watches the file.

### The first team of a running project

In the same step, and in this order:

1. **The lead that is named as orchestrator goes to the present orchestrator** if nobody holds it. If nobody is the orchestrator, whoever holds that lead becomes it. If both are vacant, the last orchestrator becomes that lead's last holder, so that a restart that is under way still works.
2. **Another custom role that becomes a lead keeps its holder.** If that holder belonged to a lead, that ends, and so do its supervisions for that lead and for the orchestrator's role. The orchestrator hears of its trouble, as section 3 says. A supervision that somebody made for one session by name stays, also if that is the orchestrator's: `agents_unsupervise` ends it. A role that is vacant and has a last holder counts as vacant from this step on. The default supervision of the present orchestrator goes too, or it would wake the next one.
3. **An agent that was supervised by the session of a lead now belongs to that lead.** Its supervision becomes one for the lead, with its options, with what that session was told, and with its waiting report. One for the orchestrator goes, since it was there by default, and the lead's hears from then on what either heard (section 4). Otherwise nobody would hear of an agent whose new lead had asked for one turn only. Holders of leads are left out of this: no lead belongs to another.
4. All other agents belong to no lead and go on reporting to the orchestrator.
5. Prompts that wait for one of these sessions stay for that session. New ones are for the role.

It is refused in an archived project, as `projects_role` is, and with the names if

- the present orchestrator and the holder of the lead that is named are two sessions,
- one session would have two leads, or
- an agent is supervised by the sessions of two leads. `agents_unsupervise` settles that first.

**These hold for every step, not only the first**: a role that the account does not have is refused, since it can have been removed after the plan was made. So is a new lead while an open agent of the project works as that role, or if its holder holds another lead or would hold two.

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
| A spawned role goes to another lead | From the next start on. Whoever runs goes on reporting to the lead that it was started for |
| A spawned role is removed | From the next start on it is a role like any other. Whoever works as it goes on, with its lead |
| A lead is removed, or becomes a plain custom role | Refused while it is held or suspended, has spawned roles after the step, has agents that have not ended, is the orchestrator's, has anything waiting for it, a running timer included, or is needed by an open task (RFD 0017) |
| A fixed role, or one of the account that the team did not name, becomes a spawned one | Refused while it is held or suspended, or while an open task needs it. Its session has to give it up first. Its last holder is forgotten, or a restart would give back a role that nobody can hold |

**`apply` never closes a tab.**

### Who may apply

Today anybody with the account's token can change roles and texts, so `projects_team_set` is open to the same callers. When RFD 0018's A2 is turned on, naming the orchestrator's lead and removing a lead follow its rule: the orchestrator or the user. Otherwise this command would be a way around it. For `ono team apply` the user's word is then an administrator's password, as for `ono restart`, since an agent can run `ono` too.

## 8. The model, versions and the order of work

### To be checked in Spock, before code

A new spec, with two leads, one spawned role each and four sessions:

- (a) An agent that belongs to a lead reports to whoever holds it, and to nobody else unless they asked.
- (b) An agent that belongs to no lead and names no supervisor reports to the orchestrator.
- (c) No signal is lost or told twice to one session through a handover, a vacancy, a restart, an archived project, a move.
- (d) Whoever holds the orchestrator's lead is told that it is the orchestrator, and nobody else is.
- (e) No lead hears of its own turns.
- (f) Of each stuck prompt somebody hears who is not its reader, unless it is the orchestrator's own or the role that would hear of it is vacant.
- (g) No start and no wake goes above `max`.
- (h) `apply` does all or nothing. A plan from an older team changes nothing.
- (i) The first team moves no holder. Every agent that a role heard of is still heard of by the role that sections 3 and 4 name.
- (j) The orchestrator is told of each vacancy that lasts, at most once.
- (k) After `ono team remove` no lead target is left, no prompt is typed into a second tab, and each former lead is supervised by the orchestrator, unless `agents_unsupervise` ended it.
- (l) A project without a team behaves as today.
- (m) No session has two leads, and none that has one belongs to another.
- (n) After another lead is named as orchestrator, (a) to (f) hold, and nobody was told anything twice.
- (o) A rollback to the release that knows teams but makes none, and back, changes nothing for anybody. After a removal nothing is stored that code without this RFD would misread.

Each gets a control that breaks without its rule. At least these: the reports of a vacant lead go to the orchestrator; the orchestrator is stored apart and a restart gives back one of the two; a session that is named as supervisor is stored in place of its lead; a prompt for a role is never reported as stuck; `max` does not count agents that are starting; `apply` ignores the digest; an attempt that is out is given to somebody else by `remove`; a restart gives a second lead; the trouble of leads is a stored supervision, and stays as it was when the orchestrator changes; a removal leaves former leads without a supervision. Every rule is then driven against the code.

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

Decided by the user on 2026-12-31: what is new is first understood and only then used (RFD 0021, section 6).

- RFD 0021 comes first, and a team can only be made once its new limits hold, so that lengths are counted as section 3 says.
- Steps 1 and 3 deploy `ono-worker` alone. Step 2 deploys `ono-worker` first and `onod` after it.
- **Each of steps 1 and 3 is two releases.** The first one knows and obeys everything that can be stored, and refuses to store it by a setting: a team in step 1, `spawns` in step 3. The second one turns the setting on. So step 1 needs to know nothing of `spawns`: step 3 goes back to its own first release. That one obeys the `spawns` that it finds in everything: who a start with `role` belongs to, `max` at each start, wake, move and change of role, no holder and no task for such a role, and no removal of a lead that spawns one. It only refuses to add or change one.
- **A rollback goes one release back, and nobody notices** but whoever wants to change a team.
- `crates/ono-handoff` reads `orchestrator` and `roleBindings`, which keep their meaning.
- **It goes no further while a project has a team.** Older code cannot read a lead's target: it would leave its mail unread, and type a prompt again that was typed already. So before that the setting is turned off and the team is removed from each project, with `ono team remove` or `projects_team_set` with `team: null`. The runbook begins with a look whether any project has one. Whoever goes back without it gets no promise. The removal is one step:
  - Leads become plain custom roles with their texts and holders, and the orchestrator stays who it is.
  - **Each former lead's holder but the orchestrator gets the supervision for the orchestrator that every worker has by default.** None was stored while there was a team.
  - If nobody is the orchestrator, the last holder of its lead becomes the orchestrator's last holder too, unless there is one. Otherwise a restart would give back the lead alone.
  - Supervisions, waiting signals and timers of leads become the orchestrator's. A timer's note names the lead that it was for. If the orchestrator has a timer of the same name, that one keeps it, and the other gets the lead's name added, and a number if that is taken too. A signal about its new reader is dropped, and so is one of a silence or a stuck prompt that the orchestrator was told of already. A report of a vacancy goes.
  - No session belongs to a lead any more. What was told of prompts that wait or are stuck is kept for the orchestrator.
  - Prompts for the orchestrator's lead become the orchestrator's, whether they wait or are on their way.
  - For each prompt or fired timer of another lead, decide **once per project and message** from the state immediately before removal. If a person still has to say whether a session got it, it becomes that session's, even if another send is newer. Otherwise, of the sends still out, use the session of the latest send. Compare original `attemptOrder`, using the original `startedAt` for comparable old rows without an order. A Busy retry, a reply and the order of rows do not establish send order. Check for conflicting origins, multiple live decisions or an indeterminate winner before enabling writes. Do not guess a reader.
  - Only if neither remains is it waiting without an attempt. A waiting prompt becomes one for the lead's present holder. A waiting timer's message becomes the orchestrator's, as the timers do. The orchestrator's own lead follows the orchestrator instead, including fired timers. Existing session addresses stay put. Reserve names for fired messages too, even those represented only by attempts, so a new timer of the orchestrator cannot withdraw one.
  - Rewrite the address of every copy together, including the queue, sends and unconfirmed copy. Keep the original keys, orders and host holds. Removal itself neither sends a second copy nor answers a question. An outstanding send to a different session stays for receipt bookkeeping only. Never retry it there. Confirm a taken receipt there as usual, retaining any link on its attempt, without completing the message. Busy or refusal cannot select a reader. Abandonment there retires only that key and releases its hold. A late receipt there has no delivery effect.
  - A valid taken receipt for the selected session, even late during a retry, finishes the message and retires the other copies. Clear any live question and release a different outstanding decision hold. A human answer needs the exact live key. Read finishes the message. Resend or release consumes the question once and returns the message only to its selected address under the usual archive, seen and tab gates. A stale answer cannot reopen it. After completion only protocol acknowledgements and cleanup remain.

    For example, send to A, hand over to B, send to B, then hand back to A. If B took it while B was current, it is over. If B reports taking it after the return while A is current, that report cannot complete it. If A's first send is now unconfirmed, removal preserves A's question. Choosing B by order alone would let B finish it while a person could still requeue it through A. This rule prevents another Worker delivery from that race. It cannot undo a paste. If A's question was already released before removal and only B's send remains, B wins. A late report from A then cannot settle B's message.
  - It is never refused for a length: what is for workers fits anyway.
  - It is allowed in an archived project, so that a rollback can always be prepared.
  - It is refused while prompts without an attempt wait for a vacant lead other than the orchestrator's, and names them: they have to be cancelled, or the lead filled.
  - Templates are dropped, so export the team first. Their agents go on, still work as their role and are told its text. They belong to no lead any more, and are told again.
- After that nothing is left that older code does not know. The team is applied again later.

### Checking removal against stored state

Exercise timer creation, firing, handover and removal together. Use the real Worker command and reload the SQLite store and Machine after every input. Start with a team, set and fire a timer for another lead, send to A then B (orders 74000 and 76000), return to A and abandon A's key. Verify A unresolved, B in flight and no queue copy. Remove with the current digest. Check both persisted addresses, keys and order, then B taken, each human answer separately, and both ready events. Require no new send for read and exactly one eligible retry to A for resend or release. Reject the pooled maximum by observing the extra delivery to B. Check early completion, both orders of the mixed case, late receipts, stale settlement and a second message independently. Test comparable legacy orders with two in-flight sends separately.

Keep this replay with producer provenance, normalized name collisions, protected attempts, count limits and atomic removal. Verify refusal and interrupted writes leave storage and effects unchanged. Repeat the selection cases separately for prompts before relying on generic removal for them.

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
