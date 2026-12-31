# RFD 0016: a role outlives its tab, and handoffs are the first step

- Status: Draft, for review. The code of the first step is on `main` and was reviewed, and so was this text. Nothing uses the crate live yet
- Date: 2026-12-30
- Code: [`crates/ono-handoff`](../../crates/ono-handoff)
- Models: [`specs/handoff-recovery.spock`](../../specs/handoff-recovery.spock), [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock), [`specs/handoff-store.spock`](../../specs/handoff-store.spock), [`specs/handoff-reads.spock`](../../specs/handoff-reads.spock)
- Research: [the models](../research/2026-12-30-handoff-models.md), [what ono answers a new holder](../research/2026-12-30-what-ono-answers-a-new-holder.md), [Git as a store](../research/2026-12-30-git-as-a-store.md). They have the evidence and every rule. This RFD says what it is for and what was decided
- Checked against `main` at `c95ed6c`

## Summary

A project has work that goes on for weeks, and agents that last for hours. Today much of what an agent knows about its work is in its conversation. When the tab closes, the conversation is compacted or the role moves, the next agent has to guess what was agreed and what was already started. The worst guess is to start something a second time.

**So responsibility belongs to a role, and what the role needs is on record.** This comes in three steps:

| Step | What it gives | State |
|---|---|---|
| 1. Handoffs | A new holder learns what counts, what was started and what is not known, without the old transcript | The library is built, sections 2 to 5, and so are two tools that read, `status` and `pending`. No harness starts their server yet, and nothing writes a record, section 6 |
| 2. A role's inbox | An agent offers a task to a role and not to a session. ono knows who writes, and refuses a former holder | In design, an RFD of its own |
| 3. Shared coordination | What several projects need for engineering, such as shared machines and landing | Not designed |

Each step is useful without the next one.

## 1. The idea

- **Two lasting roles for a project.** *Research* finds out what is worth doing and turns it into an outcome that can be checked. *Eng* is the orchestrator: it decides, sequences and delivers. One agent can do both where nobody has to be independent.
- **Everybody else is there for one task**, and ends with it: workers, and the critics and reviewers who check them.
- **Write it down once.** A small entry that lasts, and at most a wake that points to it. Nobody confirms that they have read it. That something was delivered does not mean that it was accepted.
- **Chat is for discussion.** A change of scope or acceptance is recorded before anybody acts on it.
- **A lasting role is the orchestrator's or one that the project defines.** What this RFD says of a role goes for both alike, and only they can own a task. Every other session is a *worker*. That is a role in ono too, but many sessions have it at once, so it has no single holder, and `ono-handoff` refuses it as an owner.
- **ono treated the two kinds of lasting role differently** until [RFD 0018](RFD0018-who-holds-a-role.md). The orchestrator's role became vacant when its session ended, and a custom role went on naming the ended session. Now both become vacant. A prompt to the orchestrator follows the role unless it is sent with `turn`, and one to the holder of a custom role stays with that session. Step 2 needs one meaning of "holds the role", and has it.
- **A rule belongs in code, where that is possible.** The goal is that few checks live only in the instructions of a project or a role. An agent can forget an instruction, and a compaction can lose it.
- **Agents use this through MCP tools**, and later perhaps through MCP events instead of typed wakes. New parts are written in Rust, or in TypeScript where ono already has it.
- **ono has the mechanics, and the project has the policy.** ono does not decide what is accepted, what may start, or whether work is done.

## 2. What a handoff is

For each task the project publishes a **record**. Each change is a new **revision**, and no revision is ever changed. A record has:

| Field | |
|---|---|
| `owner` | The role, not a session |
| `decision`, `acceptance` | Where the project's decision is and what has to be true at the end, each with the digest of the exact text |
| `evidence` | More references of that kind |
| `starts` | Every attempt to have something done, in order: a prompt, a new agent, or an action of the project's own |

The record does not say whether the work was accepted. That stays with the project, and `decision` leads to it.

**A start is published before the attempt is made.** If the process dies in between, the next holder knows that there may have been one.

## 3. What a new holder is told

It reads the latest revision, asks ono and the project what is the case now, and calls `assess`. For a start by a prompt there are **two questions, and neither answers the other**:

- Did an agent get the prompt? ono knows that.
- Was the work begun? Only the project knows that.

For a new agent and an action of the project's own there is only the second one. What nobody can tell is `Unknown`.

An answer proves something only if it was asked for after the record was read. An earlier one still counts against its opposite: if the two disagree, the start is contradictory.

**A task is held as long as one of its starts is not cleared up**, or a text that the record names is not known to be what it was. Other tasks go on. That is not the same as "something is unknown":

| Start | Cleared up when |
|---|---|
| A prompt | ono says that an agent took it, or that it was refused and no evidence speaks for a start. If it was cancelled, or failed with an unknown end, the project has to prove that the work was begun or was not. **As long as ono can still deliver it, no proof helps** |
| A new agent | The project proves that it was started. That it was not is not enough, since ono can still try again |
| An action of the project's own | The project proves that it was begun or was not |

This is what the library does today. Section 10 makes it stricter: before any of these is cleared up, the project has to have answered about it.

Contradictory evidence keeps any of them open. Whether the work is over is another question again. If the project does not know, the task stays on the list as unknown, and is not held for that.

Three answers are easy to misread:

- **"Cancelled" does not mean that it was never read.** The role may have moved after an agent had the prompt, and ono keeps no trace of that.
- **"Not found" excludes nothing.** The prompt can still come.
- **An agent that took a prompt has not begun the work**, and a turn that is over has not finished it.

`assess` never starts, repeats, cancels or permits anything.

## 4. Where records are kept

In a Git repository of the project's own on the machine, bare, with no worktree and no remote. Each task has one ref.

- **A writer names the tip that it has read.** If two write different things at once, one wins. The other is told `Stale` and reads again, or `NotPublished` if it met the winner's lock, and then tries the same request again.
- **Each request has an operation ID.** The same request again gets the first receipt, also after a crash. The same ID with other contents is refused.
- **The list of open tasks is built anew each time** from the refs, the wakes and what the project says is over. As long as a task's ref is there, a lost cache or wake does not lose the task.
- **Damage holds that one task.** An older revision never stands in for a later one that cannot be read. If a task could be missing from the list, there is no list. If Git's list of packed refs cannot be trusted, the store answers for no task.
- **A loss that nobody knows of cannot be seen.** If the store goes back to an older, sound state, only a wake, a receipt or an expected tip shows it. So "there is no such task" alone is no permission to start.

