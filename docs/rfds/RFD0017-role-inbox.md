# RFD 0017: a role's inbox

- Status: Draft, for review. The rules were accepted by an independent critic of another model after four rounds. This text was reviewed, and tightened after that by a second design for the tools: a repeat compares the whole request, a result names the accepted offer, and `read` also reads one task. Those changes were reviewed too. A model was written from an earlier version and approved. What it found is taken in here, and so are two more reviews, the last of the caller rules in section 3. All of it was approved on 2026-12-30. On 2026-12-31 the rules were changed for sessions with several roles ([RFD 0018](RFD0018-who-holds-a-role.md)), and nobody takes up their own offer any more. Two reviews found gaps in how ono tells that an offer is the caller's own. That part of rule 4 was written anew on the same day. A third review found no fault in the new rule, but two in what `onod` keeps for it. Those are put right here. All of this change is in the model and waits for review. Nothing is built
- Date: 2026-12-30
- Step 2 of [RFD 0016](RFD0016-handoffs.md). Builds on how a caller is identified in [RFD 0013](RFD0013-report-status.md)
- Model: `specs/handoff-inbox.spock`, from sections 2 and 4, reviewed before any code
- Checked against `main` at `c95ed6c`, and what rule 4 says of sessions that go on with others at `0ba99f8`

## Summary

An agent offers a task to a **role**, not to a session. The offer waits until somebody holds the role, and survives both tabs. The holder accepts it, declines it, questions it or returns a result.

1. **The text stays on the machine**, in a local Git store. `ono-otp` keeps only which entries count, and in what order.
2. **One step in `ono-otp` checks who writes and makes the entry count.** So a session that has just lost the role cannot write in its name.
3. **`onod` finds out who calls from the process**, never from what the caller says.
4. **Nothing depends on a wake.** The inbox is read, and a hint only says that it is worth reading.
5. **An inbox entry starts nothing**, and gives nobody a right to.

In this text, *Research* is the role that offers and *Eng* the role that the task is for. They can be any two roles of a project.

## 1. What there is today

| Part | Today | Consequence |
|---|---|---|
| Who calls | `callTool(otp, params)` gets no caller, and all agents of an account share the `mcp` token | Writes go through `ono mcp` and `onod` only, not through the remote endpoint |
| Requests from a host | `ono restart` and `ono settle` go from `onod` to `ono-worker`, which finds the worker by its current tab (`#workerOn`) | The inbox goes the same way, also for a worker with several tabs |
| Who holds a role | An orchestrator's role becomes vacant when its session ends. So does a custom role since [RFD 0018](RFD0018-who-holds-a-role.md), which stores the last holder apart for `ono restart` | "Holds the role" means: is bound, has not ended or been archived, and the project is not archived. Hints use the same test |
| Handoff records | They always have a decision and an acceptance reference, and refuse unknown fields | An offer has no decision yet, so an entry is a format of its own |
| Launch | No harness starts `ono mcp` yet. RFD 0013 plans it (lane 6) for the agents that `onod` starts, without Codex and Pi, and its server has only `report_status` | The inbox needs that launch, a second server `ono_handoff` beside the one for reports, and Codex. That server exists by now, with the two tools that read the records (RFD 0016, section 6), and nothing starts it |

## 2. The rules

**1. Two places, one job each.**

- The local Git store keeps each **entry** whole, in a ref of its own under `refs/ono-inbox/v1/<project>/`, outside the refs of `ono-handoff`. The project is in the name, since a read without a connection has nothing else that says whose an entry is. It never leaves the machine.
- **An entry has one digest, and that is of everything the caller passed, and of nothing else**: project, task, operation ID, the tool, the text, and the fields that this tool has (rule 4). `onod` stores it before it asks `ono-otp`, so nothing that only `ono-otp` knows can be in it, such as the caller's role. Challenges that are answered are sorted first, so their order does not matter. So two entries with the same words are still two, and damage to one concerns no other.
- **Entries are named by their digests** everywhere: the head, the accepted offer, a challenge, and what it questions.
- **An entry is never changed. It can be put right.** If it is there and whole, storing it again does nothing. If it is damaged or gone, it is written anew. That is safe, since only the same contents have that digest. `onod` always looks whether it is whole, and never takes "it is there" for "it is stored". In Git that needs care: `git hash-object -w` leaves a damaged object file as it is, so both the object and the ref have to be replaced.
- `ono-otp` keeps **which entries count, and in what order**. For each it has the digest, the fields that the caller passed, without the text, and who wrote it: the session, the role, and the two names of rule 4, its first session and its conversation. For each task it has the offering and the home role, which its first offer sets for good.
- An entry that is only in Git does not count and holds nothing.

**2. A write.**

1. `onod` finds the caller's tab from its process, never from what it says, and checks that the tab's main agent made the call (section 3). In doubt it refuses.
2. `onod` stores the entry durably, and has seen that it is whole.
3. `onod` asks `ono-otp` to commit. In **one transition** `ono-otp` does this, in this order:
   - It looks up the operation ID in the project and task that the request names. If it is known, rule 3 decides, and nothing below is checked.
   - It checks that the session belongs to that project now and holds the needed role now. A session can hold several roles (RFD 0018). For most writes the role follows from the task (rule 4), and the caller does not say it. A new offer and a challenge name the role in whose name they are made, and are refused if they name none or the caller does not hold that one.
   - It checks that a new offer is for a named role of the project, other than the one that it is made in.
   - It checks the task's state, the entries that are named, and, for all but a challenge and an answer, that the head is still the one the caller named.
   - It checks that an `accept` or a `decline` is not for the caller's own offer (rule 4).
   - It appends the entry, and notes a hint for each role that it concerns (rule 4).

A change of role is another transition, so a write is either before it or refused. If anything breaks before step 3, nothing happened, and at worst an unused entry is left. A session can leave one under the name of a project that is not its own. It never counts, and only a read without a connection can show it, as not verified (rule 5). If the reply is lost, repeating gives the first receipt.

