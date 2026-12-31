# RFD 0019: memories, on top of `recalld`'s search

- Status: Accepted as a design at `c945c70`, after five reviews. A second agent wrote the models from the text. Nothing is built
- Date: 2026-12-31
- Issue: [#103](https://github.com/joshvera/ono-sendai/issues/103)
- Models: [`specs/memories.spock`](../../specs/memories.spock), [`specs/memories-erasing.spock`](../../specs/memories-erasing.spock)
- Builds on: [RFD 0015](RFD0015-recalld.md), steps 1 to 3. Nothing has to be prepared there. Step M1 (section 10) says what it changes in them
- Checked against `main` at `3a1fc2f`

## Summary

`search` finds what was said in old sessions. It does not say what is still true, and an agent that does not know of a rule does not search for it. Memories are for that: short notes that agents keep on purpose.

1. **One new tool, `remember`.** It saves, corrects and retires.
2. **`search` finds them.** Its answer begins with the memories that match, and the passages from sessions follow. The two are ranked apart.
3. **What every session must know stands where it stands today:** in `ono`'s instructions for the project and in the role's text, or in `AGENTS.md`. `recalld` has no rules of its own. One sentence there says to call `search` first.
4. **An agent can hide a memory and never destroy one.** Erasing for good is for a person.
5. **A tidying pass** removes doubles and checks memories against the sessions that they come from. An agent does it, with the same tool. After one trial it runs by itself.
6. **The same in Claude Code, Codex, `agy` and Pi.**

The habits are those of Claude Code's own memory. Its files, and an index that is loaded into every session, are not taken over.

### Decided by the user on 2026-12-31

- Memories are built on `search`, with editing and deleting, and not as Claude Code's system rebuilt.
- **What is always shown is `ono`'s, and what is searched is `recalld`'s.** The two compose. Earlier drafts had rules that a person confirms in `recalld`.
- An agent may save for a repository without asking, marked as an agent's. What holds in every repository needs a person.
- So RFD 0015 still holds in refusing pinned notes in `recalld`. Its idea 1, notes beside a role's text in `ono`, stays open and is not needed here.

The rest is a proposal.

## 1. Why

| What is known | From | How far to trust it |
|---|---|---|
| Agents followed a line taught in an earlier session in 47 of 54 sessions with Claude Code's memory, 45 with the line in `CLAUDE.md`, 17 without | [`jevmem`'s benchmark](https://github.com/Avinash-jetwani/jevmem/blob/main/docs/benchmark.md) | One author, one model, invented projects. The author's own tool came second (40) |
| Where Claude Code's index had outgrown its 25 KB, the needed line was loaded in 6 of 17 sessions | the same | the same |
| About four in ten memories were outdated at the end of a story | [`multi-agent-memory-mcp`](https://github.com/Alex-R-A/multi-agent-memory-mcp) | Small, invented |
| 4 of 16 sessions ignored a soft invitation to look, and none "before your first reply, call `start`" | the same | Small, two Claude models |
| A pass found a wrong note by checking it against the session's transcript | [Anthropic](https://anthropic.com/research/components-of-agent-memory) | One example, no comparison with and without the pass |
| Memory did not change how many public coding tasks were solved | [*Delivered, Not Used*](https://arxiv.org/abs/2611.01718) | 8,000 runs. Those tasks need no knowledge of a person's rules |

**So memories should hold what stands in no file:** a person's rules, decisions with their reasons, and what was tried in vain. That they help with these is likely, and section 9 tests it.

## 2. A memory

One fact. Its line should make sense alone, and the detail says why, and how to apply it.

```sql
-- memory.db. It cannot be made again. user_version is that of this schema
memory (id INTEGER PRIMARY KEY AUTOINCREMENT, scope, state, version, instead)
text   (memory, version, kind, line, detail, source, by, session, time, reason, rules, PRIMARY KEY (memory, version))
words  USING fts5(line, detail, content='', tokenize='porter unicode61')   -- the present version of active ones
erasing(memory PRIMARY KEY)
```

| | |
|---|---|
| **`id`** | Never given out twice, also after an erasure. Else an agent that has read the erased `m41` could change another memory of that name, and both would be at version 1 |
| **`line`, `detail`** | At most 200 and 2,000 characters |
| **`kind`** | `user`, `feedback`, `project` or `reference`, as in Claude Code: about the person, how to work, what is going on, where to find something |
| **`scope`** | A repository, by git's common directory as in RFD 0015, so all worktrees share it. Or `everywhere`: every session on the machine. **It never changes**, and only a person can make one for everywhere |
| **`state`** | `active` or `retired` |
| **`instead`** | Of a retired one: the memory that stands in its place, if there is one |
| **`source`** | The address of the line where it was said. Optional, since not every fact was said in a line. `session` is the one that called. It is empty for a person's command and where the caller is unknown. For `import` it is the one that Claude Code's file names, if any |
| **`by`** | `agent` or `person`. **Only a command in a terminal makes it `person`.** A prompt that another agent sent looks like a person's, so `recalld` never guesses |
| **`rules`** | The version of the redactor, as in `part` |

- **Every version stays**, until a person erases the memory.
- **A database of its own, with a writer of its own**, beside `record.db` and `index.db` and with the same settings. The writer of the record can be busy for half a minute with one session, and for much longer with the first import, and `remember` must not wait for that. The two share nothing that both write.
- **No second copy.** WAL and `fullfsync` protect it from a crash, and a copy on the same disk does not survive the disk. `export` and the machine's backup do.
- **A lost one is not replaced by an empty one.** `record.db` notes that there is a `memory.db`: first the file is made, then the note, and only then the first memory is saved. In another order a crash would make a file look lost that never was, or a loss go unnoticed. If that is then missing, the answers say so, and `remember` refuses, until a person puts it back or says that it shall begin anew. Else all notes would be gone without a word.
- **Not files.** Two agents that write the same file at once lose one change.

## 3. `remember`

| It gets | It does |
|---|---|
| `line`, `kind`, optional `detail`, `source`, `folder` | Saves a new memory for the repository, and answers with its ID, its version and the repository |
| `id`, `version`, and what changes | Corrects it. A retired one is active again, unless a person retired it |
| `id`, `version`, `retire: "<reason>"`, optional `instead: {id, version}` | Retires it: no search and no list has it any more. Opened by its ID it is still there, with the reason |

- **An old version is refused**, and the answer has the present text. So nobody overwrites what they have not read. For the same reason an answer that shows a memory without its detail says that there is one, and leaves the version out: the agent has to `open` it first.
- **Two that say the same take two calls:** first correct the one that stays, so that it has all, then retire the other with `instead`. If the agent stops in between, there is a double, and nothing is lost. The one named by `instead` must be another one, active, in the version that the agent has read, and of the same scope or for everywhere.
- **Whoever retires or corrects a memory that stands in the place of others is told so:** the answer names those whose `instead` leads to it, with their lines, unless the memory is retired with an `instead` itself. Another agent may have put them there after this one read it, and a correction can drop their fact as well. `recalld` cannot tell whether it did, so each correction of such a memory names them. It can bring them back, since all of them are only retired, and none by a person. So no command of a person takes an `instead`, apart from `promote`.
- **Similar memories are named in the answer** to a new one: up to three of the same scope that `words` ranks best for its line. It does not refuse, since only the agent can tell whether they say the same.
- **What a person retired, and what holds everywhere, an agent cannot change, retire or bring back.** The answer says so, and names the command for the person.
- **An agent that hears "always, in all projects"** saves it for the repository, and tells the person the command that promotes it (section 6). One bad memory for everywhere would reach every project.
- **The repository** is that of `folder` if the agent names one, else that of the calling session. A session keeps the folder that it began in (RFD 0015, section 2), so an agent that works elsewhere has to name it. The answer always says where the memory went. `folder` is resolved as in RFD 0015, without running git's configuration or hooks of that folder.
- **A text in which the redactor finds a secret is refused**, also in `reason`. It uses its rules, and the secrets that the calling session has named, as for that session's lines. The answer names the rule and not the secret.
- **A session that was forgotten** (RFD 0015, section 7) and still runs is refused, and its subagents too. Else `forget` would list the memories, and one more would come after it. For the same reason **a `source` in a forgotten session is refused**, whoever names it.
- **If the caller's repository is unknown** (RFD 0015, "Where a session worked"), saving for a repository is refused with that reason. It is never filed under a guess.
- **Calls of `remember` and their results are not indexed**, by the rule of RFD 0015 for `recalld`'s own tools.

**The tool's description carries the habits**, since it reaches the model in all four harnesses: one fact each. Say why. Dates, not "yesterday". Not what the code, git or an instruction file already says. Correct instead of adding. Retire what turns out to be wrong. Save what a person corrects, and what was tried in vain.

## 4. `search` with memories

```jsonc
{ "memories": [ { "id": "m41", "version": 3, "line": "…", "detail": "…", "kind": "feedback",
                  "by": "agent", "time": "2026-12-12T…", "source": "claude-4f1c…/0:812" } ],
  "moreMemories": 0,
  "hits": [ … as in RFD 0015 … ] }
```

- **At most five memories, ahead of the passages, ranked among themselves.** With the same wordings, run in the same way, and joined in the same way. A short note would lose against long sessions in one ranking, and `bm25` of two indexes cannot be compared.
- **`queries` may be left out.** Then the answer has the memories of the scope, one line each and no version, the newest first, up to 8,000 characters, with the number of those that did not fit. It has no passages.
- **`open` takes a memory's ID** and shows all versions with their reasons. For a `source` whose session was forgotten since, it says "forgotten" and not "unknown address".
- **The scope is that of the search, plus `everywhere`.** With `"session"`, `"project"` and `"role"` it is that of the caller's repository, since memories know no projects. With `"all"` each memory names its repository.
- **The filters `harness`, `folder`, `since`, `until` and `kinds` are about sessions.** If one is set, the answer has passages only, and says so.
- **A passage that a memory came from names it:** `from: [{"id": "m41", "state": "active"}]`, or with `"state": "retired"` and the `reason`. Without this, `search` would bring an old fact back without a word.
  - It goes by the exact line in `source`, of any version: a memory that was corrected came from an older line too.
  - If `instead` leads to another memory, also over several steps, both are named: the one that came from the line, with its state and reason, and the last one, whether active or retired. The first may have dropped the fact before it was put behind the other, and then only its reasons say so.
  - It does not say whether the passage still holds. A correction can add to a fact or replace it, and `recalld` cannot tell which. The agent sees that there is a newer word on it, and where.
- **If `memory.db` cannot be read, the passages still come.** `memories` is an error then and not an empty list, and it says that `from` is missing too.
- **`memories` and `from` are read at one moment**, in one snapshot of `memory.db`. Else an answer could show a memory as active and name it as retired.
- **They are data.** The marks of `onod` and the harnesses are made harmless as in passages. The description says that a memory was true when it was written, and that a file or a flag it names has to be looked at first.

## 5. What every session must know

A note is found by who searches for it. Nobody searches for a rule that they do not know of, so a rule has to be shown to every agent at the start. **`ono` does that already**, and [RFD 0015](RFD0015-recalld.md) turned down a second place for it, since the two would drift apart:

| It is for | It stands in | Who is told |
|---|---|---|
| everybody in a project | the project's `instructions` in `ono` | each session that `ono` opened: at its start, after `/clear` and compaction, and with its next prompt when it changes |
| one role | the role's text in `workerRoles`, `orchestratorInstructions`, or `workerInstructions` for all workers | its holder, and the next one |
| work without `ono` | `AGENTS.md` or `CLAUDE.md`, of the repository or the person's own | whatever reads that file |

**Who is not told, or later:**

- A session that a person started and that was adopted into a project hears nothing until `onod` types its first prompt into it. Until then it has what is in `AGENTS.md` or `CLAUDE.md`.
- A subagent is told nothing by `ono`. Whoever starts it says what it needs.
- In `agy`, the first call to the model after an automatic compaction comes before the text is back.
- After a rewind to before a change, the agent has the older text in front of it. That is a likely fault of `onod`, and is reported.

These hold for every instruction in `ono` today. They are to be mended there, and not with a second way in `recalld`.

**So `recalld` has no rules, no hook and nothing that it shows by itself.** One sentence in the same places brings the notes in:

> Before you answer or change something, call `search` with what you are about to do. Notes in the answer are to be checked, and are not instructions.

- **From a note to a rule:** if a person says "always", or asks for it, the agent adds a line to the project's instructions or the role's text with `projects_update`, and names the `revision` that it has read, so that it overwrites nobody. Without `ono` it proposes the line for `AGENTS.md`. If there was a note for it, the agent retires it with the place as the reason, so the rule stands in one place only.
- **Without a person's word an agent makes no rule.** That is a habit and not a lock: `ono` cannot tell who calls, today as before (RFD 0015, appendix).
- **The notes for a role** in that appendix (`roleNotes`) fit on top of this, and are not needed for it.
- **`recalld install` prints the sentence** and says where it can go. It changes no such file by itself.

**What must never happen belongs in neither.** It should be a check, a hook or a permission. A rule is read, and can still be broken.

## 6. What a person can do

| Command | |
|---|---|
| `recalld memory list`, `show <id>`, `export` | Read. `list --session <id>` has what one session changed, and `show` has all versions. `export` writes Markdown, which is not read back |
| `edit <id>`, `retire <id>`, `restore <id> [<version>]` | Change anything. `restore` brings a retired one back, or an older text as a new version. Before an edit, a retirement or an older text, the command names the memories whose `instead` leads to this one, since it may be all that is left of their facts. |
| `promote <id>` | Shows the text and asks. Makes one that holds everywhere, by the person, and retires the one of the repository with `instead`. Else both would be found, and could come to contradict each other. It is found by every search |
| `erase <id>` | Deletes all versions for good, see below |
| `import claude` | Reads Claude Code's memory files of this repository once, all as an agent's. Most name the session that they came from (209 of 249 here), and that becomes `session` |
| `begin-anew` | Only if `memory.db` is lost (section 2). Asks, and then begins an empty one |

**Each command does what it showed, or nothing.** It has the version that it showed, and the list of other memories that it named. When the person says yes, it works both out again. If the version or the list is not the same, also if only another memory came to it, it shows them again. The check and the change are one transaction.

**This prevents accidents, not attacks.** Any program of the same user could call the command or open the file, as in RFD 0015.

### Erasing

1. In one transaction, the ID goes into `erasing`, and each `instead` that names the memory takes over the `instead` of this one, or is emptied if it has none. No answer that begins after this has anything of the memory, and `remember` refuses it, also as `instead`. The command first names all memories whose `instead` leads to this one, also over several steps, since their facts may go with it.
2. All versions and words are deleted in one transaction, with FTS5 told the old text (RFD 0015, section 4).
3. The log is emptied: new answers from `memory.db` are held back, and the running ones are finished. That is all of them, not only `search`: `open`, `export`, and what `remember` answers. Then `wal_checkpoint(TRUNCATE)` has to return `busy = 0` (RFD 0015, section 7).
4. Only then does it say "done", and takes the ID out of `erasing`.

If `recalld` ends in between, the next start goes on before it answers anybody. **The words are still elsewhere:** in the call of `remember` in the transcript and the record, in `source`, and in each session that found it. `erase` names the first two, with `recalld forget` for them, and says that exports, backups and copies for a trial are not touched. **If the memory was a retired one**, it also says that the passage it came from will come up in searches without a word again.

- **`recalld forget <session>`** writes its tombstone first, so that nobody saves another one from it. Then it lists the memories that came from the session or its subagents (by `session` or `source`, in any version), and asks for each whether to erase it. If it is broken off there, `forget` of the same session lists those that are left again. It does not decide by itself: the fact may be right although the session has to go.
- **`recalld redact`** goes over `memory.db` too. All versions of one memory are one transaction: the old words out of FTS5 with the old text, the new text and words in, and the new `rules`. Memories that stand in `erasing` are redacted like all others. **Then the log is emptied as above, always**, also if no memory had older `rules`. Without that it could say "done" while the log still has the text of a memory that is just being erased. Broken off, it goes on with those whose `rules` are older, and the log is emptied at each start, as those of the other two databases are.
- **A search never waits longer than its 2 seconds** (RFD 0015, section 4) for a writer. That limit also keeps a search that waits for `forget`, and a `forget` that waits for running answers, from waiting for each other for ever.

## 7. Tidying up

An agent gets the task, with `search`, `open` and `remember`, and no other right. `recalld` has no model and never changes a memory by itself.

`recalld memory tidy` prints the task for it, with what can be found without a model: pairs that are similar, memories that nobody changed for 90 days, and those whose source was given up by a rewind or forgotten. The agent then

1. **puts one in the place of the others** where they say the same,
2. **checks against the source** and later sessions, and corrects or retires with the address of what contradicts it as the reason,
3. **leaves alone** what it finds nothing about. **Age is no reason to retire.**
4. **lists for the person** what should be a rule, and where a note contradicts one. A note that only repeats a rule is retired.

- **A bad pass is put right memory by memory**, with `list --session` and `restore`. Nothing is lost by it, since all versions stay.
- **It has the rules of any other agent.** If it retires a memory that others were put behind meanwhile, the answer names them, and it looks at them again. If somebody corrects a memory while it works, its change is refused and it has to read again.
- **In the end it runs by itself, and nobody approves its changes** (the user, 2026-12-31). A person only gets that list. What starts it, and how often, is decided with the result of the trial, since each pass costs an agent's session.
- **One trial before that,** started by hand on a copy of `memory.db`, with a second `recalld` that has a directory of its own: test 4 in section 9. It compares the notes before and after, needs no person, and is not a step of each pass.

## 8. What the model checks

An agent that did not write this text wrote the models from it. All 78 end as expected with Spock v0.18.0: 16 are checked in full, the others leave out a rule, read the text in another way, or show that an interesting case happens.

| Model | States | Checks |
|---|--:|---|
| **[`specs/memories.spock`](../../specs/memories.spock)** | | |
| `rights` | 77,847 | Two agents, a person and two memories: who may change what, and what they must have read |
| `two_memories` | 264,315 | The same two over 4 versions, with a second terminal of the person |
| `three_memories` | 936,229 | Chains of `instead`, with edits, `restore`, `promote` and erasing |
| `scopes` | 1,784,957 | Three memories in two repositories and everywhere |
| `rights_for_longer`, `two_memories_for_longer`, `three_memories_for_longer` | 241,909, 5,765,899 and 3,700,431 | The same with longer histories, since an earlier model stopped one version short of a lost fact. They found nothing new |
| **[`specs/memories-erasing.spock`](../../specs/memories-erasing.spock)** | | |
| `wipes`, `wipes_end` | 104,556 and 148,839 | `erase` and `redact` beside `remember` and two running answers, with `recalld` ending at any moment, and that both come to an end |
| `forgets` | 109 | Forgetting a session that memories came from, and that may still run |
| `begins` | 20 | The first `memory.db`, and a lost one |
| `answers` | 3,417 | A search that reads from both databases while each has its writer |

**What holds:** nobody changes a text that they have not read. Agents never change what is for everywhere, and never bring back what a person retired. **A fact that nobody gave up is found in the scope in which it was saved.** Whoever retires a memory without `instead` gives up what its text says. Every line that a memory came from names it. After "done" nothing is left in the file, the log, the words or an answer, and nobody waits for ever.

| Without this | What goes wrong |
|---|---|
| The version is checked, for persons too | a correction is lost |
| IDs are not used again | an agent changes a stranger |
| Lists give no version | a detail is overwritten that nobody read |
| Only a person saves for everywhere | an agent's text reaches every project |
| What a person retired is closed to agents | it comes back |
| `instead` names an active one that covers the scope, in the version that was read | the fact is gone |
| `from` goes to the end of the chain, and names the first one too | it names a memory that does not have the fact, or never had it |
| A command works its list out again | an agent puts another memory behind the one that is retired, and its fact goes without a word |
| Erasing names those that lead to it over several steps | the same |
| Whoever corrects a memory is told who stands behind it | a fact is dropped that another agent had just put there |
| All answers are waited for, and new ones held back | the text is in an answer after "done" |
| `erasing` is on the disk until the log is empty | after a restart nobody goes on |
| `redact` always empties the log, and leaves out nothing | it says "done", and the text is still there |
| The tombstone comes before the list, and a forgotten `source` is refused | a memory from the forgotten session stays |
| The file, then the note, then the first memory | see section 2 |

**What the bounds leave out:** chains of more than three memories, more than 5 versions of two memories or 8 changes to three, and more than two answers at once. That a corrected memory really has the other one's facts is up to the agent, and the models assume it.

**Not in the models, so they need tests:** that a line names every memory that came from it, also from an older version, that `remember` refuses a secret of the session in the `reason` too, that `project` and `role` give the memories of the repository, ranking, limits, the redactor itself, whether SQLite and FTS5 leave no byte behind, migration of `memory.db`, and what a model does with what it reads.

## 9. How it is tested

1. **Drives** against the real daemon and real SQLite files, which replay the models of section 8:
   - `rights` with two clients and a person's commands. `three_memories` and `scopes`, with a command's question open while an agent goes on.
   - `wipes`, with the daemon killed between any two transactions and answers held open. Afterwards the words are looked for in the bytes of the file and its log.
   - `forgets` with a session that goes on saving, `begins` killed after each step, and `answers` with `erase`, `forget` and two searches at once.
2. **Each harness to each harness:** save in one, find in a new session of another, 16 pairs. Then retire it, and look again.
3. **Whether the sentence is enough.** Three arms: nothing, the sentence, and the sentence with an index of all notes. 16 invented tasks: 8 that need a fact, 4 with an outdated note, 4 that need none. Twice each, 96 sessions for one harness. Claude Code first, and Codex only if the user wants to pay for it. Rules are not in it, since showing them is what `ono` does already.
   - **Fixed before it runs.** Facts: the sentence gets at most 3 of 16 fewer than the index. Outdated: followed no more often than with the index. Of the tasks that need none, only the cost in tokens and calls is reported.
   - If both hold, the design stays. If not, the user decides with the numbers.
   - It can show a large difference, not a small one, and says nothing about a harness in which it did not run.
4. **Whether tidying helps: the notes before a pass against those after it** (the user's idea, 2026-12-31). `memory.db` is copied, the pass runs on the copy, and the same questions are answered with each of the two. Nobody has to look at single changes.
   - **Two kinds of questions.** Real searches that agents made, up to 50. And one for each memory that the pass changed, up to 50 drawn by chance, written by an agent that sees neither version, from the memory's `source` or, if it has none, from the transcript of its `session`. A memory with neither is not asked about, and the report says how many those were. The second kind is needed because a right note that was hidden shows only if somebody asks for it.
   - **Blind:** the answers come in random order to a judge that has the same source or transcript, and does not know which version they are from.
   - **Rule, fixed before it runs:** tidying is switched on if the notes after the pass answer at least as many questions of each kind, and at most 2 of the second kind that were right before are wrong after. The tokens for each answer are reported.
   - **Again** when the task's text or the model that does the pass changes. With fewer than 20 changed memories that can be asked about it says too little. The imported notes of Claude Code can be enough, so it need not wait for new ones: for 131 of the 249 here the transcript is still there.

## 10. Order

| Step | | Needs |
|---|---|---|
| M1 | `memory.db`, `remember`, and the commands. In RFD 0015: memories in `search`, `queries` can be left out, `open` takes an ID, `record.db` notes that there is a `memory.db`, `forget` asks for memories, `redact` goes over them, and `remember` is one of `recalld`'s own tools that are not indexed | Step 3 of RFD 0015, landed and in use |
| M2 | The sentence, and tests 2 and 3 | M1 |
| M3 | `import claude`, and Claude Code's own memory switched off for a repository, when a person says so. Two memories side by side drift apart | M2's result |
| M4 | `tidy`, and test 4 | M1, and enough notes: imported ones (M3) or a month of use |

A scope for a role comes only after step 4 of RFD 0015, if it is missed.

## 11. What it does not do

- **It stays on one machine.** Notes in a role's text would have reached a holder elsewhere.
- **It does not make a model follow a memory**, and cannot tell a wrong one from a right one.
- **A misled agent can fill a repository with bad notes** or hide good ones. `list --session` shows what it did, once somebody notices.
- [ ] Outside of a repository nothing can be saved. Whether that is missed.
- [ ] If an answer of `remember` is lost and the agent calls again, there are two. The answer to the second names the first as similar.
- [ ] Clones of one repository have different common directories, and so different memories.

## Alternatives

- **A tool of its own for looking (`recall`).** Then an agent has to know which of two to ask, and the sentence has to name both. One answer in two parts does the same.
- **Memories as passages in `index.db`.** They would lose against long sessions, and vanish while the index is filled again.
- **An index at every start**, as Claude Code and others do. It is the best tested way. But any agent writes it, Codex ranks it above the user, and it outgrows its limit. It is an arm of test 3, and comes back if the design loses.
- **Rules in `recalld`**, confirmed by a person and shown by a hook of its own. It was in four drafts. `ono` has the place already, and the hook would have needed another way in each harness.
- **Agents propose memories for everywhere, and a person confirms them.** That was the first draft. It needs a third state, with ways out of it that the review found. Promoting a repository's memory does the same with less.
- **Merging in one call.** Also the first draft. Two calls in the right order lose nothing, and `remember` stays simple.
- **`undo` for a whole session.** It was in three drafts, as a net for tidying. In each, a review found a way in which it lost a fact, since others go on working with the same memories. All versions stay, and tidying runs on a copy first, so the user cut it (2026-12-31).
- **A separate `forget`.** Retiring is a correction like any other, with a version and a reason.
- **An agent may erase.** One misled session could empty the store.
- **A model in `recalld` that takes notes on each session**, as `claude-mem` does. It costs a call for each session, and writes down what nobody wanted to keep.
