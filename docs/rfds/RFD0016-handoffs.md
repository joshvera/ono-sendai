# RFD 0016: a role outlives its tab, and handoffs are the first step

- Status: Draft, for review. The code of the first step is on `main` and was reviewed. This text was not. Nothing uses the crate live yet
- Date: 2026-12-30
- Code: [`crates/ono-handoff`](../../crates/ono-handoff)
- Models: [`specs/handoff-recovery.spock`](../../specs/handoff-recovery.spock), [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock), [`specs/handoff-store.spock`](../../specs/handoff-store.spock)
- Research: [the models](../research/2026-12-30-handoff-models.md), [what ono answers a new holder](../research/2026-12-30-what-ono-answers-a-new-holder.md), [Git as a store](../research/2026-12-30-git-as-a-store.md). They have the evidence and every rule. This RFD says what it is for and what was decided
- Checked against `main` at `c95ed6c`

## Summary

A project has work that goes on for weeks, and agents that last for hours. Today much of what an agent knows about its work is in its conversation. When the tab closes, the conversation is compacted or the role moves, the next agent has to guess what was agreed and what was already started. The worst guess is to start something a second time.

**So responsibility belongs to a role, and what the role needs is on record.** This comes in three steps:

| Step | What it gives | State |
|---|---|---|
| 1. Handoffs | A new holder learns what counts, what was started and what is not known, without the old transcript | The library is built, sections 2 to 5. Agents have no tool for it yet, section 6 |
| 2. A role's inbox | An agent offers a task to a role and not to a session. ono knows who writes, and refuses a former holder | In design, an RFD of its own |
| 3. Shared coordination | What several projects need for engineering, such as shared machines and landing | Not designed |

Each step is useful without the next one.

## 1. The idea

- **Two lasting roles for a project.** *Research* finds out what is worth doing and turns it into an outcome that can be checked. *Eng* is the orchestrator: it decides, sequences and delivers. One agent can do both where nobody has to be independent.
- **Everybody else is there for one task**, and ends with it: workers, and the critics and reviewers who check them.
- **Write it down once.** A small entry that lasts, and at most a wake that points to it. Nobody confirms that they have read it. That something was delivered does not mean that it was accepted.
- **Chat is for discussion.** A change of scope or acceptance is recorded before anybody acts on it.
- **A lasting role is the orchestrator's or one that the project defines.** What this RFD says of a role goes for both alike, and only they can own a task. Every other session is a *worker*. That is a role in ono too, but many sessions have it at once, so it has no single holder, and `ono-handoff` refuses it as an owner.
- **Today ono treats the two kinds of lasting role differently.** The orchestrator's role becomes vacant when its session ends, and a custom role goes on naming the ended session. A prompt to the orchestrator follows the role unless it is sent with `turn`, and one to the holder of a custom role stays with that session. Step 2 needs one meaning of "holds the role".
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

How it was checked: three models with controls and witnesses, drives that replay them against the real store, state machine and `assess`, and 40 mutants that the drives have to notice. Not in any drive: a real `onod`, a real power failure and a deployed ono.

## 6. Before live use

1. **Tools for agents.** Today `ono-handoff` is a library that nothing in ono calls. An agent needs MCP tools to publish a record, to read one with its assessment, and to list open tasks. They need the caller's identity from step 2 for every write, and section 9 says how a write counts. Reading can come before.
2. **Reading at the start.** A new holder has to be shown its open tasks when it starts or takes over a role, and not only be told in its instructions to look.
3. **Clear a proven start whose session ended while its prompt was unconfirmed.** Today it is held for good.
4. **Add a forgotten start later**, marked as late for good.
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

- Status: Proposed on 2026-12-30, not reviewed. There is no model and no code

### The problem

The store checks the tip of a task, and not who holds its role. If ono checked the role and Git moved the ref after that, the role could move in between. The tip still protects a new holder that writes: its write is refused as `Stale`, and it reads again. **But one that only reads can miss a record**: the former holder's record arrives after the new holder has read its tasks, and nothing makes it look again. The gap has no limit, since a process can be stopped between the two steps, for example while the machine sleeps.

### The decision

**`ono-otp` says which record counts, and the store has what it says.** For each task `ono-otp` keeps one **head**: revision, digest of the record, digest of the request, operation ID, and the role that owns the task. No text leaves the machine.