**3. Repeats.** An operation ID belongs to a task, not to a session, and to all tools of the inbox together.

**What is compared is the digest of the entry**, so the whole request and not only the text. Otherwise a result with the same text for another offer would get the receipt of the first.

- Same ID, session and request: the first receipt, also after the role moved or the session went to another project. It has no new effect, and puts the entry right if that was damaged.
- Same ID with another request, or from another session: refused as a conflict, and never answered with the earlier receipt. This includes a successor after `ono restart`. It reads the inbox and sees what was committed.
- A session that has ended cannot repeat anything. `onod` refuses it before all this, as it does for reports (section 3). What it wrote is in the history of the task.
- Not committed before, and the role is gone: refused. That is only for now: the same request counts if the session gets the role back and the head is still the same.

**4. Entries and states.** A task has one offering role and one home role, which differ. A named role is one that the project defines, or the orchestrator's. A task's **head** is its latest offer, accept, decline or result.

The tools are those of the local MCP server `ono_handoff`. It is registered beside the server for reports of RFD 0013 and does not replace it, since hooks and permissions go by the server's name. Texts may write `ono_handoff.offer`. Each has one name and no alias. Every write passes the project, the task, an operation ID and a text. What else it passes:

| Tool | Fields |
| --- | --- |
| `offer` | new: the home role, and `as`, the role in whose name it is made. Amended: the head. Either the first two or the head, never both |
| `accept`, `decline`, `close` | the head |
| `result` | the head and the accepted offer |
| `challenge` | the entry that it questions, and `as`, the role in whose name it is made |
| all but `challenge` and a new offer | the challenges that it answers, or that a close ends. For `answer` at least one |

`onod` refuses a request that names a challenge twice, or has a field too many or too few, before it stores anything. So no entry can have that, and no repeat is lost by it.

| Tool | Who may | Allowed in | State afterwards |
| --- | --- | --- | --- |
| `offer`, new | a holder of the named role that `as` says | no such task yet | offered |
| `offer`, amended | the offering role | offered, declined, returned | offered |
| | | accepted | accepted, and a newer version waits |
| `accept` | the home role, but not whoever made the latest offer. Accepts that offer | offered, accepted | accepted, and no newer version waits |
| `decline` | the home role, but not whoever made the latest offer. Its text says where its own decision is | offered, declined | declined |
| `result` | the home role. Names the accepted offer, which is older than the latest one if a newer version waits | accepted, returned | returned |
| `close` | the offering role | offered (that withdraws it), declined, returned | closed, for good |
| `challenge` | a holder of the named role that `as` says, on an offer, accept, decline or result of another role | all but closed | unchanged |
| `answer` | the role that the challenges are addressed to. Names one or more of them | all but closed | unchanged |

All but the challenge and the answer are written against the head, and all but those two and the close become the new head. Doing the same again corrects or answers. An amended offer after a decline or a result clears the accepted version, so the task has to be accepted anew.

**Several roles on one session.** `as` is part of the entry's digest, so the same request in the name of another role is another request. `ono-otp` never picks a role for the caller where two would do: without `as`, a new offer or a challenge is refused, also if the caller holds only one role. `onod` refuses it as a field too few, and `ono-otp` does so again. An `answer` counts as that of the role that was asked.

**Nobody takes up their own offer.** An `accept` and a `decline` are refused if the latest offer was made by the same line of sessions or in the same conversation. A line is a session and all that go on with it, through any number of restarts and wakes. Otherwise a session with both roles could agree with itself, and an acceptance would say nothing. A holder of both roles can still do everything else:

- As the offering role it withdraws the offer with `close`, or amends it.
- It accepts what another session offered. Only the latest offer counts, so if somebody else in the offering role amends the task, that offer is theirs.
- `result`, `close` and `answer` go by the role alone. They come after an acceptance by somebody else, or accept nothing.

Until then the task waits for its home role as before and stays on its list. It needs another holder of one of the two roles, or it is withdrawn. The refusal says so.

**The offer itself says whose it is, by two names.** `onod` tells `ono-otp` both with every write, and the entry keeps them. The caller does not pass them, so they are not in the digest.

- **The first session** of the line. `onod` goes back in its own files, from the session that calls to the one that it goes on with, and so on. A session that goes on with none is its own first. If the way leads in a circle, the first is unknown.
- **The conversation** in which the call was made, by the ID that the harness gave it. It comes with the sign of section 3. So it is that of the call, also if the tab is in another one when `ono-otp` decides.

If one of the two is that of the latest offer, the offer is the caller's own. `ono-otp` stores nothing of this with its sessions and looks nothing up, so nothing that becomes of a session later changes whose an offer is. This is every way in which a session gets, keeps or loses the two:

| What happens | First session | Conversation |
| --- | --- | --- |
| a new session (`agents_create`, `ono open`) | itself | a new one |
| `ono restart`, `agents_wake`, `ono open --resume`, or `agents_create` with a `sessionId`, also that of an erased session if `onod` still has its file | that of the session it goes on with | the same, or a new ID if the harness opens a copy |
| the next tab of a parked worker | the same | the same |
| `/compact` | the same | the same |
| `/clear`, `/new` | the same | a new one |
| `/fork`, or a conversation that is moved to the background | the same | a copy with a new ID |
| `/resume` typed in a tab | the same | that of the other conversation |
| a person resumes it by hand, and the agent is adopted | itself | the same |
| `agents_delete` with `erase` | entries keep it, and so does whoever goes on with the session | entries keep it |
| archived, another project, another role, a restart of `onod` | the same | the same |
| an upgrade, a rollback, and forward again | the same, from files that every version writes | the same, since it comes with the call |

Section 3 refuses writes from some of these before it comes to that.

