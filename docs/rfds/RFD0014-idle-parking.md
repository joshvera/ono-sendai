# RFD 0014: the tab of a worker that is done is closed

- Status: accepted after five reviews, with a clock of an hour. **Revised on 2026-12-30: now the worker's own `done` starts a park.** The revision was approved after a review by another model. Of the lanes (section 13), lane 1 is on `main`, and lane 3 is being built and not touched by the revision
- Date: 2026-12-30
- Models include [`specs/idle-parking.spock`](../../specs/idle-parking.spock) (one worker, its tabs, `onod` and `ono-otp`), [`specs/idle-parking-clock.spock`](../../specs/idle-parking-clock.spock) (the delay, several workers on one host), [`specs/idle-parking-upkeep.spock`](../../specs/idle-parking-upkeep.spock) (what the rest of `ono-otp` goes by meanwhile) and [`specs/idle-parking-recovery.spock`](../../specs/idle-parking-recovery.spock) (what must survive a reload, reconnect or rollback)
- Measurements: [2026-12-29-idle-parking-probes.md](../research/2026-12-29-idle-parking-probes.md)
- Builds on [RFD 0010](RFD0010-restart.md) (closing a tab at rest) and [RFD 0013](RFD0013-report-status.md) (a worker's report), and changes one sentence of [RFD 0001](RFD0001-ono-sendai-architecture.md), "Ending and reopening"
- It was RFD 0013 at first, a number that `main` now uses for a worker's report. Section 10 answers each finding of the reviews, section 11 says what was cut

## Summary

A worker that has finished keeps a tab and a process of about 250 MB for as long as nobody closes it. This closes the tab a few minutes after the worker has said that it is done, and opens a new one on the same conversation when somebody sends the worker a prompt.

1. **The worker keeps its ID, its project, its role and its supervisions.** It is shown as `parked`.
2. **`onod` knows nothing of parked workers.** It gets an ordinary new session for each tab, as it does for `agents_wake` today. Only `ono-otp` knows that several tabs, one after the other, are one worker.
3. **Only a worker that has said `done` is parked**, and only if everything that ono can see agrees: its last turn completed, asked nothing and came from an ono prompt, everybody who was to hear of the result has it, and nothing runs, waits or is scheduled.
4. **What is hard to carry over is a reason not to park.** That goes for a model, an effort, a directory or a permission that was chosen in the tab, and for a conversation about which Claude Code would ask a question at the resume.
5. **A failed resume fails the prompts that wait, tells the orchestrator, and leaves the worker parked.**

The first version is for Claude Code only, and is off until a project turns it on.

### What the revision changes

The user's reason: a tab should close because its part of the task is done, and not because a sweep found it idle.

| | Before | Now |
|---|---|---|
| What starts a park | An hour in which nothing stood in the way | The worker's `done` for its last turn, and five minutes in which nothing stands in the way |
| A worker that reports nothing | Parked | **Stays open** |
| After a refusal by `onod` | Another try after an hour | The same |
| Setting of the project | `parkAfterMinutes`, a number | `parkWhenDone`, yes or no |

**It is a small change, and the checks stay.** One row of section 2 gets stricter, and the clock gets shorter. The rules of sections 1, 4, 5 and 7 are as they were. What `onod` is asked and what it answers did not change. `done` is a claim by a model, made before its turn is over. It says what no check could: that the work is finished. It does not say that a job has ended or that somebody has read the result, so it replaces no check.

**It needs what is not there yet: today no worker can report** (section 2). Until lanes 5 and 6 of RFD 0013 are in use, nothing is parked.

**Is it worth building? Yes, if workers do say `done`.** Of 240 ono workers of the last seven days, 166 (69%) pass every check that their transcripts allow. That is an upper bound, and the share that would have said `done` comes off it. Nobody has measured that share. Lane 6 of RFD 0013 counts it, and that count decides whether this is worth turning on.

**What it does not promise:** that a tab is never closed while a person looks at it or has typed into it. Rex cannot tell (probes, section 5). The user has accepted that. With five minutes it is more likely to be seen than with an hour.

## 1. The worker's ID belongs to `ono-otp`

A worker is one entry in `ono-otp`, and each of its tabs is a session of `onod`. The version before compared this with a session of `onod` that outlives its tab. The second review agrees with the choice: `onod` has nothing open that a restart, a lost Rex or a downgrade could end.

All six new `Session` fields are optional. `upgrade` fills in what the surviving rows establish.

| Field | What it is |
|---|---|
| `tabs` | The `onod` session of each tab, oldest first. The last one is the current one. Absent: one, with the worker's own ID |
| `compute` | `parking`, `parked` or `resuming`. Absent: it has a tab, called `attached` here |
| `done` | The finished turn, its prompt and receipt status, and the event numbers that still make it eligible (sections 2 and 8) |
| `opening` | Of a worker that was created with a prompt: its first turn, which has that prompt (section 2) |
| `parkAt` | When to ask for a park, if nothing comes between (section 3) |
| `resumeRoot` | Earliest known worker ID on a resumed conversation (section 7) |

**Inside `ono-otp` everything is keyed by the worker. Tabs are translated in two places of `transition`:** the input on its way in, the effects on their way out. No rule in between knows of tabs. Whatever `onod` says, hears or shows names a tab, also in `ono ls`, `ono settle` and `ono restart`.

**A name does not say which of the two it is.** The worker's ID is also the name of its first tab, which is an older tab after the first resume. So who can say an input decides whether it is translated, never the name in it.

- **In: only what nobody but a host says.** Those are events, replies, `unresolved` and the reports. What they say of the current tab is about the worker, also in the lists that a host sends when it connects. What they say of an older one changes nothing, and still gets the answer that stops `onod` from repeating it: `ack_event`, `confirm` or `ack_unresolved`, and for a rename a `name` with the label and the count that it came with. So the old tab keeps what a person called it, and the worker keeps its own name. The current tab is the last on the list, also of a worker that is parked or has ended.
- **A command, `settle`, `clear` and `restart` name the worker, and `transition` never translates them.** MCP says commands, and the web says `settle` and `clear`, all with the worker's ID. If that were taken for a tab, nobody could settle a prompt in doubt of a resumed worker at the web, and its tab takes nothing more until somebody does.
- **A host says `settle` and `restart` as well, with a tab. Then `ono-worker` translates before it calls `transition`:** in `ask_unresolved` and `decide` for `ono settle`, and in `restart` for `ono restart`, which also reads the state beside `transition`. Its answer names the tab again, also in each prompt of `unresolved_list`. Of an older tab it answers as of a session that is not there.
- **`ono adopt` names a tab too,** and `ono-worker` answers of an older one that there is no such agent, before it makes a command of it. The first tab has the worker's ID, so that command would be about the live worker.
- **Out.** Each effect names the current tab. The refusal of an event names the tab that the event did.
- **A host command is stored under its worker, with the tabs that it names.** Those are its own and the ones in `resumedFrom` and `splitWith`. They are set when it is first sent and never again, so a repeat says the same, whatever has become of the list. The stored command gets one optional field, `worker`. Absent: its `session`. So `hostResult`, `eraseEnded` and the question of section 2 find a worker's commands as today.
- **The answer to a command is found by its request, never by its tab.** It counts if it names the tab that the command was sent with, and is then about the command's worker, also if that tab is off the list by then. That happens: a delete that waits behind an open which fails names a tab that never was. `onod` says `ok` of a session that it does not know, and that answer takes the command away and erases the worker if that was asked, as it does today after a failed `agents_create`.
- **What belongs to a tab starts anew with the next one:** the event sequence, the open turn, blocks, subagents, silence, the count of taken renames, doubts, holds, refusals and stops. So do `done`, `opening` and `parkAt`: `report` stays, and with the old `done` beside it a worker that was only woken would count as finished, and `onod` would be asked for a park every hour. `lastTurn` and `activeSince` are numbers in that sequence and go with it: left alone, `unresolvedView` compares the old tab's `lastTurn` with a sequence that starts at 0 again, and says of a prompt in doubt that a turn has run since. So do `unexplained` and the worker's entries in `failedClears`, `pendingSettles`, `pendingClears`, `pendingConfirmations`, `unplaced`, `origins` and `endedTurns`.
- **Composer state belongs to a tab.** Ending it discards refusals, holds, clears and stops. A late `clear_failed` or gate report cannot recreate them. `upgrade` cleans up old rows for ended and parked workers.
- **A tab whose open has failed is taken off the list again.** `onod` writes down a session only once its tab exists, so nothing can ever come from that one. A tab that opened and ended at once stays on the list, since its events have to be answered.
- **`ono-worker` asks one helper, `workerOf(state, tab)`,** wherever a host asks about a session: `#settle`, `#restart` and the answer to `ask_unresolved`. Three places need the owner of an older tab as well (`ownerOf`): `#hear`, so that no other host can speak of it, `#carryOut`, so that its rename is answered, and `#adopt`, to say that it is not there. `#history` gets the worker's ID and goes through `tabs` itself. Two places have to change that the helper does not reach:
  - **`#hostAnswer` finds the command under the worker** (`worker ?? session`) **and takes the answer that names the tab the command was sent with** (`pending.session`). Its listener gets the host's message as it came (`Machine#apply`), with the tab in it. Compared with the worker's ID, as today, every answer about a later tab is missed, the command is gone when it looks again, and `agents_wake`, `agents_delete` and `agents_configure` report the error that is meant for an adoption although they worked.
  - **`#carryOut` sends a `confirm` to whoever said what it confirms** (`from`), as it does with `ack_event` and `ack_unresolved`. Today it looks for the session's host (`toSession`). A `confirm` about an older tab finds none there, and `onod` says `taken_late` again on every connection.

**Turn IDs stay as they are,** `<tab>:<number>`. The tab is in them, so two turns never share one. A supervision message shows the number for turns of the first tab, and the whole ID for later ones. `agents_history` takes both. That is what the code does today with an ID that does not begin with the worker's, so nothing changes.

**`agents_history` of a whole worker pages over its tabs**, in `ono-worker`. `onod` gives each session only its own part of the transcript, from where the file ended when the tab opened, so nothing comes twice. What a person wrote in between, with `claude --resume` by hand, is in no part, as today. The cursor gets the tab's place in front, and a page never spans two tabs. `onod`'s own cursor holds the session, the end and the turn, and is stale in a read with others. Where one tab is done and the next one has not been read, there is none of `onod`'s, so `ono-worker` writes one that names the next tab and the end, and takes it back only in a read of the same two, without a turn. **With one tab a cursor goes to `onod` and back as it is,** whatever it says. The place counts against the longest cursor that is taken (`LONGEST_CURSOR`). A page from the end that lands on a tab with nothing in it yet goes back to the tab before, and is not empty. A single turn is asked of the tab that its ID names, which has to be one of the worker's.

## 2. When a worker could be parked

`ono-otp` asks one question at the end of every transition: **could this worker be parked now?** It could if all of these hold. What is not known counts as no.

| | |
|---|---|
| It has finished | Its last turn ended `completed`, with no question and no subagents. That sets `done`. Any later turn event, `continued`, `blocked` or `gap` removes it. An unknown number of subagents is not none: that is what `onod` says of a turn that ended while it could not see the tab |
| **It said that it is done** | Its `report` is about that turn and says `done`. No report counts as no, and so does one about an earlier turn: a report stays when the next turn begins |
| The turn was ono's | A prompt of `agents_prompt` is linked to it, also if the link comes later, or it is the `opening` one. 47% of the workers of the last week had finished with that one. A turn that a person, a cron or a wake began does not count. `origins` forgets a turn that ends with no subagents, so `done` says whether one was there (`prompted`), when the turn ends and again at a later `turn_linked` |
| The result was read | Whoever was to be told has it: at least one wake that named the turn was confirmed (`wakes.settle`), and no signal about the worker still waits in `mailbox` or `retained`. **So a quiet or unsupervised result is never read, and such a worker stays open** |
| The tab is at rest | `ready`, no open turn, no block, no subagents awaited |
| Nothing is under way | No mail to it waits, is on its way or is undecided. No host command, settle, clear, confirmation, stop, hold or refusal is open |
| Nobody reports to it | No worker that has not ended is supervised by it. A signal cannot fail and tell its sender, as a prompt can, so only prompts may wait for a parked worker |
| Nobody sits beside it | It was not opened as a split of a live session, and no live one as a split of it |
| It needs no tab | It is a Claude Code worker in a project, not the orchestrator, not adopted (that tab is a person's shell) and not archived |
| The host can do it | It is online, and its `onod` has the feature `park` |
| The project wants it | `parkWhenDone` is on |

### What `done` does not replace

Each check was looked at again, with a worker that has said `done`.

| Check | Why it stays |
|---|---|
| Completed, no question, no subagents | The report comes before the end of the turn. After it the agent can still ask, fail or leave a subagent running |
| An ono prompt began the turn | A worker reports in every turn, also in one that a person typed, and that person may still sit there. A wakeup's turn looks the same to ono, so a worker that polls and then finishes stays open |
| The result was read | The worker cannot know that. A result that nobody has read is best kept where a person can see it |
| Jobs, crons, wakeups | A forgotten server or cron is what a worker does not think of when it says `done` |
| Unsent text, a choice in the tab, a split | The worker knows nothing of them |
| Nobody reports to it | A lead can be done while a helper is not |
| The size of the conversation | It is about what the resume asks (section 6) |

**One check is gone:** that the worker reported no trouble. Only `done` counts now, so `blocked` and `failed` need no rule. Before, a turn without a report was enough. In the model the workers that asked, failed or were prompted by a person have all said `done`, and each of those checks still has a control that fails without it.

### How a worker comes to say `done`

**Today none can.** `onod` and `ono mcp` take reports (lane 3 of RFD 0013), and `ono-otp` keeps the last one. But no harness starts `ono mcp`: `claude.rs` passes no `--mcp-config`, the assignment does not name the tool, and `onod` refuses every report while its worker does not say `reports`, which is not in `KNOWN` (`host.ts`).

| After lanes 5 and 6 of RFD 0013 | Has the tool | Can be parked |
|---|---|---|
| Claude Code in a tab that `onod` opened or resumed since | yes | yes |
| Claude Code in a tab from before | no, until `onod` resumes it | no |
| `agy` | yes | no, as before (section 12) |
| Codex, Pi | no | no |
| Adopted, or the orchestrator | no | no |

**The assignment tells it.** RFD 0013 has the line, and lane 6 writes it. It needs one more sentence, since `done` now does something: "`done` means that your part is finished and that you wait for nothing. If you end a turn only to go on later by yourself, for example at a wakeup, do not report." Such a turn is told as a plain completion, as today. The line does not say that the tab closes: nothing is asked of the worker for that.

**Nobody reminds a worker that has not reported.** It stays open, as today.

**Who else could say it for the worker?** A subagent of Claude Code can, since `onod` cannot tell the two apart (RFD 0013, section 1), and so can a file that talks the worker into it. Then a worker is parked that did not say so itself. All other checks still hold, so it has finished its turn, its result was read, and the next prompt brings it back.

### Should a supervisor be able to release a worker?

**Not in the first version.** A tool `agents_release` could stand in for the word `done`, and for a result that was fetched without a wake. It would help quiet workers and those that never report. But:

- An orchestrator would have to think of it for each worker, in a turn of its own. It can close a tab today, with `agents_delete`, and the tabs stay open all the same.
- It would replace no other check, so a released worker can stay open just as one that is done.
- It can come later without a change to `onod` or to anything that is stored: it is one more way to a yes in the table above.

It is worth it if the count of lane 6 shows many finished workers that say nothing.

## 3. The delay

**`parkAt` is set to five minutes from now when the answer becomes yes, and removed when it becomes no.** So the delay counts from the last thing that stood in the way. That is usually the wake that tells the orchestrator of the result, and not the report: whoever has read it gets five minutes to send something. There is no separate rule for a helper that ends, a host that connects or a setting that is turned on.

- **`parkWhenDone`** belongs to the project: yes or no, and no is the default in this version. The five minutes and the hour below are constants.
- **After every transition `ono-otp` asks for a park** of the worker that is due the longest, if there is one and no other park on that host is open. On 27 December 2026, 32 closes at once stopped a machine ([`specs/many-closed.spock`](../../specs/many-closed.spock)).
- **After a refusal `parkAt` is an hour from now.** Most reasons do not go away in five minutes, and a look reads the tab's part of the transcript. But some do go away: a draft is sent, and a large conversation is compacted at minute 54 (section 6). So there is another try. The others get their turn meanwhile. If anything happens to the worker before that, `parkAt` is removed and set anew, as always.
- **An alarm is set only for a moment in the future.** Whoever is overdue waits for the answer to another park, and that is a transition too.

**Why five minutes?** The delay is there so that a quick follow-up does not close a tab and open it again. In seven days, 250 workers had 670 pauses before a next prompt (probes, section 7):

| Delay | 3 min | **5 min** | 10 min | 15 min | 30 min | 60 min |
|---|---|---|---|---|---|---|
| Pauses that would have closed and reopened the tab | 275 | **241** | 187 | 154 | 113 | 70 |

These are upper bounds: they count from the end of the turn, and as if each worker had said `done`. No value stands out. **So with five minutes a review of twenty minutes usually finds the worker parked, and its findings open a new tab.** What that costs:

- **Little of the quota within the hour.** 8 of 9 real resumes within an hour read 95% or more of their context from the prompt cache, as an open tab does.
- **More after the hour, for some.** An open tab from 200,000 tokens is compacted at minute 54. One that was parked before that keeps the whole conversation, and a later resume reads all of it again. That is 16 of the 670 pauses. In return the worker still knows the details that the findings are about.
- The start of a process, and the tab's place and scrollback, each time (section 12).

Against that stand the 219 workers that got no further prompt. Each can give back its tab and its process up to 55 minutes sooner, except the 48 that are too large at first (section 6). If the reopenings annoy, 10 or 15 minutes is a change of one constant. No safety rests on it: `idle-parking.spock` knows no delay, and lets a park come as soon as section 2 says yes.

**What got simpler, and what did not.** The number in the project's settings is gone, and with it the case that a lower one makes several workers due at once. The rest of the clock stays: a delay needs a moment, an alarm, one park at a time and an order. That `ono-otp` looks after every transition and not only at alarms looked as if it could go too. The model says no: if something happens to one worker just before the alarm, the alarm is set anew, and another that was due is forgotten (`only_alarms_and_answers_look`).

**It is not a sweep, and was none before.** Nothing looks through tabs at intervals. A worker says `done`, its result is read, and that sets one time for this one worker.

**Accepted:** a park that has no answer yet is sent again when its host is back. So right after a laptop wakes up, one tab per host can close if it is still at rest. The witness `a_park_outlasts_a_break` shows it.

## 4. The park, in `onod`

`agents_park` names the tab and `after`, the last event of it that `ono-otp` had heard. It and the feature `park` are all that is new between the two. `onod` keeps nothing about a park. It only remembers one more thing in its log: the last `Stop` that left nothing behind.

**Only a `Stop` says that no wakeup and no cron is set, and it says so of one moment.** `session_crons` is what the process has when the hook runs. The agent stops more than once in a turn: beside a job that it started, and whenever another hook tells it to go on. What it does after a `Stop` can set a wakeup, and `onod` need not hear of that. So every `Stop` of the tab's own agent that `onod` hears in time erases the entry, and writes a new one only if the first two of these hold. A look takes the entry only if all four do. Otherwise there is none, and none counts as yes.

1. **The `Stop` left nothing behind.** `session_crons` and `background_tasks` are both there, and both are empty lists. A job that still runs means that the turn is not over, and a helper among the jobs can set a cron while the agent rests.
2. **Its turn is the one that ended last.** That is the turn that is open and in sight when the hook comes, as `Log::stopped` finds it today for the cause of a failure. Without one the `Stop` writes nothing. The end of any other turn erases the entry, so `onod` needs no record of which turn ended last.
3. **The agent has written nothing since.** `onod` writes down where the transcript ended when the hook came, which it notes at every hook today (`Sighting`). A look reads this tab's part of the transcript on from there, and an entry of type `assistant` is a reason. So is a part that it cannot read, and one that has no such entry before that place: then its entries are not named as `onod` thinks, and it could not see a later one either. The reply that a `Stop` ends is in the file when the hook runs (14 of 14, probes, section 6), so this does not keep every tab open.
4. **The tab still has that conversation.** The entry names the one that the `Stop` named. A person can switch the tab to another one with `/resume`, and its crons come back with it.

**Part 3 is the one that holds when `onod` hears nothing.** A `Stop` that comes after `ono hook` has given up is dropped (`late_hook`), and one that `ono hook` cannot deliver never comes. Some work has no hook at all: after a `Stop`, another `Stop` hook can tell the agent to go on, and a prompt that Claude Code kept during the turn goes in without a second `UserPromptSubmit` (`queued` in `delivery/mod.rs`). `onod` can be down, or be an older one, while the agent works. In each case the reply is in the transcript. A compaction adds none: of 150 in the transcripts of this machine's ono-sendai checkouts, each wrote its summary as an entry of type `user`, and none of the 25 that came at rest was followed by a reply before the next prompt (probes, section 6).

**Part 2 stays beside it, as the one that does not rest on an undocumented file.** The model reaches the same states without it, because there every reply is in the transcript that is read. It is needed where one is not: a turn in another conversation, after `/resume` there and back, writes to another file.

**Only a `Stop` that is heard in time writes an entry.** `ono hook` waits 3 seconds for its answer and Claude Code waits 10 for the hook, so the agent has not gone on yet, and the place is the one that the list is about. What an older `onod` wrote is no permission. `left_running`, which does this for `agy`'s jobs, has no turn and is not changed here.

| What `onod` does not know, or knows too late | What keeps the tab open |
|---|---|
| No `Stop` of this tab has come. A resume brings crons back, and its `SessionStart` has no list | No entry |
| The `Stop` has no `session_crons`, as after a failed or interrupted turn, or no `background_tasks` | Part 1: only two empty lists write an entry |
| The agent rests beside a job, goes on in the same turn and sets a wakeup, and its next `Stop` comes too late (the fourth review) | Part 1 for the first `Stop`, and part 3 |
| A job sets a cron while the agent rests, and the turn ends without another `Stop` | Part 1 |
| The agent goes on after a `Stop` that left nothing behind, and no hook says so | Part 3 |
| A later turn sets a wakeup, and its `Stop` is late or lost (the third review) | Parts 2 and 3 |
| A `Stop` comes late, after its turn has ended, or while the tab is out of sight | It writes no entry. If `ono hook` still waits, it erases the one before. If not, it is dropped, and the one before fails part 3 |
| `onod` was down, or an older one ran, while the agent worked | Part 3. Neither writes an entry |
| The hook of a subagent, or of another agent in the tab | Refused as today (`Foreign`, `Nested`), so it writes nothing |
| The tab was switched to another conversation | Part 4. After a turn there and a switch back, part 2 |
| A durable cron, which no `Stop` lists | The file, read at each look |
| The file, the transcript or the place in it cannot be read | A reason, as below |
| A wakeup that Esc cancelled, or a cron that has run out, is still listed | The tab stays open, which is accepted (section 12) |

`onod` looks twice, a second apart, the second time right before the close. A look is that of RFD 0010 (`look`, `hear` and `known` in `restarted.rs`). The first look and the second of waiting are in `daemon/restart.rs` today and become a helper that both use. **A look refuses, and `ono-otp` hears the reason, if there is any of these:**

| | Why |
|---|---|
| An event newer than `after` | A person can have typed a whole turn that `ono-otp` has not heard of yet |
| Whatever stops `ono restart` | A turn, a question, a job, a subagent, a composer that is not clearly empty, a conversation in the background, no conversation, the folder, the program or the hooks gone |
| A wakeup or a cron: no entry says that the last turn left none (above), or `<cwd>/.claude/scheduled_tasks.json` has a task | A wakeup is lost for good, and a cron does not fire while the tab is closed. The file has the durable ones, which `Stop` never lists |
| `/model`, `/effort`, `/add-dir`, or a permission granted for the session, in this tab's part of the transcript | The resume would fall back to ono's flags, or lose the directory or the permission |
| The file `precompact.json` in the folder beside the transcript, or a context of 300,000 tokens or more: that of the last reply, or `postTokens` of a compaction after it | The resume could ask a question (section 6) |
| No transcript, or one of these files is there and cannot be read | What is not known counts as a reason |

**Only a look that finds the tab can refuse.** This is what the version before had wrong. While a tab is out of sight, `onod` cannot tell whether it was closed or moved.

| What happens | `onod` | `ono-otp` |
|---|---|---|
| A look refuses | `failed`, with the reason | `attached`, and the next try is in an hour |
| The tab is out of sight or cannot be read, or Rex does not answer | Says nothing and looks again later | Stays `parking` |
| It is found again | Says `ready`, as today. That is newer than `after`, so the next look refuses | As in the first row |
| Rex closes the tab | `ok`, and `ended` by the usual rules | Stays `parking` until **`ended`**. The resume needs an old session that has ended |
| The close gets no answer, or `not_found` | Looks for the tab. **It never repeats a close without a look.** Found: `failed`. Gone: `ended` | |
| The session has ended already, or is unknown | `ok` | `ended` has come, or is on its way |

**`ended` makes the worker `parked`, whatever the reason:** also `crashed` after a restart of `onod`, and also if a person closed the tab at that moment. Nobody is told, since nothing was lost. If the worker is no longer finished by then, because a turn has begun, it is an ordinary end, and its supervisors hear of it as today.

**A park takes no hold and says no event of its own.** `ono-otp` is the only one that sends prompts, and it sends none to a worker that is `parking`. The hold of `ono restart` would do harm here: it says `ready` when it is let go, which undoes a park after a downgrade (control `a_look_that_is_over_says_ready`). A park and an `ono restart` of the same session refuse each other.

**If `onod` was replaced by one without `park` meanwhile,** the command is dropped and the worker stays `parking`, without a timer. The older `onod` either says that the tab has ended, which makes the worker `parked`, or finds it and says `ready`, `working` or `blocked`, which makes it `attached`.

## 5. The resume

**A prompt for a parked worker opens a tab,** and so does `agents_wake`, which answers with the same ID. If the host is offline, a prompt waits and is reported as stuck, like any other.

1. `ono-otp` adds a tab, sends it the **assignment as it is now**, and then today's open for `agents_wake`, with the tab before as `resumedFrom` and the model and effort of `requested`. The command captures the project's group. The worker records that placement on acceptance, on `ready` or `working`, or when the tab ends before the reply, even if the group has changed since. A refusal leaves the old placement alone. A stored split from before this change can outlive its neighbor. If the tab reopened and the command is gone, the old group is unknown. In that case `upgrade` uses the current group.
2. `onod` refuses if **a running process has the conversation**: a person can have run `claude --resume` by hand. It looks through `sessions/<pid>.json` in Claude Code's directory, as `parked.rs` in `ono-harnesses` does today. (That `parked` is another one: a conversation that Claude Code has moved to the background.)
3. With the first `ready` or `working` of the new tab the worker is `attached`, and the prompt goes in as any other.

**A prompt for a parked worker is looked at first in a transition,** before `ono-otp` looks at which prompts are stuck and before it sends anything. The prompt can fail in that same step, if the host cannot restore the model and effort. Then the orchestrator is woken at once if it is ready, and the prompt does not count as stuck. Nothing else would bring that up before the next input.

**`blocked` does not end the resume.** The tab asks something first, for example whether to trust the folder. The supervisors hear of that as today, the prompt stays queued, and a person answers. A question alone cannot confirm a pending open. If the host refuses it, the queued question goes away and the failure notice stays. The same holds on upgrade. The worker shows as `input_required` then: `sessionStatus` asks for a block before it asks for `resuming`.

**The resume has failed if `onod` answers `failed`, or if the tab ends while the worker is `resuming`.** Then:

- **Every prompt that waits gets the new status `failed`**, with the reason: "could not reopen the worker: `/work/x` is not a directory". Nothing was typed, so sending it again is safe.
- **The project's orchestrator role is told once**, whatever it supervises, and so is every other supervisor that asked for `failed`. This includes subscriptions inherited by another project's role. A vacancy holds the mail. When a role and a named subscription have the same reader, one message to the role covers both.
- **The worker stays parked,** with its role and its supervisions. The next prompt tries again. Nothing tries by itself.

After `ready` an end is an ordinary end: a prompt that was on its way becomes `unconfirmed`, as today, and is not called safe to repeat.

## 6. Does a resume ask a question first?

**On a subscription, yes, in two cases.** Measured on 2026-12-30 with Claude Code 2.1.358 and throwaway sessions: a made-up login, a stand-in for the service, sizes and ages simulated, one run of each case (probes, section 6). With an API key neither question came.

| | "Resume this conversation?" | "Resume from summary" |
|---|---|---|
| Comes | After an hour, or if the last turn had another model, once resuming takes 2.5% of the plan's five-hour limit | After 70 minutes, from 100,000 tokens, **if Claude Code has made a summary in advance** |
| For which models | Fable 5.1 from 300,000 tokens and Fable 5.2 from 375,000 on Max 5x, four times that on Max 20x. Opus 5.6 and Sonnet 5.6 never | Opus 5.6 and Fable 5.2, the two that were tried. The summary is made after a turn that ends above about 320,000 tokens |
| Can be foreseen from | The size of the context, in the transcript | The file `precompact.json` |
| Enter means | Resume all of it | **Compact it. The worker loses the detail** |

**An open tab gets rid of most such conversations by itself.** At minute 54 Claude Code compacts an idle one from 200,000 tokens by itself, if the computer is awake (`idleCompaction`, documented and on by default). It did that 66 times to the workers of the last seven days, from a median of 288,000 tokens down to 21,000. Rex keeps saying `done` meanwhile, so `onod` hears of no turn. The summary file is gone afterwards, and a resume asks nothing.

**A park after five minutes comes before that.** What it does depends on the size:

| Context | After five minutes | A resume after more than an hour |
|---|---|---|
| Below 200,000 tokens | Parked. An open tab would not have been compacted either | Asks nothing |
| 200,000 to 300,000, no summary | Parked with the whole conversation | Asks nothing, and reads all of it again |
| From 300,000, or with a summary | **Refused.** The next try is an hour later. By then Claude Code has compacted it, if the computer was awake, and it is parked | Asks nothing |

At their last rest 48 of 219 workers (22%) were in the last row. For them it takes a little more than an hour, as before the revision. That is the main reason for the second try.

**What was not compacted stays open.** The computer can have slept. Of 30 pauses of more than an hour from 200,000 tokens, 7 were not compacted, and why was not looked into. 86% of the workers are below 300,000 tokens, and none of those has a summary.

**If a question comes all the same, nothing is lost.** `onod` says `blocked`, the supervisors hear of it, the prompt waits, and a person answers. Esc keeps the whole conversation in both.

**Not chosen:** two undocumented variables that stop only the second question. Turning off the feature flags, which has other effects. An `onod` that presses Esc, since it knows the question only by its words. The prompt as an argument of the resume (section 12).

## 7. Everything else that can happen to a worker without a tab

| | `parking` | `parked` | `resuming` |
|---|---|---|---|
| `agents_prompt` `followUp`, `steer`, `interrupt` | Waits | Opens a tab | Waits |
| `agents_prompt` with `delivery: "turn"` | Refused, "is being parked" | Refused, "is parked" | Refused, "is being reopened" |
| `agents_wake` | Refused, "try again in a few seconds" | Opens a tab | Nothing to do |
| `agents_create` with its `sessionId`, **or with the name of any of its tabs** | Refused, **as for every worker that has not ended**. After a park `onod` knows each of these names as an ended tab, and would open the conversation a second time | Same | Same |
| `agents_configure`, `projects_orchestrate`, `projects_move`, and `projects_create` with it among `sessions` | Refused, "wake it first" | Same | Same |
| Naming it as a supervisor, or as the neighbour of a new tab | Refused, "wake it first" | Same | Same |
| `agents_update`, `projects_role`, new instructions | Stored, and sent to the tab, since the park can be refused | Stored. The resume brings them | Stored, and sent to the tab |
| `agents_cancel` of a queued prompt | Takes it back | Takes it back | Takes it back. The tab opens all the same |
| `agents_delete` | As today. The command is carried out after the park | **At once, also with the host offline** | As today, after the open |

- **A turn can begin while the worker is `parking`:** a person types before `onod` has refused. Until `onod` has closed the tab it is a tab as any other. So the turn's clock starts, its silence is reported, and a prompt waits behind the turn. Only what people see says `parking` first (`sessionStatus`). Everything that `ono-otp` decides goes by the tab's own status (`tabStatus`).
- **The end of an archived worker is always an ordinary end,** also while `parking` or `resuming`, and also if it is the open that fails. The delete that waited behind it is then answered about a tab that is off the list (section 1).
- **A worker that was only woken** is parked again after its next finished turn, not before.
- **An ended worker with several tabs** is woken from its last one. `agents_create` accepts the name of any of its tabs. `ono restart` takes a project. `onod` then names the last tab, the one it has just closed. An older tab is refused there as in section 1, also after the worker has ended. The command names that tab, and `resumedFrom` of the new worker is the old worker's ID.
- **One live worker reserves the known conversation**, even while parked. Create checks the whole chain for a new request, after answering idempotent repeats. A wake of an ended predecessor returns the current owner. Restart cannot give a role to an owner without an available tab. The first known worker's ID (`resumeRoot`) keeps earlier branches connected if an intermediate row is erased. An upgrade follows the surviving `resumedFrom` links, including tab names. Links erased before any version recorded the root cannot be reconstructed. A second live owner left by an older version prevents even a parked worker from reopening.
- **`agents_create` looks its `sessionId` up among the workers' IDs and all their tabs,** the older ones too. `ono ls` shows those names, and `sessions` is keyed by the worker alone. `workerOf` is no help here, since it knows the current tab only. So `ono-mcp` asks for the worker of a tab (`agents_get` by `tab`), and does so only here: everywhere else in MCP an agent has one ID. A name that no worker has is `unknownAgent` in MCP, as today. `ono-otp` itself would pass it on to `onod`.

**What people see:** `status` is `parking`, `parked` or `resuming`, in MCP and in the web, which has a "Wake" for parked workers. Today a parked one would show as `idle`. `waitsOn` has the reasons `parking` and `resuming`. `agents_submission` has `failed` with the reason, and a wait for it ends at once (`isSettled`). `parkWhenDone` is in `projects_get`, `projects_create` and `projects_update`.

## 8. Versions and rollback

| `ono-worker` | `onod` | |
|---|---|---|
| new | old | Is never asked for a park. It could not read the command, would never answer, and would get it again on each connection |
| old | new | Never asks |
| new | downgraded while workers are parked | Nothing is lost: it sees ended sessions, and a resume is an ordinary `agents_wake`. It does not look for a process that has the conversation, as today |
| **downgraded while workers are parked** | any | **It would show them as idle and queue their prompts for ever.** So before that, turn `parkWhenDone` off and wake or delete those that are parked |

**After a rollback and another upgrade** an old `ono-worker` may have processed events and left `done` untouched. A block followed by release and `ready` can leave even `lastTurn` unchanged. A completion therefore records both the turn end and the last consecutive event checked (`through`). Each subsequent event must follow without a gap. An upgrade discards a completion missing that evidence, including an old deadline. Even a late receipt or prompt link cannot make it eligible again. `opening` can bind only before the first turn.

A worker that finished before the upgrade stays open until it has finished another turn, since nobody wrote down who read the last one or what it left. One that has no tool for reports stays open until its tab is resumed.

Order: lanes 5 and 6 of RFD 0013 first, and some days to count who says `done`. Then `ono-worker`, then `onod` on each machine, then `parkWhenDone` for one project for some days, and only then as the default.

## 9. What the models check

`specs/idle-parking.spock` has one struct for each side: what really is (the processes, what the agent did last, who has read it), what `onod` has recorded, and what `ono-otp` believes. **A side decides by its own fields and by what it is told.** `onod` is given the real tab in one place, a look, and only if Rex finds the tab. **A wakeup or a cron is not read there:** `onod` has what it wrote down of a `Stop`, and a `Stop` can fail to come, or come before the end of its turn. What a look does read is whether the agent has written since. **Tabs have names, and the worker's ID is the name of the first.** A command, its answer and a person's decision each carry the name that they were sent with. Events wait in a queue, answers can be lost, and `onod` can restart or be downgraded at any step. **A report is an event of its own, before the end of its turn, and `ono-otp` keeps the last one.** What was lost is worked out from what really was when Rex closed the tab, and not from the rules. A worker that has not said `done` counts as a loss there.

| Model | States | |
|---|---|---|
| `whatever_it_did` | 821,345 | Every way that the last turn can have ended, with and without a report, with everything that can be running, for all kinds of workers. A `Stop` can come late. One can come before the end of its turn: beside a job, after which the agent goes on or the turn just ends, or with nothing running and the agent goes on unheard |
| `whatever_comes_between` | 519,163 | Two mishaps between a park, a resume and a delete, with edits, promotion, move, wake, downgrade, a second worker and a prompt in doubt that a person settles |
| `two_prompts` | 121,180 | Two prompts at any time, with a question or a failure at the resume |
| `whatever_waits_is_settled` | 112,080 | Liveness: every prompt gets an outcome, or the worker shows that it asks something. Every delete gets its answer |
| `upkeep` | 1,716 | What the rest of `ono-otp` goes by while a tab closes, is gone or opens: the turn's clock, which prompts are stuck and why, the composer, and that a failed resume is told in the same step. One step is one whole transition |
| `three_finished_workers`, `each_gets_its_turn` | 709,287 and 18,378 | The delay, the second try, relative order of overdue deadlines, and that each gets its turn although others are refused, for a while or always |
| `a_conversation`, `a_return`, `a_stored_result` | 30, 140 and 18 | One owner through creation, wake, restart and erasure. Placement, composer state and delivery to inherited roles across reconnects. No stale completion after an older worker handled events |

**A negative control breaks each rule in turn.** There are 61 in `idle-parking.spock`, 11 in `idle-parking-clock.spock`, 7 in `idle-parking-upkeep.spock` and 10 in `idle-parking-recovery.spock`. The name of a control says what goes wrong without its rule, for example `a_result_that_nobody_read_is_closed` or `an_early_end_ends_the_worker`. Section 10 names those that answer a finding. Three additional models retain a fault that breaks the mail obligation and verify that the delete obligation still holds.

The clock preserves the order of all distinct overdue deadlines. With three workers there are at most three, so ranks from −3 to −1 suffice. Equal deadlines stay tied. `two_old_deadlines_become_a_tie` restores the earlier cutoff and breaks this check in the model alone. The drive compares those ranks with the actual timestamps and shortens the retry to three ticks. Plain tests check the hour.

Eight witnesses show that the models get that far: a worker comes back with new instructions, is parked twice, gets a prompt after a failed resume, is parked although `onod` was downgraded, hears an old tab's end during a turn of the new one, has a prompt settled in its second tab, and is deleted by a command whose tab never was. The eighth is the accepted case of section 3.

**What they do not check,** so lanes 2 and 3 test it as tables: that an agent that is not ready, a deleted worker, an open command, a split, a stop, a hold and a refusal are reasons not to park. The first three are in the model, but nothing fails there without them. The names of turns, history and `delivery: "turn"` are not in it. Of what `transition` does not translate, only a decision is: `clear` and `restart` are plain tests of lane 1. Of the entry of section 4, a missing list, a conversation that was switched and a transcript that cannot be read are not in it.

**What they assume:** a report comes from the turn that it is stored with, and at most one counts in a turn ([`report-status`](../../specs/report-status.spock)). That a worker says `done` only when it is, no model can check. Nobody types between the second look and the close, and a hook comes within the second between two looks. A hook that is heard in time comes while its agent still waits, so the transcript ends then where the `Stop` found it. The `background_tasks` of a `Stop` name whatever still runs for the agent. `onod` ends only tabs that are gone, opens one at most once per request and types a prompt at most once ([`closing`](../../specs/closing.spock), [`open`](../../specs/open.spock), [`delivery`](../../specs/delivery.spock)). Turns end, a draft is sent, and hosts come back.

## 10. The findings of the second, the third and the fourth review

**The change of the trigger** came after these, from the user and not from a review. Its controls:

| Without | What goes wrong | Control |
|---|---|---|
| Only `done` counts | A worker that stopped halfway and said nothing is closed | `a_worker_that_says_nothing_is_closed` |
| The report is of the last turn | The `done` of an earlier turn closes a worker that said nothing of the later one | `an_earlier_done_counts_for_a_later_turn` |
| A new tab has finished nothing (review of the revision) | A worker that was only woken is asked to park again, every hour | `a_woken_worker_is_parked_again` |
| The delay counts from the last thing in the way | The tab closes as soon as the result is read, before anybody can answer | `the_clock_runs_before_the_result_is_read` |
| A refusal is followed by another try | A conversation that is compacted later stays open for good | `a_refusal_is_final` |
| That try comes after an hour | A worker with a cron is looked at every five minutes, for ever | `a_refused_tab_is_asked_about_at_once` |

Each was checked against the code, and all of them hold. "Not taken" is a remedy that was proposed and is not used.

**The fourth review.** The model had one `Stop` for each turn, at its end. Now the agent can stop before that. The first control below is the finding as it was made, with the rules of that version, and loses the wakeup at depth 16.

| | What was done | Control |
|---|---|---|
| **H1** the empty list of an early `Stop` stands for a turn that rests beside a job, goes on and sets a wakeup | A `Stop` that lists a job writes no entry, and an entry is as old as its `Stop`: a look reads the transcript on from where it ended then (section 4). Of the review's remedy, a `Stop` beside a job and one outside a turn erase the entry, and the turn is still compared. **Not taken:** erasing it at `continued` and at a prompt's hook as well. Both are things that `onod` hears. The same loss comes about when it hears nothing: after a `Stop` with nothing running, another hook tells the agent to go on, and the `Stop` after its wakeup never arrives. The third control is that case, and no rule about what is heard stops it | `a_wakeup_after_a_rest_is_closed`, `a_rest_counts_as_the_end`, `a_stop_before_the_end_hides_a_schedule` |
| **M1** `agents_create` with a later tab's name gets past the refusal | It is refused for every name that a worker has (section 7) | `a_later_tabs_name_starts_a_second_worker` |
| Notes 1 to 6 | Each is where its rule is: `#hostAnswer`, `#carryOut`, the fields that start anew and the cursor in section 1, `done.prompted` in section 2, `input_required` in section 5, `isSettled` in section 7 | Plain tests (section 13) |

**Found on the way,** while going through what else `onod` cannot know of a schedule (the table of section 4): a `Stop` without `background_tasks` counted as one with nothing running, and nothing tied a list to the conversation that it came from.

**The third review.** Each control fails on the design as it was and names what goes wrong. The models could not see these before: a command was one value without a tab, a delete was no command, nobody decided about a prompt, and `onod` read a schedule in the real tab.

| | What was done | Control |
|---|---|---|
| **H1** the answer to a command of a later tab is dropped, so a failed resume is never heard of | A command is stored under its worker, and its answer is found by its request (section 1). **Not taken:** taking a waiting delete away when the open before it fails. Its own answer does that | `the_answer_about_a_later_tab_is_dropped`, `the_answer_about_a_tab_that_never_was_is_dropped` |
| **H2** `settle` means a worker at the web and a tab from `ono settle` | `transition` translates only what nobody but a host says. `ono-worker` translates what a host asks for (section 1) | `the_web_cannot_settle_a_resumed_worker`, `ono_settle_cannot_settle_a_resumed_worker` |
| **H3** the list of an earlier `Stop` stands for a turn whose `Stop` came late | The list is kept with its turn, and counts only for the turn that ended last (section 4). **Not taken:** clearing it when a turn begins. That needs every place where a turn can begin, and the comparison needs one. The rule of the fourth review catches this case as well, since the later turn writes a reply, so the control turns both off | `an_earlier_stop_hides_a_schedule` |
| **M1** a worker that reported `blocked` or `failed` counts as finished | It does not. Since the revision, only `done` counts (section 2) | `a_worker_in_trouble_is_closed` |

**The second review,** of the version before that.

| | What was done | Control |
|---|---|---|
| **H1** a repeated park ends the worker | It is wider than that: a lost connection to Rex and an unreadable tab do the same. Only a look that finds the tab refuses, and no close is repeated without one (section 4). **Not taken:** a fresh look at a tab that comes back. Its `ready` is newer than `after`, so it is refused, and there is another try after an hour | `onod_refuses_while_it_cannot_tell`, `a_close_is_repeated_blindly` |
| **H2** `fresh` | Cut. Only an end while `resuming` is a failed resume (section 5) | `a_typed_prompt_counts_as_failed`, `a_tab_that_a_person_closes_parks_the_worker` |
| **H3** history of earlier tabs | `ono-worker` pages over the tabs (section 1). **Not taken:** reading from offset 0. The new tab's session does not know the earlier turns, so they would come without their IDs | None, a plain test |
| **H4** nothing says that a result was read | `done.read` is set in one place, every reader has to have it, and the prompt of `agents_create` counts (section 2). **Not taken:** an input for fetches. No query says which agent asked, so quiet and unsupervised workers stay open | `a_result_that_nobody_read_is_closed`, `one_of_two_readers_is_enough` |
| **H5** the five minutes | Cut. A sign of life from the tab decides, as proposed | `a_downgrade_undoes_a_park`, `nothing_ends_a_park_after_a_downgrade` |
| **H6.1** a parked worker leaves its project | Moving needs a tab | `a_parked_worker_leaves_its_project` |
| **H6.2** a second worker on the conversation | A live owner reserves every known predecessor and tab | `a_second_worker_gets_the_conversation`, `create_checks_only_the_named_worker`, `wake_sees_only_one_generation`, `erasing_the_middle_hides_the_owner` |
| **H6.3** `/add-dir` was not probed | Now it is. It writes an entry. So does a permission for the session, which is lost as well. Both are reasons not to park | `a_choice_in_the_tab_is_forgotten` |
| **H6.4** `/effort` loses `[1m]` | Gone with `runs` | The same |
| **M1** translations are missing | Two places in `transition` and one helper cover all six (section 1). `ono settle` and `ono restart` name tabs. **Not taken:** a field for a delete that waits. It is an ordinary command behind the open one | `the_old_tabs_end_counts_for_the_new_one`, `a_deleted_worker_is_parked` |
| **M2** the clock | One question at the end of every transition (section 3). The park that outlasts a sleep is accepted and written down | `only_alarms_and_answers_look`, witness `a_park_outlasts_a_break` |
| **M3** the spec reads what nobody can see | Rewritten (section 9). An old tab's end, a prompt on its way and a change while offline are now in the positive models | `a_change_during_a_resume_is_kept_back` |
| **M4** `close_at_rest` looks once, and the hold ends with the connection | A shared helper for two looks, and no hold at all | `one_look_misses_a_prompt`, `a_look_that_is_over_says_ready` |
| Polish | Renumbered. The references were in `README.md` and RFD 0001, "Ending and reopening". The captures are in the note. "A turn that began after" is now "no longer finished". The setting and the refusals are in sections 3 and 7, erase in section 12 | |

**Found on the way:** the version before said that an older `onod` drops the connection over a command that it cannot parse. It has not done so since `b80fd2e`. It notes the command and never answers, so the feature is still needed.

## 11. What was cut

The reviewer's four: `fresh`, `runs` with the model and effort of the `Stop` hook, turn numbers such as `2.7` (no code was needed at all), and the timer of five minutes. And also:

| Cut | Instead |
|---|---|
| Signals open a tab, or go to the role if the resume fails | A worker that others report to is not parked |
| A wake and a delete that are remembered while `parking` | The wake is refused. The delete is a command like any other |
| A place for a worker whose neighbour is parked | A worker in a split is not parked |
| The cause `starting` and its five minutes | `blocked`, which `onod` says at once |
| Erasing every tab | As today (section 12) |
| The worker's ID in the open and in `ono ls`, an index from tab to worker, `from` | `workerOf`, and the list of tabs |
| Rules for when the clock starts over | One question |
| With the revision: the hour, and a number for each project | Five minutes after the last thing in the way, and a switch |
| Holding deliveries during a park | Nobody sends any |

What is left between `onod` and `ono-otp` is one command and one feature. It was one command, a feature on both sides, a field in the open and one in `turn_ended`.

## 12. Accepted, open, and for later

**Accepted losses:**

- **A worker that does not say `done` stays open,** also one that has plainly finished. So does one whose last turn a wakeup or a person began.
- **More tabs are closed and opened again than with an hour,** about three times as many in the week that was measured (section 3).
- Text that is typed between the second look and the close. Rex has no close with a condition. The gap is as short as for a paste.
- The tab's place, its scrollback and a person's view of it. The new tab opens in the project's group.
- Timers and plain `$.state` of a mod. Nothing shows them. A project that depends on one leaves the setting off.
- A worker can be kept that could be parked: Esc cancels a wakeup, and the last `Stop` still lists it. A turn whose `Stop` came late has no entry, and neither has one that rested beside a job and ended without another `Stop`. Nor has one whose `Stop` came while a restarted `onod` did not see the tab: it knows no process of it then, and refuses the hook at once. A command such as `/effort` looks like a turn without a `Stop`, so it keeps the tab open until the next turn, whatever it changed. One worker's durable cron keeps every worker in that folder open.
- **An erase does not reach the older tabs.** Their records stay in `onod`, as those of every ended session do today.

**Measured since** (probes, section 8):

- **The `Stop` of the main agent lists a cron that a helper made in an earlier turn.** Of the subagents only a `fork` can make one, and a teammate can.
- **After `EnterWorktree` a durable cron still goes to the folder that the tab was opened in,** which is the one that `onod` reads.

**Open risks:**

- **Whether workers say `done`, and whether it is true, was not measured.** If few do, this parks few. If one says it too early, its supervisor has read the result by then, no job or schedule of it is cut off, and the next prompt brings it back. What is lost is that a person sees it in its tab.
- **That a resume reads the prompt cache was seen in 9 real sessions,** one of which missed. The assignment and the flags must stay the same for it, so a later change to what `onod` passes at a resume can cost every reopening its cache.
- **No resume was measured with a real account,** and each case ran once, with simulated ages and sizes. Only the compaction at minute 54 was seen in a real hour and in the transcripts of a real account. What Claude Code asks about is set by its servers and can change on any day. If it asks after all, nothing is lost: the worker shows as `blocked`, and its prompt waits for a person.
- **Four sources are not documented:** `precompact.json`, `scheduled_tasks.json`, `sessions/<pid>.json` and the transcript's entries. One that cannot be read stops a park. One that names things differently does not, so the third end-to-end test has to run for each new version of Claude Code.
- **Another session can make a durable cron in the folder after the park.** A missed one can start a turn at the resume.
- **Only a `SessionStart` says that a person switched the tab to another conversation.** If that hook is lost, the entry stands, and the other conversation's crons pause. No wakeup is lost this way, since a resume drops them.
- **A person can start `claude --resume` between `onod`'s check and the open.** Then two processes have the conversation.

**Later, if the first version proves itself:** the waiting prompt as an argument of the resume, which avoids both questions at any size but needs its own link from the prompt to its turn. Quiet workers, once a fetch says who asked. Codex, Antigravity and Pi.

## 13. Implementation

| Lane | What | After |
|---|---|---|
| 1. Tabs (on `main`) | `tabs`, the two translations, `workerOf`, `worker` in a stored command and answers by request, history over tabs, the types and parsers of `agents_park` and `park` on both sides. No behaviour changes, since every worker has one tab | This RFD's review |
| 2. Park and resume in `ono-otp` | Sections 2, 3, 5 and 7 | 1 |
| 3. `agents_park` in `onod` | Section 4, the entry of a `Stop` with its turn, its conversation and its place in the transcript, and the check for a running process | 1, beside 2 |
| 4. MCP, web and rollout | What people see, section 8, the end-to-end tests | 2 and 3, and lanes 5 and 6 of RFD 0013 |

**The revision changes lanes 2 and 4.** Lane 1 has nothing of the clock. Lane 3 is section 4, whose command, answers and reasons are the same. Lane 6 of RFD 0013 gets the sentence of section 2 for its line in the assignment.

Lanes 1 to 3 are about persistence and concurrency, and each needs a review of its own.

**Drive tests**

- **`specs/idle-parking.spock` against the real `transition`**, for its three safety models. The driver plays `onod` and Rex and names tabs as `onod` does, and a person at the web, who names the worker. So it covers the translation. `tools/spock/discover.mjs` finds these tests in the specs.
- **`specs/idle-parking-clock.spock` against the real `transition`**, with a fake clock and three workers.
- **`specs/idle-parking-upkeep.spock` against the real `transition`**, by random walks of one input at a time. Each broken copy of the code is held against the model with the same rule broken, and has to fail for just that rule.
- **`specs/idle-parking-recovery.spock` against the real `transition`** uses the store codec and `upgrade` during walks. The rollback action preserves the fields that a worker from before parking would ignore while it processes intervening events. Each of ten changes to the source must violate the matching invariant.
- **`crates/onod/drive/park.spock` against the real log and engine**, with a fake Rex as in `many_closed.rs`: each reason to refuse, a wakeup made in a turn whose `Stop` comes late, one made after a rest beside a job, one made after a `Stop` that another hook overruled, a cron that a job made, a turn or a draft between the looks, a park that is repeated while the tab is out of sight, a restart and a lost Rex at each step, all answers of `block.close`.
- **Plain tests:** each row of section 2 by itself keeps a worker open and clears `parkAt`, each with a report of `done` where there can be one. A report that comes before the end of its turn, and the next turn without one. Each row of section 7. The answers to an old tab's messages. `settle`, `clear` and `restart` of a resumed worker, by its ID and by its tab. State that was stored before the upgrade, also a command without `worker`. The cursor over three tabs, at its longest, from the end with an empty newest tab, and between two tabs with another end, turn or worker. `ono adopt` of each tab of a resumed worker. `agents_create` with each name of a worker that is parked, and of one that has ended, and then `agents_wake` of the ended one, which opens no second tab. `agents_wake` and `agents_delete` of a worker on its second tab answer without the adoption error. A `confirm` about an older tab reaches its host. A prompt in doubt on a second tab does not say that a turn has run since. A resume that is blocked shows as `input_required`, and a wait for a failed prompt ends at once.

**Mutants.** Each negative control of the two specs becomes a mutant of the real code and has to diverge from its drive. These have no control:

- Only the first waiting prompt fails. A failed resume erases the worker, as `neverThere` does today.
- An old tab's event gets no answer. A host's list of holds is matched by the worker's ID. A repeated open names other tabs than the first.
- A missing `session_crons`, a missing `background_tasks`, an unreadable file or an unknown transcript counts as nothing found.
- A `Stop` that is heard late writes an entry. An entry of one conversation counts for another. `continued` leaves an entry alone that a `Stop` beside a job should have erased. A look reads only the file that the place is in, and not the tab's later ones.

**End to end,** on macOS with real Rex and Claude Code on a subscription, since CI cannot run it. Before lane 3 lands, and again in lane 4:

1. Park and resume once: conversation, model, effort, role text and history before and after. That it parks at all shows that a real reply, too, is in the transcript before its `Stop` (section 4, part 3).
2. ⌘W, a move and a cut connection during a park. A restart of `onod` between the close and `ended`.
3. A wakeup, a cron, a durable cron, `/add-dir`, `/model`, `/effort`, a permission for the session, a held summary: each is refused with its reason. So are a wakeup that was made after a rest beside a shell, one made after a `Stop` hook of the test's own said to go on, and a cron that a subagent made in an earlier turn.
4. The folder is removed after the park: the prompt fails, and the orchestrator hears of it.
5. `claude --resume` by hand, then a prompt.
6. Trust withdrawn, then a prompt: `blocked`, and the prompt goes in after "yes". After "no" it fails, and the worker is still parked.
7. **Three real conversations.** One of 250,000 tokens, parked after five minutes and resumed 75 minutes after its last turn: no question, and the whole conversation. The same, resumed after 20 minutes: its first reply reads the prompt cache. One of 320,000: refused after five minutes, compacted at minute 54, parked at the second try, and no question at the resume.
8. A worker that ends its turn without a report stays open, and one that reports `done` is parked five minutes after its orchestrator was told.