The first two are exactly what a `Wake` has. So `read` and `rebuild` get the heads as wakes, and what they do today is what is needed: a store that is behind is `Lost`, one with another record is `Diverged`, and a task that is missing is listed all the same. `publish` stays as it is.

**A write**, by `onod`:

1. Find the caller from its process (RFD 0017). In doubt refuse.
2. If the head is ahead of the store, finish that first (below).
3. Ask the store what would become of the request, without writing. If it was published before, that is its receipt. If it is refused, stop here. This question is new in the crate. Today only `publish` answers it, and writes.
4. Store the whole request durably under its digest, outside the refs of the tasks.
5. Commit in `ono-otp`, in **one transition**: this session holds the role that owns the task, and the head is still the record that the request continues. Then the new record is the head. For a first revision there must be no head, and the session holds the role that the record names.
6. `publish` the stored request, and answer with the receipt.

**To finish** is step 6 by anybody: the next write or read of that task takes the request that the head names, and publishes it. The same request always gives the same record, so it does not matter who does it, how often, or whether the role has moved since. The commit was before the move.

### What follows

- **A new holder misses nothing.** A former holder's record is committed before the role moves, and then the head shows it, or it is refused.
- **Only a receipt permits the attempt.** If step 5 is done and step 6 is not, the answer is "committed, and not in the store yet". The start is on record, and must not be attempted before there is a receipt.
- **A store that went back is noticed**, since the head is not in the store. That ends the limit in section 4 for reads with a connection.
- **A record without a head does not count.** If the store is ahead of the head, somebody wrote past the tools, or `ono-otp` went back. The task is held. A reader first asks for the head again, since a commit can have come in between.
- **If the committed request is gone or cannot be published**, that one task is held, as with any damage.
- **Without a connection nothing can be published**, so nothing can be started either. A read is marked "not verified, may be incomplete", and never says that nothing is open. The library alone still works without ono, for a project that wants it so.
- **`ono-otp` keeps one entry for each task**, and not a history. Which operations were used is in the store.
- **It does not stop a late attempt.** A former holder with a receipt can still attempt its start. The new holder sees the start on record, and has to ask what became of it, as today.

### What a new holder is shown

ono can count the inbox entries that wait for the role, and the tasks with a record that it owns. It cannot say how many of those are open, because only the project knows which work is over. So it shows the second number as "tasks with a record", and names the tool that lists them.

### The model

A spec of its own, with `publish` as one step, since `specs/handoff-store.spock` has what is inside it.

- **Holds always:** (a) no record was committed by a session that did not hold the owning role at that step. (b) Every committed record had a durable request. (c) The store never has a record that was not committed, unless somebody wrote past the tools, and then the task is held. (d) A connected read after a change of role shows every record that the former holder ever gets committed, or holds the task. (e) A receipt is given only for a record that is committed and in the store. (f) To finish twice, or by another session, changes nothing more. (g) One task never holds another.
- **Mutants, each has to break the one named:** check the role and commit in two steps (a, d); commit before the request is durable (b); publish before the commit (c); read without the head (d); answer after the commit and before the store (e); finish by making a new request on the present tip (f); fail the whole list for one task that is behind (g).
- **Reachable:** a cut after each of the steps 4, 5 and 6; the role moves after the commit and the new holder finishes; a former holder is refused after its request was stored; two writers on the same head, one of which is refused; the store goes back and is noticed.

### Considered

| | Why not |
|---|---|
| Check the role, then `publish` | Much simpler, and the tip catches every write of a new holder that has read too early. But a holder that only reads can miss a record, for as long as the gap lasts |
| Publish, then tell `ono-otp` | A record that is refused is in the history already, and a revision is never taken away |
| Keep the records in `ono-otp` | They are private and would leave the machine |
| Put records into the inbox's order | One head for both would make every record a conflict with an offer. The two are about different things (RFD 0017) |

### Open

- Whether the owner in a record can change, and who takes over the tasks of a role that is deleted. The proposal is that the present owner's holder can name another role that exists, and that a role that owns tasks with a record is not deleted without a person's decision.
- Whether a first record of a task that is in the inbox has to come from the role that accepted it. `ono-otp` could check that in the same step.
- How long steps 4 to 6 take together. To be measured with the inbox's commit.