**It takes both.** The conversation alone misses whoever types `/clear` and is restarted. The first session alone misses a conversation that somebody resumes by hand, or takes to another tab with `/resume`.

**Two rules for `onod` keep the way back whole.** It opens a session that goes on with another one only if it has the file of that one, and it files which one that is. Both are so today, and were in v0.1.0. New are these:

1. **Whenever it forgets a session, it leaves a note**: the ID of that session and that of its first one, and nothing else. The way back ends at a note as it does at a first session. If the first one is unknown, there is no note.
   - **In every case.** Today `onod` forgets a session in three ways: it was erased while it ran (`sweep`), a person started it and it ended a minute ago (`forget_the_ended`), or a person started it, it has ended, and `ono-otp` says that it does not have it (`refused_ended`). All go through `Log::forget`, so the note is written there, and is durable before the file goes.
   - **Also if nobody goes on with the session so far.** `onod` looks for its file before it opens a tab, and files the new session only when the tab is there. In between the other one can be forgotten. When `onod` starts, it removes the notes that no session and no open under way names.
   - **In a file of its own, beside the `*.session` files and with another ending.** So a note is no session: nothing lists it, and nothing can resume it. An older `onod` reads only `*.session` there and leaves other files alone, so the notes outlast a rollback. To keep the session file and empty it would fail at both. `Engine::resumed` goes back past a session without a conversation to the one before, and would resume that. And an older `onod` does not start if it cannot read one of its session files.
2. **If one is missing on the way and there is no note, `onod` refuses every write of that session**, and not only an `accept`. Nobody can say who is first, so an offer would carry a wrong name, and somebody of the same line could accept it. Only an older `onod` can have left such a gap. The refusal says that a new session has to hold the role. Reads go on.

**So an upgrade has nothing to convert, and a rollback leaves nothing to put right.** An older `onod` files whom a session goes on with too, and it takes no writes. What it can do is forget a session without a note, and then rule 2 holds. On one machine, none of the 46 sessions that go on with another one had such a gap (2026-12-31).

**What this does not see:**

- **A copy in another line.** A copy has an ID of its own, and ono does not know what it is a copy of. Within its line the first session tells. But if a person takes a copy to a session of another line, or resumes a conversation there and has it copied, that session can take up an offer that the copy knows. This is about Claude Code, since a copy in Codex may not write (section 3).
- **An agreement between two sessions.** Two that one agent started are two, and that they agree is no independent review.

On the other side, two sessions that go on with the same earlier one are one line, also if the offer came after they parted. Neither can take up what the other offers. One of the roles then needs a session of another line.

**A result names the offer that is accepted now**, and is refused with any other. If a newer version waits, the result says nothing about that one, and the lists show it as not satisfied. Who accepts the newer version has taken that one up. If the work was still done for the older one, the text of the result says so.

**A result is a report, and no evidence that an offer was fulfilled.** (l) says which offer was accepted when the result was written, and not for which one the work was begun. After "accept V1, start, amend, accept V2" the result has to name V2, also if all of the work was for V1, and exact tests and a review of the commit need not notice that. They do not prove for which offer the work was begun. A result is never refused for it, since Eng must always be able to say that it stopped. So a project that credits work to an offer has to follow the chain itself:

1. from the work to the very attempt that made it, by its start ID
2. from that start to the revision that brought it (`against`), which never changes
3. from that revision to the one offer that it names, of the same task

That offer is the one that was worked on. The newest evidence, another start that was made for V2, or a later approval proves nothing of it. If a step is missing, it is unknown for which offer the work was done, and the project decides what then.

**An accepted task leaves that state only by a result**, also when Eng stops the work. It cannot be declined or closed. If Research wants it stopped, it says so in an amendment.

**Challenges.** A challenge names the offer, accept, decline or result that it questions, which can be an older one, and is addressed to the role that wrote it. An answer or a challenge cannot be challenged. Whoever is not content with an answer challenges the entry again. It does not move the head, so it never makes another's write stale. **It stays open until an `answer`, offer, accept, decline or result of the addressed role names it as answered, or the task is closed.** `answer` is there because the others do something else besides: without it, Eng could not say why it accepted a version without taking up the newer one that waits. A role can only answer challenges that are addressed to it, and an entry that names another one is refused. One that is unknown or no longer open is refused. That is checked after rule 3, so repeating the request that closed a challenge gives the first receipt. An entry that was written without knowing of a challenge does not answer it. A close has to name every open challenge, or it is refused and shows them. This is the only write that a challenge can hold up. A close ends challenges and answers none.

**What is open, and for whom.** `inbox` (read, any session of the project) lists by role:

- offered and accepted tasks, for the home role
- declined and returned tasks, for the offering role, until it closes or amends them
- open challenges, for the role that they are addressed to

So a task that is not closed always waits for one role. Apart from that, `inbox` shows a role two things for which nothing waits, and which nobody has to confirm:

- **what it has asked for**: the open tasks that it offered and that wait for the other role, with their state, and its own challenges in open tasks, with their answers
- **the ten tasks closed last in which it had a part**, that is, wrote an entry or was the home role, with the same details. Otherwise an answer that is followed by a close at once would never be seen. Older ones are found with `read`.

**Who gets a hint.** Every write that counts gives one to each of these roles, and never to the one that writes:

- an offer, new or amended: the home role
- a decline or a result: the offering role
- a challenge: the role that it is addressed to
- any entry that answers challenges, and a close that ends some: each role that asked one of them

That holds also if the state stays the same, as with a second result. A repeat gives none. An accept that answers nothing gives none either: the offering role sees it when it reads.

**A role with open tasks cannot be deleted.** If the project defines a role that offered a task which is not closed, or that such a task is for, or that has an open challenge on either side, ono refuses to delete the role and names them. Otherwise an accepted task would wait for a role that nobody can be given. A role that is only vacant is no trouble: the next holder finds everything.