Git gives a move of a ref from an expected value and a history that can be checked, and it needs no server. The price is a list of things that it does silently, such as not syncing to the disk by default. The research note has 17 findings, and what the crate does about them. The interface, `Store`, does not mention Git.

## 5. What was decided

- **Strict rules stay strict.** For seven rules there was a looser version, and all seven stand. Most are about when a start is held. One is about what may be published: a new start has to be against the revision that brings it. [The research note](../research/2026-12-30-handoff-models.md#rules-that-were-decided) has each rule, its reason and its price.
- **Some starts are therefore held for good**, for example a prompt whose agent was erased. The way out is a decision by a person or the owner that the work is over. It proves nothing about the start.
- **A start that somebody forgot is not added later as if it had been there.** What is known of it goes into the evidence.
- **Archive an agent that an open task names, and do not erase it.**

How it was checked: models with controls and witnesses, drives that replay them against the real store, state machine and `assess`, and 58 mutants that the drives have to notice. Not in any drive: a real `onod`, a real power failure and a deployed ono.

## 6. Before live use

1. **Tools for agents.** An agent needs MCP tools for the records. They are in the local server `ono_handoff`, together with those of the inbox (RFD 0017): `record` publishes a revision, `status` reads the record with its assessment, and `pending` lists the tasks that are not known to be over. (`read` is about the inbox.) They need the caller's identity from step 2 for every write, and section 9 says how a write counts. Reading can come before.
   - **Built: `status` and `pending`**, in `ono mcp handoff`. No harness is told to start it yet. The model is [`specs/handoff-reads.spock`](../../specs/handoff-reads.spock).
     - The project is the one that the caller's session is assigned to in `onod`. No tool takes a project.
     - A person names each project's store on each machine, in `config.json`: `"handoffs": { "<project ID>": "/absolute/path" }`. It is a Git repository that is there already. ono makes none, and a project without one gets an error and no empty list.
     - `onod` asks the worker for ono's own facts over its connection (`look_up`), and gets IDs and states without any text. A worker that does not know the question leaves them unknown, and the answer says why.
     - **The worker does not trust the question.** Whoever writes a record can put any agent into it. So `ono-worker` answers only for a session of the asking host that lives and is in that project now, it looks nothing up before that is known, and it stores nothing. An agent outside of the project is as unknown as one that never was, and so are its prompts, on every host. One of the project is known also after it has ended or was archived. The model is [`specs/handoff-lookups.spock`](../../specs/handoff-lookups.spock).
     - ono does not record in which project a prompt was sent. So if an agent goes to another project, its starts here read as not found, and are held until it is back or the work is declared over.
     - `onod` asks the project's adapter (section 10). As long as nobody has set one, all that only the project knows is `Unknown`, and `status` names every start among what holds the task, also one whose prompt an agent took: ono's word alone clears none. The project is asked first and ono after that, since only a start that the project proves makes `status` ask whether its session has ended (point 3). Section 9 is not built, so every answer says that it is not verified: a later revision, or a whole task, can be missing.
   - **The reading tools take no facts from the caller**, only a task and wakes. An agent that could say "this was never started" could clear a hold by a mistake. A wake can only add a hold.
   - ono asks for its own facts after the record was read. The facts of the project come from an adapter that the project provides and a person has set up, also asked after that (section 10). **Without an adapter every fact of the project is `Unknown`.** Then every task is held, since nobody vouches for its texts, and none leaves the list. That is enough to look at, and not to work with.
   - **A record says for which offer a start is made.** This is about **ordinary** starts, those that are published before their attempt. `evidence` is a list of references without a meaning of their own, so one gets a form: the locator `ono-offer:<digest of the entry>`, with that same digest as its `sha256`. It counts in `evidence` only.
     - If the task is in the inbox, a revision that brings new ordinary starts, one or several, has exactly one such reference. It is **the offer that is accepted at that step**, and all of these starts are for it. If the task is closed there, or has no accepted offer, no ordinary start can be put on record.
     - If the task is not in the inbox, there must be none. For which offer such a start was is unknown, also if one is made later.
     - A revision without a new ordinary start may have one such reference or none. It says nothing about any start, and is not compared with the inbox.
     - Later revisions may name another offer. That changes nothing for an earlier start, whose `against` leads to the revision that brought it.
     - `onod` refuses what breaks the form: two of them, a digest that differs, one in `decision` or `acceptance`. `ono-otp` checks the rest, in the commit (section 9, step 5).
   - `status` shows for each start that offer, from the revision that brought it, or "unknown". `status` also says whether the entry of each such offer is whole. Only `onod` can answer that, and the project is not asked. Until there is an inbox it is unknown. For the latest record it counts like every text that the record names. For an earlier one it is only shown, and holds nothing.
   - No tool starts, repeats or admits anything, or says that work is done.
2. **Reading at the start.** A new holder has to be shown its open tasks when it starts or takes over a role, and not only be told in its instructions to look.
3. **Clear a proven start whose session ended while its prompt was unconfirmed.** The crate does that for a prompt with delivery `turn`, and holds every other one for good. The model is [`specs/handoff-unconfirmed-start.spock`](../../specs/handoff-unconfirmed-start.spock), with a drive. Whoever calls `assess` has to ask ono for the session of the start as well (`AboutPrompt::session`). `status` does so for a start that the project has proved.
   - The hold may go only if the project proves the start **and** no further copy of the prompt can reach anybody. What became of the prompt stays unknown.
   - **That the session has ended, and that the prompt still says `unconfirmed` after that, is not enough.** A prompt to the orchestrator is for whoever has the role when it is delivered. It can be unconfirmed in the tab of a later holder, and ono gives it to the next one. The answers are the same, field by field, as for a prompt that can never come again.
   - **With today's answers only a prompt with delivery `turn` can be cleared**, since that one is for its session alone.
   - For every other prompt ono would have to say for whom it is. The proposal is a field in the answer of `agents_submission`: this session alone, or whoever has the role. Until there is one, such a start stays held, and the way out is the one of section 5: the work is declared over.
   - `archived` proves no end, since `agents_get` also says it of a session that is being deleted and still lives. So **whoever archives the agent takes the proof away**, and the start stays held.
   - All of it rests on ono's word that a session has ended. If its process lives on, the rule fails, and no answer shows that.
4. **Add a forgotten start later**, marked as late for good. The rule on offers in point 1 is not for it.
   - **It needs no offer.** A revision that brings only late starts may name none, and `record` takes it. Nobody has to invent one to put on record what happened.
   - **For which offer it was is unknown**, and the revision that adds it does not say so, whatever it names. If one revision brings an ordinary start for V2 and a late one, it names V2 for the ordinary one alone, and `status` shows "unknown" for the late one. That is why the mark has to stay for good. The same holds for a start that is only told of in the evidence.
   - **It can bring a task back that the project called over.** ono keeps no "over" that it would have to take back. It asks at each call, with the record as it is by then, so with the late start in it. If the project's decision did not take that start in, the answer is "open" or "unknown" from then on (section 10), and `pending` lists the task again until somebody confirms in the project that the work is over. An inbox task that is closed stays closed.
   - **The answer of `record` says so, for every revision that brings a late start**: if the project has called this work over, it has to look again. `record` does not ask the project, so it cannot know whether that is the case.
   - **A forgotten start that is added as an ordinary one is not noticed.** One that names an earlier revision is refused without the mark. But if it names the current one, like a new start, it is taken for one that was made against the revision that brings it, and for the offer that this one names. Both are wrong then, and no rule can prevent that, since only the writer knows when it was made.
   - **An unknown origin neither permits nor forbids an attempt**, and is no hold of its own. It only says that the work cannot be credited to an offer by this chain. Whether the start is held follows from section 3, and whether something may start is the project's decision, as for every other start.
5. **A second project** has to recover a real task from the store, with a new holder that has no transcript.
6. **A plan for the switch**: which project first, what it stops using, who decides, and how to go back.

3 and 4 change what the crate promises, so each needs its own model and drive. Their requirements are in [the models](../research/2026-12-30-handoff-models.md#needed-before-live-use-and-not-built).

## 7. What it does not do

- It does not know who calls. Whoever can write to the repository can write a record. That is step 2.
- It works on one machine. The store is not uploaded or shared.
- It does not judge how far the work has come, and does not limit how much is started.
- It does not replace what a project uses today. Moving there is a decision of its own, and there are never two places to write.

## 8. Alternatives

| | Why not |
|---|---|
| The transcript, or a summary of it | It is lost or shortened, and says what an agent believed and not what is the case. [RFD 0015](RFD0015-recalld.md) makes it searchable, as a help and not as the record |
| A file that everybody edits | Two writers overwrite each other, and nobody can tell that something is gone |
| ono's own database | The contents of tasks are private to the project and would leave the machine |
| A server for tasks | One more thing to run. Several processes on one machine do not need it |
| To let ono repeat what is not certain | A second start can cost more than a question |

## 9. Amendment: when a record counts

- Status: Proposed on 2026-12-30. An independent critic of another model agreed that the problem is real and has read three drafts. The first had to be changed in four points, the second in three, and the third in the wording of invariant (e). It found the rest of the third sound. The reviewer then found three more errors and nine places where the author of a model would have to guess. They are answered here, and the reviewer approved that. A model of 2026-12-31 found no fault in the steps, and five places where the text said too much or too little. They are changed here, and that is not reviewed yet. There is no code

### The problem

The store checks the tip of a task, and not who holds its role. If ono checked the role and Git moved the ref after that, the role could move in between. The tip still protects a new holder that writes: its write is refused as `Stale`, and it reads again. **But one that only reads can miss a record**: the former holder's record arrives after the new holder has read its tasks, and nothing makes it look again. The gap has no limit, since a process can be stopped between the two steps, for example while the machine sleeps. And the former holder then gets a receipt, by which it may start something that nobody else knows of.

### The decision

**`ono-otp` says which record counts, and the store follows.** For each task `ono-otp` keeps one **head**: revision, digest of the record, digest of the request, operation ID (the derived one of step 2, never the caller's alone), and the role that owns the task. No text leaves the machine.

"Holds the role" is what RFD 0017 says: is bound, has not ended or been archived, and the project is not archived. **The owner of a task cannot change** in this version. `ono-handoff` itself does not check that, so step 5 does, and only step 5.

**A new start is checked against the inbox there too** (section 6). The inbox and the heads are in the same `ono-otp`, so one transition sees both. This part was added after the review of the rest.

**A write**, by `onod`. Two writes for one task can overlap at any step: `onod` can be restarted in the middle, and a commit that it no longer waits for can still arrive. `onod` may let them wait for each other, to save work, but **nothing here relies on that**. Only step 5 decides.

1. Find the caller's tab from its process (RFD 0017). In doubt refuse.
2. Ask `ono-otp` for the head and for the session that this tab belongs to, and compare the store with the head by the rules of a read (below). If the store is one behind, finish that first. **If the task is held, stop here**, also for a request that is in the store already: it may never have been committed, and gets no receipt. Stop too if the comparison ends as "not verified". The operation ID in the store is the digest of `ono-otp`'s ID of the session and of the ID that the caller gave. So it stays the same if the session goes on in another tab.
3. Judge what would become of the request, without writing, **by the very history that step 2 has compared** with the head, and not by a new look at the store. Something that was written past the tools in between would get a receipt otherwise. If this session has published it before, that is its receipt. If it is refused, stop here. This question is new in the crate. Today only `publish` answers it, and writes.
4. Store the whole request durably, synced to the disk, under its digest, in a ref of its own outside the refs of the tasks. There it moves no tip and is on no list. **It is never deleted** in this version, also if it is refused later.
5. Commit in `ono-otp`, in **one transition**. The tab has to belong to the session of step 2 still. Then:
   - The head has this operation and this request: the answer is yes, and nothing changes.
   - The head has this operation with another request: refused.
   - Otherwise the head has to fit: for a later revision it is the record that the request continues, by revision and by digest of the record, and for a first revision there is none. **If it does not fit, and only then**, nothing changes, and `onod` begins again at step 2, **once**. Step 3 then says what became of the request: its receipt, or `Stale`. If the head does not fit a second time, the answer is "not verified".
   - If it fits, the request may still be **refused**, at once and without another try, and nothing changes:
     - The session has to hold the role that owns the task. For a later revision that is the head's owner, and the request has to name it. For a first one it is the role that the record names, which is the owner from then on.
     - If the record brings new ordinary starts and the task is in the inbox, the request has to name the offer that is accepted there now, and the task must not be closed there. If the task is not in the inbox, the request must name none. The refusal says what is accepted now. `onod` takes this from the record: whether it brings such a start, and the digest of the offer that it names. No text goes along.
   - That is a refusal at this step, and nothing remembers it. `onod` does not try again by itself. **It is only for now, and the answer has to say so**: an earlier copy of the same request can still be under way, and is committed if it arrives when the session has the role again or the offer is accepted. So nobody may take "refused" for the end of a request (below).
   - Otherwise the new record is the head.
6. `publish` the stored request, and answer with the receipt. If the record brings a late start, the answer also says that the project has to look again if it has called this work over (section 6, point 4). A repeat says the same.

If an answer is lost anywhere, the caller sends the same request again, and it begins at step 1. If the head has moved on since, step 3 finds the record in the history.

**To finish** is step 6 by anybody, for a request that is committed. The same request always gives the same record, so it does not matter who does it, how often, or whether the role has moved since: the commit was before the move. **It never moves a ref back.** `publish` only moves it from the record that the request continues to the new one, and one that comes late finds its record in the history and moves nothing. What the store answers decides what follows:

| Answer | Then |
|---|---|
| published | the receipt, or the read goes on |
| `NotPublished`, `Unsure`, `Unavailable` | They say nothing against the task. Try again, three times at most. After that a write answers "committed, and not in the store yet", and a read says "not verified". A lock that a killed `git` left ends here, and needs a person |
| any other refusal, also `Stale` and `OperationReused` | the task is held: somebody wrote past the tools, something is damaged, or `ono-otp` went back |

**"Held" is an answer and not a state.** Nothing stores it. Each call compares anew.

**A read has to compare with the head exactly.** Passing the heads as wakes is not enough. A wake says "at least this revision", so a store that is ahead of the head would pass, and `rebuild` would drop such a task from the list if the project calls it over. So `read` and `rebuild` get a stricter form, which is new in the crate.

**The order of the two looks decides what a difference proves.** A record is committed before it is published, and nobody can commit on a record that is not in the store yet: step 3 has seen it there, and step 5 checks that it is the head still. That also holds if writes overlap. So:

- The store can be **behind** a head by one at most, if it was read *after* that head.
- The store is never **ahead** of a head that was fetched *after* it was read.

A difference seen in the other order can come from a healthy commit in between, and proves nothing. A task without a head has revision 0 here. A read fetches the head, then reads the store, and compares:

**The store is compared with the head by three things**: revision, digest of the record, and operation. A published revision has just these. The digest of the request, which the head has too, is for step 5, and for finding the stored request that has to be finished. The digest of the record alone is not enough. It says nothing of the operation, so the same record that somebody wrote past the tools has the same one. In these tables "another record" also means the same contents by another operation.

| The store has | Then |
|---|---|
| exactly the head | it counts |
| another record at the head's revision, or a history that does not lead to it | `Diverged`, the task is held |
| one revision less, and the committed request is there | finish, and read the store again |
| one revision less without that request, or still less | `Lost`, the task is held |
| more than the head | fetch the head again, and compare it with what was read of the store (next table) |

| The new head is | Then |
|---|---|
| still less than what was read | not committed, the task is held |
| exactly what was read | it counts |
| another record at that revision | `Diverged`, the task is held |
| more than what was read | others are writing. Read the store again, and begin anew with this head |

A task is held before anybody asks whether it is over. If others keep writing, a read gives up after three rounds and says that this task was not verified. That is neither "held" nor "nothing open". In `rebuild` it is a state of its own, beside `Open`, `Unknown` and `Held`.

"The head that a call saw in step 2" is always the last one that it fetched, with which the store was found to agree.

### What follows

- **A new holder misses nothing.** What a former holder committed before it lost the role is in the head. What it tries after that is refused.
- **No attempt without a receipt, and a receipt alone permits none.** Whether something may start is the project's decision. It checks that before the start is published, since a prompt that is on record and was never sent holds the task, and again right before the attempt. If step 5 is done and step 6 is not, the answer is "committed, and not in the store yet". The start is on record, and must not be attempted before there is a receipt.
- **No receipt for what `ono-otp` does not know.** If `ono-otp` itself went back, the store is ahead of the head. The task is held, for reads and for writes, until a person has settled it. One case cannot be noticed at once: if `ono-otp` goes back after step 5 and before step 6, then a read in between knows nothing of that record. When step 6 has put it into the store, the next call finds the task held. If `ono-otp` goes back to no head at all, a first commit of another role that is under way can still arrive and take the task. The store has the earlier record, so the next call finds that task held as well.
- **No start for an offer that is not accepted at that step.** An amendment and its acceptance can come before the commit or after it, and nothing in between. If they come before, the start is refused, and Eng decides anew. A look at the inbox before step 5 would not do: the task could be offered, amended or closed right after it. If `ono-otp` goes back, the inbox and the heads go back together, and the store is ahead as below. A repeat of a committed request is answered before this check, so it gets its first receipt also if another offer is accepted by then. That is the same start, and never a second one.
- **A refused request can count later**, whether the role or the offer was the reason. Whoever was refused and wants something else in its place writes another record on the same head: only one of the two can be committed. Until then even a read does not settle it, since the earlier copy can come after that. **A call that still waits can get a receipt by it**, though another call of the same request was told "refused". That receipt is sound, and like every other it permits no attempt: whoever gets it asks right before the attempt whether this may still start (above). For the offer it goes like this. Say V2 waits while V1 is accepted, a request that names V2 is refused, and the answer is lost. Then V2 is accepted, and the head of the record has not moved. The same request sent again is now committed. That is right: nobody had a receipt before that, so no start was made, and the record is true at the step at which it counts. But the project's own decision can be old by then. So whoever knows of the refusal asks again whether this may start, and whether the task is still its own, before it sends anything. And whoever gets a receipt after a lost answer asks that again right before the attempt, as after every receipt.
- **The same session can get its receipt again**, also after it has made the attempt, since a lost answer looks the same to it. A session whose conversation was shortened may have forgotten that it did. So a receipt does not say that nothing was attempted:
  - **A prompt** is attempted again only to the session and with the request ID that are in the start, and with the same text and options. ono knows it by both, and sends no second one. To another session, such as the new holder of a role, the same ID is a second prompt, and that is another start.
  - **A new agent** is attempted again only with the key that is in the start, and only after the project has looked for the agent and its work and found neither. The key alone is not enough. As long as ono has it, there is no second agent. But ono forgets it when the open failed, so that the same request can try again, and an open also counts as failed if Rex never answered and no tab was found. An agent that ran only for a short time can have been there. So what the project has not found is no proof, and the start stays held until there is evidence that it was started (section 3).
  - **An action of the project's own** can happen twice, and ono cannot prevent it. So the project notes durably that it is about to act, under the task and the ID of the start, and before it acts. The ID alone is unique only within its task. If there is such a note and no outcome, nobody knows whether it happened. The start is held, and the project finds out before anybody acts again. If the action itself takes the task and the ID and refuses them the second time, that is enough.
- **No receipt for another session.** A successor, also after `ono restart`, that sends its predecessor's request again has another operation ID, and is told `Stale`. Otherwise it would get a sound receipt for a start that was attempted already, and could attempt it again. So two sessions can use the same ID for different requests here. In the inbox such an ID is refused as a conflict (RFD 0017, rule 3). The IDs of the inbox and of the records are apart, so the same one in both is no conflict.
- **A store that went back is mended or noticed.** If one revision is gone and its request is there, it looks like a commit that was cut off, and is finished: the same record comes back. If more is gone, or the request, the task is held. That narrows the limit in section 4 to reads without a connection.
- **If the committed request is gone or damaged**, that one task is held, as with any damage.
- **Without a connection nothing can be published**, so nothing can be started either. A read is marked "not verified, may be incomplete", and never says that nothing is open. The library alone still works without ono, for a project that wants it so.
- **`ono-otp` keeps one entry for each task**, and not a history. Which operations were used is in the store.
- **Stored requests stay.** Only that of the head is ever needed, but a slow reader can still be finishing an earlier one. If it were deleted, that reader would take a healthy task for a damaged one. They are small. Who wants to delete them later has to let such a reader look at the store and the head again first.
- **It does not stop a late attempt.** A former holder with a receipt can still attempt its start. The new holder sees the start on record, and has to ask what became of it, as today.

### What a new holder is shown

ono can count the inbox entries that wait for the role, and the tasks with a record that it owns. It cannot say how many of those are open, because only the project knows which work is over. So it shows the second number as "tasks with a record", and names the tool that lists them.

### The model

A spec of its own, with `publish` as one step, since `specs/handoff-store.spock` has what is inside it. The step puts the record into the store, changes nothing and says `NotPublished`, or puts it there and the answer is lost (`Unsure`).

- **State:** for each task whether it is in the inbox, which offer is accepted and whether it is closed; these change by steps of their own, at any time. And besides head, store, stored requests and sessions, what each reader and each writer has fetched of the head and what it has read of the store, in either order, commits that are under way, and whether there is a connection. Writers overlap at every step. A reader may give up at any time with "not verified", in place of a count of rounds. If `ono-otp` goes back, the head of a task becomes any earlier one that it had, or none. That a role goes back with it is the same as a move of the role. In one run only one side goes back, the store or `ono-otp`: if both lose the same revision, nothing is left that could show it, and (d) and (e) do not cover that. To see that the store is behind, to finish, and to publish are steps of their own.
- **Holds always:**
  - (a) No record was committed by a session that did not hold the owning role at that step. One that has ended or been archived holds none.
  - (b) Every committed record had a durable request.
  - (c) The store never has a record that was not committed, unless somebody wrote past the tools or `ono-otp` went back. Then a connected read holds the task.
  - (d) A connected read that begins after a session has lost the role shows every record that this session committed before that, or holds the task, or says that it was not verified. The exception is a record that `ono-otp` forgot before it was in the store, also if the read was under way by then.
  - (e) A receipt is given only for a record that this call has read in the store or put there, only to the session that committed it, and only if the head that this call saw in step 2 or left in step 5 was that record or a later one that continues it. If `ono-otp` goes back after that look, the receipt still stands, and the next call finds the task held. If the store loses the record between that look and the answer, the receipt stands as well, since no order of the steps prevents that. The next call then mends the loss, or holds the task if more than one revision or the request is gone.
  - (f) One operation has at most one effect, and to finish twice or by another session changes nothing more.
  - (g) One task never holds another.
  - (h) A commit against an old head never changes the head.
  - (i) The owner of a task never changes, as long as `ono-otp` does not forget its head.
  - (j) A read that was not verified never says "nothing open".
  - (k) A connected read or write holds a task only if a record or its request was lost or damaged, somebody wrote past the tools, or `ono-otp` went back. Other writers alone never cause it.
  - (l) Every committed record that brings an ordinary start names exactly the offer that was accepted at that step, if the task was in the inbox and open there, and none if it was not in the inbox. None was committed for a task that was closed there.
- **Mutants, each has to break the one named:** check the role and commit in two steps, or take an ended session for a holder (a); commit before the request is durable (b); publish before the commit, take the head for a wake, or compare only the digests of the records (c); read without the head (d); answer after the commit and before the store, give a successor the receipt, skip the comparison in step 2 so that step 3 answers for a record without a head, or let step 3 look at the store anew (e); finish by making a new request on the present tip (f); fail the whole list for one task that is behind (g); ignore the head in the commit, with two writers that have both passed step 3 (h); leave the owner out of step 5, so that the head takes the one that the request names (i); report an unverified read as empty (j); hold a task because the store, read again, is ahead of a head that was fetched before, delete a request once the head has moved on, let a late finish move the ref back, or hold a task for `NotPublished` (k); look at the inbox before step 5 and not in it, or take any offer that was accepted once (l). That step 5 refuses a used operation with another request has no mutant: such a request continues an older record, so the check of the head refuses it too. It only gives the better reason.
- **Has to fail**, so that nobody claims more than holds: (e) for a store that loses the record right before the answer, (i) if `ono-otp` goes back to no head, (d) if both sides lose the same record, and "a request that was refused is never committed".
- **Reachable:** a cut after each of the steps 4, 5 and 6; an answer lost at step 5, and the same request again after the head has moved on; the role moves after the commit and the new holder finishes; two finish at once; a former holder is refused after its request was stored; A → B → A, with A allowed again; two writers that have both passed step 3 on the same head, one of which is refused; a commit that arrives after `onod` was restarted and has begun another write; a reader that still finishes a record while the next one is committed and published; the same ID used by two sessions, one after the other; one commit, and two, between a reader's looks at the head and at the store; the session goes on in another tab and repeats its request; a request that names another owner reaches step 5; the store goes back by one revision and by two; `ono-otp` goes back, and the session that published last repeats its request; `ono-otp` goes back between the steps 5 and 6; somebody writes past the tools, also between the steps 2 and 3; between the steps 4 and 5 a task is offered for the first time, a newer version is accepted, or the task is closed, and each time the start is refused; a repeat gets its receipt although a newer version is accepted by now, and nothing is started twice; a request for a version that only waits is refused, the answer is lost, the version is accepted, and the same request is committed once.

### Considered

| | Why not |
|---|---|
| Check the role, then `publish` | Much simpler, and the tip catches every write of a new holder that has read too early. But a holder that only reads can miss a record for as long as the gap lasts, and the former holder gets a receipt |
| Pass the heads as wakes and change nothing else (the first draft) | A store that is ahead of the head passes |
| Publish, then tell `ono-otp` | A record that is refused is in the history already, and a revision is never taken away |
| Look at the inbox before the commit, for an offer that was ever accepted (a draft of the check in step 5) | The task can come into the inbox in between, and `ono-otp` can go back. It would also allow a start for an offer that was replaced or closed long ago |
| Leave the offer behind a start to the project's adapter | A start is on record for good, and so would be a wrong offer. The adapter could only report it |
| Keep the records in `ono-otp` | They are private and would leave the machine |
| Put records into the inbox's order | One head for both would make every record a conflict with an offer. The two are about different things (RFD 0017) |

### Open

- Who takes over the tasks of a role that is deleted. A role with open tasks in the inbox cannot be deleted (RFD 0017). `ono-otp` does not know which records are of work that is over, so for those the proposal is that a person decides.
- Whether a first record of a task that is in the inbox has to come from the role that accepted it. `ono-otp` could check that in the same step.
- How long steps 4 to 6 take together. To be measured with the inbox's commit.

## 10. Amendment: how ono asks a project

- Status: The design is reviewed and approved, last on 2026-12-31. **Built since**: all of it but what is under "Open". The first review of the code found that a copy could be exchanged between the look and the start. So the copies are root's now, and "Who may set it", "What it is worth" and the limits of a call have changed. That is not reviewed yet. The runner is `crates/onod/src/handoff/adapter.rs`, the command `crates/ono/src/handoff.rs`, and the project's side `ono_handoff::adapter`. The models are [`specs/handoff-adapter.spock`](../../specs/handoff-adapter.spock) and `Asking` in [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock), both with drives. The [note](../research/2026-12-31-project-facts-model.md) on these models, which was not reviewed, says what they leave out, such as whether an adapter's answers are true. "Today" under "What the crate gets" means before that. No project has an adapter yet, so the time limits are not measured with one

### The problem

Three things about a task only its project knows: whether the texts that a record names are still what they were, whether a start was really begun, and whether the work is over. `ono-handoff` asks for them through `ProductFacts`, a trait of the crate. That is enough for a program that links the crate. But the tools `status` and `pending` run in `onod`, which knows no project. Without an answer every task is held and none leaves the list (section 6).

### The decision

**A project provides a program, and `onod` runs it and asks.** The program is called the project's *adapter*. It gives the answers of `ProductFacts` and nothing else.

- **One run for each call of `status` or `pending`**, and both are about the caller's project only. `onod` starts it, asks one question after the other on its input, reads one answer for each from its output, and ends it. JSON, one line each. So it cannot carry anything from one call to the next by just staying alive.
- **Three questions**: `content` (a task and a reference with its digest), `start` (a task and a start as it is in the record), and `work` (a record). For a reference to an offer in the inbox (`ono-offer`, section 6) the project is not asked, since only `onod` knows that.
- **The answers**, and nothing else counts as one:
  - `content`: matches, differs, missing, unknown.
  - `start`: a list of all evidence, also if it is contradictory. Each is started, not started, or matched in part with the names of the fields that agree and of those that are not proved. An empty list says that the project has looked and has no evidence. Or, in place of a list, unknown: the project cannot say.
  - `work`: open, over, unknown.
- **Each question has a random ID, and its answer repeats that.** With numbers in a row, an answer that was written too early could pass for that to the next question.
- **The times are `onod`'s**: before the question is written and after the answer is read. The adapter names none. `onod` asks only in a later millisecond than that in which the record was read or the list was begun, since the crate counts nothing from the same one. An empty list has no time of its own, so `onod` hands on one `NoEvidence` with the times of the question in its place. In the crate an empty list means that nobody has looked (below).
- **So an adapter may only say what it has looked up for this question**, and nothing that it remembers. Otherwise an old answer would get a new time, and could clear a hold or take a task off the list. Evidence that lasts, such as a receipt, is looked up anew like everything else.
- **Anything but a proper answer is "not answered"**, with the reason: no adapter, a damaged one, no start, a time limit, an answer with another ID, one that cannot be read, is too long or has a field or a value that is not in the list above, an early end. A line that nobody asked for is one with another ID, if it is there when `onod` reads the next answer. After the last question nobody looks for one. After the first of these the run is ended, and all questions that are left are not answered either. It is never "missing", "not started" or "over", and never "no evidence", which would say that somebody has looked. An adapter that says "unknown" for a start counts as "not answered" too, but its run goes on.
- **It is not told who asks**, and nothing that the caller said is passed on.
- **What it does not know, it calls "unknown"**: a version of a record or a form of the project's own state that is newer than the adapter. An old copy could otherwise answer "over" or "not started" by rules that the project has changed. ono cannot notice that, so the project's state should carry a version that the adapter checks.
- **What it is asked about was written by agents.** An adapter takes a locator for a name to look up among its own things, and never for a path to open or a command to run as it stands. It runs without the sandbox of the agent that wrote it.
- **"Over" is about the record that it was asked about, with every start in it.** A project can have decided before anybody knew of a start that was added late. So an adapter says "over" only if the project's decision took in every start of this record, and otherwise "open". If it cannot tell, that is "unknown". ono cannot check that. The price: after a late start somebody has to confirm in the project that the work is over.
- **It only reads, and it ends when its input ends.** ono cannot enforce either. They are conditions for whoever writes one.

### How it is run

- **Outside the lock of the engine.** `onod` has one lock for its state, and hooks wait three seconds at most. So a run never holds it.
- **One run at a time for one project, and no limit for the machine.** A second call for the same project waits, and its time limit counts from its beginning. Projects never wait for each other, so one that hangs costs no other its answers. A person has approved every adapter, so there are few.
- **With an environment of its own**: `HOME`, `LANG`, and a fixed `PATH` of the system's own folders. Not the person's `PATH`: it is in a file that any process of the user can write. An adapter that needs another program calls it by its full path. Nothing else is passed, so no `ONO_SOCKET` and no credentials. It inherits no open files but its input and output.
- **In the folder of its copy**, one for each project. Nobody but an administrator can put anything in there. There can be earlier copies beside it, and nothing else. It finds the project by a path of its own.
- **In a process group of its own.** At the end of a call, for whatever reason, `onod` ends the whole group and waits for the adapter itself. What it writes to its error output is read all the time, so that it cannot block, and only the last 4 KB are kept, in `onod`'s log. **`onod` waits for neither output to close.** A child that began a session of its own is not in the group and can keep both open. Once the adapter itself is gone, `onod` logs what it has read so far, closes its ends and answers.
- **If `onod` ends during a run**, launchd does not end the adapter, which has a group of its own. Its input is closed then, so it should end by itself. One that does not is left over, and the next `onod` does not know of it. It does no harm but the load: it only reads, and nobody hears its answers.
- **Whoever hangs up is not worked for.** `onod` looks five times a second whether the caller is still there, both while the call waits for its turn and while the adapter is asked. If not, the call leaves the line, or its adapter is ended, and the worker is not asked either. Otherwise the next call for this project, often the same one again, would wait for an answer that nobody reads.
- **All of a call is over before the harness gives up.** Codex waits 60 seconds for a tool if nobody has told it otherwise. So `ono mcp` waits 55 for `status` and `pending`, and five for a report. `onod` ends a call 50 seconds after its beginning, and answers with what it has by then. The adapter has 30 of these, with the wait for its turn, and the worker has the rest. Only reading the records with Git has no limit.

### Who may set it

**A person does, with an administrator's password**: `ono handoff adapter set <project> <path>`. `ono link`, `ono settle` and `ono restart` ask for it for the same reason: an agent can run `ono` too. It matters more here, since `onod` runs without a sandbox. If a request to `onod` were enough, an agent in a sandbox could have its own program run outside of it, or take the place of another project's adapter.

1. The command reads the file, once, and changes nothing yet. It takes a regular file and no link, of 128 MB at most, and no path with characters that nobody can see. A script is refused if anybody but root could exchange its interpreter: the file, a directory on the way to it, or a link.
2. It shows the project, the path and the digest of what it has read, and asks for the password. **Where `sudo` asks for none, it refuses**, as `ono settle` and `ono restart` do: an agent could approve its own program there.
3. **What the password approves does both, as root**: it keeps the copy, and then it writes the approval, with the project, the path, the digest and the time. The program comes to it on its standard input, so root opens no path that a user has named. It writes the program into a folder of root's, takes the digest there, and changes nothing if that is not the one that was shown. With `--no-sudo` a person pastes the command into another terminal, and there the shell opens the file anew. If it is another one by then, nothing is approved.
4. `onod` runs only a copy whose digest is the approved one, and looks at that before each run. It also looks whether the approval, the copy, the folders of both and the interpreter are still such that only root can change them. There is no request to `onod` for any of this, and no MCP tool.

| | Where | Who can change it |
|---|---|---|
| The approval | `/etc/ono-sendai/<uid>.adapter.<project>.json` | Root |
| The copies | `/etc/ono-sendai/<uid>.adapter.<project>/<sha256>` | Root |

**Each project has a file and a folder of its own**, so two commands at once cannot undo each other. The name of the project is escaped like the names of the refs in `ono-handoff`, since a project's ID can have dots and capital letters.

`ono handoff adapter remove <project>` takes the approval back, with the password as well, and refuses where `sudo` asks for none. Then nothing is answered for this project. The copies stay, and nothing runs them. An administrator can delete them by hand.

If the copy is damaged or gone, every answer is "not answered", and the tools say why. A new build of the adapter changes nothing until a person sets it again, and until then the earlier one goes on answering. A new copy has another name, so a run that is under way is not disturbed, and neither is the approved one if the command breaks off halfway.

Only one file is copied, so an adapter should be one compiled program. **Everybody on the machine can read the copies**, so there can be no secret in one.

**The approved copy is the one that was approved when the run began.** `status` and `pending` show the digest of the copy that has answered, and when that was approved, also if a person has set another one meanwhile. `pending` needs it most, since a wrong "over" takes a task off the list before anybody asks for its `status`. Whether the file at the path that was approved is another one by now is shown by `ono doctor`, which a person runs. `onod` never opens that path.

### What it is worth

The digest alone protects nothing. macOS starts a program only by its path, so there is always a moment between the look and the start. In the first version the copies were in a folder of the user's. A process that did nothing but rename files there had another program run in 4 of 400 tries. No order of steps closes that, and no second look. **What closes it is that nobody can exchange the file, and for that it has to belong to root.**

This is about a process of the same user that has no sandbox and not the password:

| | It can | It cannot |
|---|---|---|
| The file at the path | Change it at any time | Have `onod` run it. `onod` never opens it, and what a password approves is what was shown |
| The approval | Read it, and have a password asked for | Write, replace or delete it |
| The copy and its folder | Read and run it | Change, exchange, rename or delete it, or put a library or a module beside it |
| The interpreter of a script | Run it | Exchange it, or it is not run |

**So the claim is: `onod` runs for a project no file that an administrator has not approved for it.** An agent in a sandbox cannot come out of it that way, and neither can one without a sandbox have `onod` run its own file as a project's adapter.

**It is not that a hostile process of the same user without a sandbox could not forge an answer.** It has everything that the user has, and an approval cannot take that away:

- **It can take the place of `onod` or `ono`**: their programs, the plist for launchd, the socket and `config.json`, which says where a project's records are, all belong to the user. So do the records. A person who gives the password also trusts the `ono` that asks for it.
- **It can interfere with the program as it runs**, such as by ending it, and it can change the project's own state that an adapter reads.
- **It can change what the program loads or calls by itself.** `onod` looks at one file and its interpreter, and at nothing that comes after. So an adapter takes nothing from a folder that an agent can write to: no libraries from there, `-I` for one in Python, which would otherwise load what is in the person's home folder, and no `/usr/bin/env` with a program that is not the system's.

To close these as well, `ono` and `onod` themselves would have to belong to root. That is not planned.

### What the crate gets

- **A word for "not answered"**, a new `Why`. `onod` returns it alone, with the time at which the record was read, twice, as for every fact that nobody has looked up. Today `action` drops what was not asked for after that time and says `Unread`. **From now on `action` goes in this order**: evidence for both is `Contradictory`, as today. Then `NotAnswered`, if it is anywhere in the list and whatever its times, since what could not be asked may say the opposite. Then as today: a proof that counts, and a match in part that counts. Then any other `Why` from a look that counts, before `NoEvidence` from one: if one look found nothing and another could not tell, nobody knows. And else `Unread`. **So the order of the list never decides whether a start is held.** If several other `Why`s count, the first is named, and each of them holds.
- **One stricter rule: no start is cleared before the project has answered about it, by a look that counts.** Today a prompt that an agent took is cleared by ono's word alone, and a refused one unless evidence speaks for a start. Both also go if the project was not asked, or too early. But then nobody knows whether it has evidence for the opposite. If the adapter fails at just that question, a contradiction that would hold the task is not seen, and the task is free. So:
  - **A start can be cleared only if what `action` returns was asked for after the record was read, and is `Started`, `NotStarted`, `MatchedInPart` or `NoEvidence`.** Everything else holds it: `NotAnswered`, `Unread`, `Contradictory` and every other `Why`, whatever times it has.
  - If that is so, the rules of today decide, by the kind of the start and what ono says of the prompt. So `NoEvidence` clears a prompt that was taken, and one that was refused.
  - **An empty list from `ProductFacts::start` becomes `Unread`, and holds.** Today it means "no evidence" and clears. But it has no time, and a product that never looks returns one too. A product that has looked and found nothing returns one `NoEvidence` with the times of its look. That changes the text of the trait, and the tests and the drive of `handoff-recovery.spock` that use an empty list.
  - The price: a start is held for as long as the adapter fails or says "unknown" to it. So an adapter that has looked and found nothing has to say so. On the wire that is an empty list, since `onod` knows the times there. "Unknown" is only for what it cannot understand.
  - The way out of section 5 stays: the project says that the work is over.
- **That is a change of what the crate promises about holds.** It only holds more than before. **A project that links the crate has to change its own code with the next version that it takes**: with empty lists as they are, all of its starts would be held. It has to be told before.
- For a content and for the work there is no `Why`. There the tools show the reason beside "unknown".
- **A function for the other side**, which answers the questions on standard input. It takes a trait of its own with the same three questions, whose answers have **no times**. It must not take `ProductFacts`: there an old answer has its old time, and that would be lost on the way. A project in Rust writes that trait and three lines. A project in another language writes JSON.
- **That function reads the ID and the kind of a question first**, and the record or the start after that. If it cannot read those, such as one from a later version, it answers "unknown" to this question and goes on. Otherwise one new record would leave all the others without an answer.

### What follows

- **"Over" is the project's word**, and the only way out for a start that is held for good (section 5). ono takes the task off the list and says nothing about its starts. `status` still shows them.
- **A slow adapter makes a slow list.** The proposal is 5 seconds for a question and 30 for a call. What has no answer by then is "not answered", and the task stays on the list. Both are to be measured with a real project.
- **A broken adapter concerns its project only**, however many are broken.
- What a machine's `onod` is worth when it says `busy` stays as it is: unknown, unless whoever runs the machine vouches for it.

### The model

In two specs: [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock), which has the rules for times, for the questions, the answers and what they clear, and [`specs/handoff-adapter.spock`](../../specs/handoff-adapter.spock) for which program runs and how many at a time.

- **Holds always:**
  - (a) Without a proper answer to this very question a fact is "not answered", or "unknown" for a content and for the work. It is never one that says that somebody has looked: not "no evidence", "missing", "not started" or "over". And no start is cleared without one that counts.
  - (b) A task leaves the list only by "over", asked for after the list was begun and answered by the copy that was approved when the run began. A task whose history is not sound never leaves it.
  - (c) An answer that comes after its question was given up counts for no question.
  - (d) Only a copy that a person has approved for this project is ever run, and only if it is whole. Also if somebody exchanges files at any moment, such as between the look and the start.
  - (e) No fact has a later time than the look that it comes from.
- **Mutants:** an early end is "no evidence", "not answered" becomes "unread" on the way, an answer with another ID counts, or a prompt that was taken or refused is cleared without an answer, by one that is too early, by an empty list in the crate, by "not answered" beside another look, or by "no evidence" that stands in the list before another `Why` (a). Two of these take two faults at once, the empty list and the look that is too early, since the order in `action` and the rule for clearing each prevent them; a time limit drops the task (b); the next question gets the late answer of the one before, which takes two faults at once, since the ID and the end of the run each prevent it (c); the file at the path is run, the digest is looked at only when it is set, the copies are where the user can write, so that one is exchanged after the look, root keeps whatever it is given, a request to `onod` sets the adapter, or it is set where `sudo` asks for no password (d); the adapter answers from memory (e).
- The drive runs a real program that answers late, twice, wrongly, too much or not at all, writes the next answer before the question, answers with a word that is not in the list, fills its error output, leaves a child behind, and one that is built anew or damaged between two calls. Callers hang up, in the line and during a run. Hooks are answered while it hangs.
- **Not in the models:** the interpreter of a script, the limit of the size, and that the files belong to root. Tests have the first two. For the last the drives and the tests take a folder of their own in place of `/etc/ono-sendai`, and an owner who is not root. Tests with 400 runs, while a process exchanges whatever the user can write, show the moment between the look and the start.

### Considered

| | Why not |
|---|---|
| The caller brings the facts | An agent could clear a hold by a mistake (section 6) |
| Files of a fixed form that ono reads | Every project would have to write its state twice, and the copy gets old. Whether a commit is retained or a job ran is not in a file |
| A service of the project that is always running | One more thing to run and to find dead. Its answers could come from memory |
| A library that `onod` loads | A crash of it is a crash of `onod`, and it would have to be built for each version |
| The copies in `onod`'s own folder, with a digest that is looked at before each run | The first version. The digest says what the file was, and not what is started |
| Start the file that was looked at, and not its path | macOS has no call for that |
| Exchange-proof flags on a file of the user's (`uchg`) | The user can take them off again |
| An MCP server of the project | It would do. But a model can call such tools as well, and it needs more than three questions and answers |

### Open

- (e) rests on the adapter, and ono cannot check it. The trait without times makes the mistake harder, and no more.
- Whether the adapter should run in a sandbox that only lets it read. That would make "it only reads" more than a promise.
- Whether `remove` should delete the copies. Today they stay until an administrator does it by hand.