**Accepting and the handoff record.** The order is fixed: first `accept`, then a record of [RFD 0016](RFD0016-handoffs.md) for the same task that names the accepted offer in its evidence, as section 6 there says. The inbox says **who took the task up, and which version**. That record says what is being done, and `decision` still leads to the project's own decision.

- `accept` permits no start. A start needs the record, and whatever the project asks for.
- If Eng is replaced between the two, the new holder finds the task accepted, with no record. **That does not prove that nothing was started.** It first asks the project and ono what is known of the task, writes a record, and holds the task if that leaves a question open. Where a project still keeps starts elsewhere, that place counts.
- The inbox never looks at the records, and the library `ono-handoff` knows nothing of the inbox. **The tools of the record look at the inbox in two places**: when a record with a new ordinary start is committed, `ono-otp` checks in the same transition that it names the offer that is accepted now, and `status` says whether the entry of that offer is whole (RFD 0016, sections 6 and 9). That changes nothing in the inbox, and no head of one is a head of the other. A task on both lists is no contradiction: one is about the agreement, the other about the work.
- Delivery and reading accept nothing.

**5. Reads.** `inbox` lists. (`read` is about the inbox. The handoff record has `status` for that, RFD 0016.) `read` gives either one entry whole, by its digest, or the history of one task, also of a closed one: its entries in order, its state, head and challenges. Both are for any session of the project, so a worker or a reviewer can read exactly the version that it was given. A digest is only answered if a committed entry of this project has it. `inbox` takes the order from `ono-otp` and the entries from the store. Without a connection writes are refused, and every read shows only the local entries of this project, marked "not verified, may be incomplete". It cannot say which of them count or in what order. Nobody may conclude from it that nothing is open, or that a task does not exist. An entry that is missing or does not match its digest is shown as damaged. That concerns this task only, and stops nobody from writing on it.

**6. Hints.** One "your inbox changed" for each role that rule 4 names, merged, with no text of an entry. A lost one loses nothing, because every start, transfer and normal wake reads the inbox first. It must never go to `unresolved`, where a person has to settle it. So it is no ordinary wake: one of those goes there after ono has given up on it twice. A hint that ono gives up on is dropped.

## 3. Which agent in a tab calls

The caller check of RFD 0013 finds the tab. A tab can have several agents: the main agent, which can hold a role, and its subagents, which cannot. It can also have more than one conversation.

**A write has a check of its own**, and does not take over `report::whose`, which serves `report_status` and lets other harnesses in. All of this has to hold, or the write is refused:

1. **The process.** The tab's own agent process has started the server itself (`caller::started_by`). `session_of` is not enough, since it takes anything below the tab.
2. **The session.** It has not ended, `onod` manages it, its conversation does not go on in the background, and it is no copy of another. `report::whose` asks the same today. New is that its first session is known (rule 4).
3. **The sign** that the main agent of this very conversation made the call. Each harness has its own, below. It also names the conversation, which `onod` passes on with the write (rule 4). A harness without a sign is refused, so `agy` and Pi are.

Reads need no sign, since any session of the project may read. `report_status` stays as RFD 0013 has it: nothing here opens it to Codex.

**This stops an agent that uses the tools as they are, by mistake or because it was told to.** It does not stop one that sets out to get around it (below).

What is "seen" here is in [the probe](../research/2026-12-30-codex-caller.md). None of it is built.

**Codex.** RFD 0013 refuses it. The inbox needs it, since a role can be held by a Codex agent.

- `started_by`, as it is, accepted the server of a Codex that runs in a tab with `--no-daemon`: after a start, a resume, a launch through npm's `codex`, and after the server was killed and started again. It refused the servers of Codex's shared background service.
- A subagent has a server of its own that is also a child of the tab's Codex, so that check accepts it. But each call says whose it is. **`thread_source` in `x-codex-turn-metadata` has to be exactly `user`.** It was that for the main agent, and `subagent` for a subagent.
- That is not enough. By Codex's source, a thread that the terminal UI forks or starts is `user` as well, in the same process. So **`thread_id` in the same object has to be the conversation that this tab is in now**, as `onod` knows it from the hooks. For the main agent the two were equal, also after `/fork`, `/new` and a `/resume` of the first thread. It must not be `session_id`: a subagent's call has the main agent's there.
- Any other value is refused, and so is a call that lacks one of the two, the key or the object.
- The approval reviewer has no MCP servers, so it cannot call (read in Codex's source, not run).
- **How `onod` knows the conversation.** Changing it sends no hook. The first prompt after that does, and it came before the call each time. So `onod` notes the ID with every `UserPromptSubmit`, and not only with `SessionStart`, which a `/resume` does not send. Hooks with an `agent_id` are a subagent's, with the main agent's ID, and are left out.
- **For this note `onod` takes a hook only if `started_by` puts it in the tab**, as for Claude Code below. Not `session_of`, and not the way by which hooks of Codex's shared service are taken. Other uses of these hooks may go on as today, so the note is one of its own and not the conversation in `onod`'s log. Otherwise any script below the tab could name a conversation and say `startup`. If a hook is refused or missed, the note is old, and the write is refused.
- **Only a conversation of known origin may write**, and a copy may not, as with Claude Code. After `/fork`, `SessionStart` says `fork`. `onod` does not read that for Codex today. Whoever goes back to a fork later sends only a prompt, so `onod` keeps the origin, also over a restart of its own. It keeps it **for the session and the conversation together**, so what began in another tab counts for nothing here:
  - It began in this tab, by a `SessionStart` with `startup`: it may write. That is so for a new session, and after `/new`, where `onod` keeps the session and its role. `onod` cannot know the ID at the launch, since Codex chooses it and says nothing before the first prompt.
  - It is a fork: it may not.
  - `onod` resumed the session, by `ono restart` or `agents_wake`: **the successor inherits what its predecessor knew of this very conversation**, and nothing else. That `onod` resumed it proves nothing. Otherwise a restart would turn a fork into a conversation that may write.
  - Anything else is unknown, and may not: a conversation of another tab that a person resumed here, one that was opened with `ono open --resume`, one that began before its agent was adopted, or one whose first hook was missed. `/new` helps, or a new session.
- **Its hooks pass `started_by`, if the command ends in `ono hook`.** Codex has no exec form for hooks. It runs the command as `$SHELL -lc`, so the result depends on the person's shell. With zsh the form that `ono hooks install` writes today was accepted, for `SessionStart` and `UserPromptSubmit`, also with a redirect and with npm's launcher. With `|| true` or `; true` it was refused. **`ono hooks install` should write `exec ono hook …`**, which says it outright and does not depend on how a shell ends. Codex trusts a hook by a hash of its definition, so a person has to trust the changed one once more. Other shells and Linux have to be tried before Codex may write there. Where it does not work, writes are refused.
- After `codex resume <id>` the ID was the same, and `SessionStart` said `resume`. So a successor can look up what its predecessor knew of it.
- To build: `ono mcp` passes on those two values, and not only the names of the keys as today, and `env_vars` passes `ONO_SOCKET` to the server. `onod` starts Codex with `--no-daemon` already. A Codex that runs in the shared background service stays refused, also if ono adopted it.

**Claude Code.** The call alone does not tell: the main agent and a subagent call through the same process, with the same keys. A `PreToolUse` hook does. Its input has an `agent_id` only for a subagent, and its `tool_use_id` is the call's `claudecode/toolUseId`. That was so in the terminal UI for the main agent, also after `/compact`, after a resume and in a turn that a background agent had opened, and for foreground, background and forked subagents, a workflow agent and a teammate in the same process.

The launcher pre-allows only `mcp__ono_report__report_status`. The operator's Claude Code permissions apply to every `ono_handoff` call, including reads. Interactive sessions may prompt. The hook identifies the caller and grants no permission to use a tool.

**So `onod` accepts a write only if the hook has vouched for it:**

1. The hook runs for the writing tools of `ono_handoff` and no others. It tells `onod` the `tool_use_id`, the tool, the conversation (`session_id`), and whether there was an `agent_id`. A word without a conversation counts for nothing. It runs to its end before the call reaches the server.
2. **`onod` takes the hook's word only if `started_by` puts the hook in a tab.** Not `session_of`, which other hooks may go on using, and not the way by which hooks of a background agent are taken. Otherwise any script below the tab could vouch.
3. `ono mcp` passes on the call's `claudecode/toolUseId`.
4. `onod` accepts an ID **once**, only for the same session and tool, and only for a short time. It keeps such IDs in memory, and drops them when the session ends or the tab gets another root process. If `onod` was restarted in between, the call is refused and made again.
5. **"A subagent" beats "the main agent"** for one ID, in whichever order they come. So `onod` keeps the refusal too, for as long.

**In Claude Code the hook has to be one command in the exec form** (`command` and `args`). With a redirect, a pipe or `|| true`, a shell stands between Claude Code and `ono hook`, and `started_by` refuses it. The form that `ono hooks install` writes today passed on macOS, because that shell ran its only command in its own place. Another shell need not do that, and Linux was not tried. `ono hooks install` knows its own entries by `command`, and has to learn the new form.

A repeated call has a new `tool_use_id` and runs the hook again, so using an ID once blocks no honest repeat. Whether it is an exact repeat is judged after that, by the operation ID (rule 3).

A hook that refuses subagents by itself would be less to build, but it fails open: where hooks are turned off, every subagent passes and `onod` cannot tell. With the rule above, no hook means no write.

The vouching gets a spec and a drive of its own: no write without a word for this ID, session and tool; none twice; none after a subagent's word, in either order; none after a restart, the end of the session or the time limit. Each has a mutant, and one more takes the hook's word by `session_of`. It covers Codex's conversations too: no write from another conversation than the latest, from a fork, also after going away and back or after `ono restart`, or from one of unknown origin. The mutants compare `session_id`, listen to `SessionStart` alone, note a subagent's hook, take a hook by `session_of`, forget a fork, take every resumed conversation for a good one, and share the origin between sessions.

**What this does not stop.** It finds a process and not an intent. What a shell `exec`s is a direct child of the agent and passes the first check, and the signs come from the caller's side. **So any agent in the tab that has a shell can forge a write, a subagent as well as the main agent**: the shell of both belongs to the same process. For Claude Code it takes two commands, one that vouches for an invented ID and one that writes with it. Seen for the main agent's shell in Claude Code: `exec ono hook` and `exec ono mcp` both pass `started_by`. For a subagent's shell nothing suggests a difference. No rule about ancestry can close that (section 7).

**In Codex the sandbox decides.** In its default one (`workspace-write`, network off) the shell tool could not reach `onod`'s socket at all, so nothing could be forged from there. With network access on, both commands passed, and without a written `exec` too, since zsh replaces itself with its last command. A command that a person lets out of the sandbox should behave the same (not run). Codex's hooks and MCP servers are not under that sandbox. ono does not see which sandbox an agent has, and does not count on it.

**Claude Code can be set up to the same effect, and is not by default.** With `sandbox.enabled` on macOS, the shell of the main agent and that of a subagent could not reach `onod`'s socket, while `ono mcp` and `ono hook` still did. A command can ask to run outside of it (`dangerouslyDisableSandbox`), unless `allowUnsandboxedCommands` is `false`. It has a price: no `ps`, no Unix sockets of its own, no writes outside the folder, and network only to allowed hosts, so some of ono's own tests fail in it. It is a choice for whoever sets up the machine, and no condition for writes.

**Not tried.**

- Both: an adopted agent, Linux, remote hosts, other versions.
- Codex: the sandboxes `read-only` and `danger-full-access`, a command that is let out of the sandbox, the shell of a subagent, other shells than zsh; `/clear`, a thread that goes on working after the terminal UI has left it (it should be refused, since its ID is not the latest), the agent command center, a turn that no prompt opens; a `codex` that its shell starts, a call from `/review` or a side chat, a call that is abandoned by a time limit or by the end of the session, npm's launcher where it has to keep `node` as the parent.
- Claude Code: whether `session_id` in the `PreToolUse` hook is always that of the conversation in which the call is made, also after `/clear`, `/resume` and a restart that opens a copy (rule 4 needs it, so this comes before any code); the shell of a subagent, a teammate in a process of its own, compaction that starts by itself, a `/fork` typed by a person, a subagent of a subagent, a subagent that is resumed.

Until its sign is built and checked, writes from a harness are refused.

## 4. The model

It comes first, and is reviewed by a different model before any code. Git is only "the entry is stored and whole, or damaged, or not there".

- **State:** three sessions, and four in one model, two or three roles, two tasks with their states, latest and accepted version, stored entries, the committed order, open challenges, hints, requests and replies on their way. Sessions end and others go on with them, they get another conversation, `ono-otp` erases them and `onod` forgets them, and `onod` is upgraded and rolled back.
- **Holds always:**
  - (a) Nothing was committed in a role's name by a session that did not hold it at that step.
  - (b) One operation has at most one effect, and an exact repeat by a session that has not ended gets its first receipt, also if the entry was damaged since, the role moved, or the session went to another project.
  - (c) Every committed entry was stored and whole when `onod` asked for the commit. `ono-otp` knows nothing of the store, so it can be damaged on the way. If it is damaged or gone, now or later, the task is shown as damaged.
  - (d) A connected read shows every task that is not closed to the role it waits for, every open challenge to the role it is addressed to, and to each role what it has asked for, with the answers, whatever became of the hints.
  - (e) No crash and no lost hint holds a task or waits for a person, and one task never holds another.
  - (f) A write against an old head never changes the task.
  - (g) An unverified read never says "nothing open".
  - (h) A challenge or an answer never changes the head, the state, the accepted offer or a newer one that waits. So another's write against that head still succeeds, except a close after a challenge.
  - (i) An operation ID with another request or from another session is refused.
  - (j) An open challenge ends only by an entry of the addressed role that names it, or by a close that names it.
  - (k) An accepted task stays accepted until a result, and every task that is not closed waits for exactly one role, apart from challenges. The project has every role that offered such a task, that it is for, or that asked or is asked in an open challenge.
  - (l) A result names the offer that was accepted at that step.
  - (r) No accept and no decline was written by a session of the line that made the offer before it, nor in the conversation in which that was made, nor in a copy of it, whatever was erased, forgotten or rolled back since. A copy in another line is left out (rule 4), and one model shows that it does take up the offer. So (e) and (k) mean that a holder of the role who did not make the offer can go on.
  - (s) Every new offer and every challenge names a role and counts in its name, and the caller held it.
  - (t) The first session of every session is known, unless an older `onod` has forgotten one. So nobody is locked out by an erase, or by what `onod` forgets.
- **Mutants, each has to break the one named:** believe the role that the caller states, take an ended or archived session for a holder, check and commit in two steps (a); a repeat has a second effect, or is refused because of damage, or because the project is checked before the operation ID (b); commit before the entry is durable, or take a damaged entry for a stored one (c); list only what had a hint, or leave out the answers to a role's own challenges (d); one damaged entry fails the whole list, or a lost hint goes to `unresolved` (e); ignore the head (f); report an unverified read as empty (g); a challenge moves the head, or an answer takes up the newer version (h); answer an ID that comes with another text, with the same text and another tool, offer or challenge, or from another session, with the earlier receipt (i); a new head ends all challenges (j); a close or a decline takes an accepted task, or a role is deleted that has an open task as its home role, that offered one, or that asked an open challenge (k); a result may name any offer of the task (l); whoever offered accepts, or its successor does, only the conversation is compared, or only the first session, the two are looked up when somebody accepts and not kept, the conversation is that of the tab and not of the call, the way back goes through the sessions of `ono-otp`, or `onod` forgets one without a note, and the last that is named passes for the first, or an older `onod` does not file whom a session goes on with (r); the way back goes through the sessions of `ono-otp`, or `onod` leaves no note in one of the three ways, each by itself, or only if somebody goes on with the session by then, and whoever has a gap is refused (t); a write counts in another role of the caller than the one it names, or `ono-otp` picks one where none is named (s); a holder of both roles answers in the one that was not asked (e); a repeat in the name of another role gets the first receipt (i).
- **Reachable:** a former holder is refused, and accepted again after A → B → A; a write is committed just before a transfer and the new holder sees it; an offer comes while the role is vacant; a reply is lost, the role moves, and the repeat gives the first receipt; a successor repeats it and is refused; a challenge and an amendment cross, and the challenge is still open; a result names the accepted offer while a newer one waits; a damaged entry beside a healthy task; a session goes to another project, and its repeat gives the first receipt; one entry answers challenges of two roles, and both get a hint; an answer and a close come before the asking role reads, and it still finds the answer; a repeat that puts its damaged entry right; Eng answers a challenge while a newer version waits, and the asking role finds the answer; a decline and an accept of the same head cross, and one is refused; an accepted task with a newer version waiting, then a result for the older one; one session holds both roles, is refused its own offer, and accepts what another session offered; a successor is refused what the earlier session offered, also as the third one, when the second was erased, and when only a note is left of the second and the conversation is another one by now; a session of another line is refused, because it has the conversation of the offer; after an offer, a rollback and an upgrade, a session that the older `onod` opened to go on with an erased one accepts what another offered; an older `onod` leaves a gap.

Then the real `ono-otp`, `onod` and store are driven with the steps that the model picks. The drive has to notice when (a), (b), (c), (i) or (j) is broken in the code.

## 5. Scenarios to close

- **1 · Cold inbox.** Research offers and its tab ends. Eng is replaced. No hint arrives. The new holder lists the task with its acceptance reference.
- **2 · Former holder.** A declines while the role moves to B, in both orders, and A → B → A. An ended or archived A is refused, also for a custom role.
- **3 · False name.** No role, a script in a worker's shell, a made-up role, an old tab of a worker, Codex's background service: refused, nothing committed.
- **4 · Crash and lost reply.** Cut after the entry is stored, after the commit and before the reply. Repeating gives one entry and one receipt. After `ono restart` the successor is refused and finds the entry. Nothing is held.
- **5 · Amendment.** Research amends while Eng writes a result. The result is refused as stale, then written on the new head, naming the offer that was accepted, which is now the older one. A challenge in between disturbs nobody, and is still open afterwards.
- **6 · Vacant role, lost hint, no connection.** Offers are found later. Offline reads are marked.
- **7 · Damaged entry.** One entry is gone. That task says so, the others go on.
- **8 · Accepted.** Eng accepts and is replaced before there is a handoff record. The new holder finds the task, looks for a start that is not on record, and writes one. If it cannot rule out a start, the task is held. Research amends. The new holder sees that a newer version waits, cannot decline, and accepts it or returns a result. Research closes. At no step is the task on nobody's list.
- **9 · Work for an older version.** Accept V1, start, amend, accept V2, and a result that names V2 for the work of V1. ono takes the result. Whoever follows the chain of rule 4 finds V1, and must not credit V2. Beside it two that are right: V2 only waits, and the result and the work are both for V1; and V2 is accepted and has a start of its own, made after a record that names V2.
- **10 · One session with both roles.** It offers as Research and tries to accept as Eng: refused, also after `ono restart`, after two of them with the session in between erased and forgotten by `onod`, after `/clear` and a restart, and after a rollback and an upgrade. A person resumes its conversation by hand, and the agent is adopted and given Eng: refused too. The orchestrator gives Eng to a session of another line, which finds the offer and accepts it.

## 6. Considered and dropped

- **Admission, then Git, then a receipt** (the first draft). A crash or an ordinary amendment in between leaves an open admission that nobody can close.
- **Store everything and let the reader decide.** No clock says whether a local write came before or after a role change in the cloud.
- **A short lease of the role for `onod`.** Fewer round trips, but it needs revocation, waiting when offline, and care with sleep. Writes are rare here.
- **An epoch for each role.** Not needed once the check and the write are one step. If A gets the role back, A is the rightful holder, and the head check stops what is stale.
- **Acceptance only in the handoff record** (the third draft). Accepting and declining then had no common order, so a task could be both.
- **A new head ends every challenge.** One that crossed an amendment would vanish unread.
- **`ono-otp` stores a conversation with each session**, inherited from the one it goes on with (rule 4, until 2026-12-31). `ono-otp` does not know an erased session, so some conversations were unknown. An offer from one of those could be accepted by another of the same line. The upgrade had to guess for stored sessions, which could split one line in two, or lock a session out for good after a rollback. Refusing offers from the unknown as well would have closed the first gap and made the second worse.

## 7. What it does not do

- **It proves who writes and that they hold the role, not that they got it rightly.** Who may give a role is decided in RFD 0018: the orchestrator. As long as that is not built, any agent with the account's token can still do it, so the inbox is not used live before that.
- **It does not stop an agent that forges a call from a shell**, neither the main agent nor a subagent. Section 3 refuses a subagent that calls the tools as they are, which could otherwise decline in the role's name. A command that a shell `exec`s, and that makes up the sign of a main agent, passes, unless the harness's own sandbox keeps the shell from `onod`'s socket, as Codex's default one does. So an entry shows which session wrote it, and is no proof against its own agents. RFD 0013 has the same limit.
- It starts nothing, and does not limit how much is started.
- It is for roles of one project whose holders are on the machine that has the store. Workers without a named role, other projects, Pi and `agy` are left out.
- It does not protect against a hostile process of the same user, which can change the store itself.

## 8. Open

- How long a commit takes over the connection to `ono-worker`.
- How many entries `ono-otp` keeps, closed tasks and operation IDs included. That needs a measurement. When it is full it refuses, and never drops anything silently.
- Tools to publish and read handoff records (RFD 0016, section 6). They need the same caller's identity, so they should be planned together.

## 9. Amendment: a worker hands in what it did

- Status: Proposed on 2026-12-30. An independent critic of another model found it needed, and asked for changes twice. The three of the first round are closed. The one of the second, that `answer` must not mix two things, was made as it proposed. A reviewer found that sound, asked for a missing mutant and some details, and approved the section on the same day. There is no model and no code. The inbox can be built without it

### The problem

A worker has no named role, so by section 2 it can write nothing. `report_status` takes 300 characters, and what it says is a claim and no evidence (RFD 0013). If only Eng can write, a finished piece of work is nowhere until Eng wakes and reads the worker's tab. If the tab closes before that, it is in a transcript that nobody is told to read.

### The decision

**A worker can hand in a text for a task.** It lasts, waits on Eng's list until Eng has answered it, and accepts nothing.

One more tool, whose name the user chose on 2026-12-31, and one more use of `answer`:

| Tool | Who may | Allowed in | State afterwards |
| --- | --- | --- | --- |
| `deliver` | the main agent of a session of the project that has not ended or been archived, in a project that is not archived | all but closed | unchanged |
| `answer`, to a delivery | the home role. Names one or more open deliveries of this task, each as `taken` or `sent back`. Its text gives the reasons | all but closed | unchanged |

- **One call of `answer` is either for challenges or for deliveries, never for both and never for neither.** The two have different rules: challenges are answered by the role that they are addressed to, and deliveries only by the home role, with a verdict for each. If one call could name both, the check for one would let the other pass, and a correction by a worker would refuse Eng's reply to a question. Each call is about one task, like every write. `onod` refuses a call that names both or neither before it stores anything, and `ono-otp` refuses it too and applies to each kind its own check.
- **Neither moves the head.** So they never make another's write stale, and several workers can deliver at once.
- **A delivery stands alone.** It names the offer that the worker was given, by its digest, and says what was done, the exact commits, what was checked with which outcome, and what is open. ono checks that the offer is one of this task, and nothing else of it.
- **It is written like every entry**: stored first, then one transition in `ono-otp`, which checks the conditions of the table. The caller rules of section 3 and the repeats of rule 3 count unchanged. The fields, which the digest covers: `deliver` passes the offer and, for a correction, the earlier delivery. `answer` passes the challenges, or the deliveries with a verdict for each. The reasons are in the text of the entry, so `ono-otp` never has them. `result` and `close` also pass the open deliveries that they leave open or end. `deliver` and `answer` pass no head. Lists of deliveries are sorted by their digest first, like those of challenges, each with its verdict.
- **A correction is a new delivery that names the earlier one.** Only the same session can do that, and only while the earlier one is open. The earlier one then leaves the list and stays in the history. A successor after `ono restart` is another session: it delivers anew, and both are on the list.
- **A session can deliver ten times for one task, corrections included.** The number is a proposal. Without a limit on all of them, a worker that goes on correcting could make every answer, result and close come too late, and fill `ono-otp`.
- **`taken` means that Eng goes on with it.** It does not say that the work is right, reviewed or landed. `sent back` starts nothing either. If the worker is to go on, Eng prompts it, and that is a start of its own.

**No delivery is lost unseen.** It ends only by an `answer` of the home role that names it, by a correction of the same session, or by a `close` that names it. A `result` and a `close` are refused as long as a delivery is open that they do not name, and show it. A result that names one says that it was left open, and it stays on Eng's list. A close ends it for good. `onod` refuses a request that names a delivery twice before it stores anything, as with challenges. One that is unknown or no longer open is refused after rule 3.

### Who delivered

`inbox` and `read` show the session, its name, and the session that it was resumed from. **They do not say whether it was started for this task.** That is no condition either: `ono-otp` does not know the starts, which are in the records on the machine (RFD 0016), and a delivery permits nothing. Whoever answers it compares the session with the starts in the record.

The first draft had `onod` work that out and show it. It can be wrong in both directions: a key of `agents_create` can be used again after its tab never opened, a prompt that names a session can have been cancelled or taken by another one, and a worker that was woken or restarted is a session that no start names. A hint that can be wrong is worse here than none.

### What follows

- `report_status` stays as it is. It wakes Eng, and the delivery is what Eng then reads. A worker delivers first and reports after that.
- A delivery gives the home role a hint, in addition to the list in rule 4, unless the home role itself delivers. An answer to a delivery gives nobody one. The worker holds no role, and nothing waits for Research.
- **A worker whose harness cannot be checked by section 3 cannot deliver.** For `agy`, RFD 0013 refuses a call with a `parent_conversation_id`. That has to be shown for these tools too. Pi stays out. What such a worker did goes through Eng, as today.
- A session of the project that has nothing to do with the task can deliver. It is shown by whom, and the limit above holds for it.

### The model

An extension of `specs/handoff-inbox.spock`, or one of its own with the state of a task as it is there.

- **Holds always:**
  - (m) A delivery, or an answer to one, never changes the state, the head, the accepted offer or a newer one that waits.
  - (n) Every committed delivery is on Eng's list until an answer by the home role, a correction by the same session, or a close that names it. So (k) reads "apart from challenges and deliveries": a task that Eng has returned can wait for Research, and a late delivery for it for Eng.
  - (o) No result and no close was committed while a delivery was open that it did not name.
  - (p) A delivery was committed by a session of the project at that step, with neither of them ended or archived, and is shown as that session's.
  - (q) A session has at most ten deliveries in one task.
- **Mutants:** a delivery moves the head (m); a new head ends the deliveries, a session ends that of another, or a role that is not home to the task answers one because a challenge is addressed to it (n); the home role ends a challenge to another role because it answers a delivery (j); a result ignores one that came in between, or a close does (o); an ended or archived session delivers, a session of another project delivers, a session delivers in an archived project, or the text says who it is from (p); only open deliveries are counted (q).
- **Reachable:** the worker's tab ends right after the delivery and Eng is replaced, and the new holder finds it; a delivery and a result cross in both orders; two workers deliver for one task; a delivery comes after the result, and Eng answers it; a correction and an answer cross, and the answer is refused and made again; an answer is repeated with the other verdict under the same ID, and is a conflict; an open challenge and an open delivery in one task, answered by two calls of two roles; a delivery for an offer that is not the accepted one any more; a reply is lost and repeated.

### Considered

| | Why not |
|---|---|
| Give each worker a named role | A role has one holder and lasts. A worker is one of many and ends |
| Only the session that a start names may deliver | `ono-otp` would have to know the starts, or believe `onod`. A worker whose start was forgotten could not hand in its work, which is when it matters most |
| Let the worker write into the task's record | The record is the owner's word on what was started. Two kinds of writers would share one tip |
| Let Eng answer by `accept` or `result`, as with a challenge | They move the head, and an `accept` takes the latest offer. Eng could not answer a worker without accepting a newer version that it has not looked at. `answer` came into section 2 for the same reason |
| A longer `report_status` | It is typed into Eng's prompt. A text by a worker belongs where it is read on purpose, and lasts |

### Open

- How many deliveries a session needs. Ten is a guess.
- `agents_get` could show the key that an agent was created with. `ono-otp` keeps it (`creations`), and no tool shows it. Then a holder of a role could compare it with a start in the record. That helps after every takeover, and not only here.
