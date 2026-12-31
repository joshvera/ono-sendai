# RFD 0015: `recalld`, a memory of past sessions on the machine

- Status: Draft. Section 6 (wordings, hits of one session) and section 14 (a reranker) were changed after the reranker's test. A review of that asked for corrections, and they are made and not yet checked. The readers and the redactor of step 1 are written. Their review found that a session can be in several files at once and that `agy` names no folder, and sections 2 to 7 answer that. The review of step 2 asked for changes on 2026-12-31, two of them because a secret could stay in the record and because `forget` left something behind. The revised design and model were accepted on re-review. The review of the step 2 implementation asked for changes on 2026-12-31: one bad file could hold up all others, a secret could be stored after a broken-off pass, and the drives did not look at the real state. They are made, and await a second review. Section 12 (projects and roles) was rewritten on 2026-12-31 after the user decided idea 8, and is accepted
- Date: 2026-12-30
- Issue: [#103](https://github.com/joshvera/ono-sendai/issues/103)
- Models: [`specs/recalld.spock`](../../specs/recalld.spock)
- Measurements: [transcripts as a record](../research/2026-12-30-transcripts-as-a-record.md), [embeddings and search](../research/2026-12-30-embeddings-and-search.md), [vectors against keywords](../research/2026-12-30-vectors-against-keywords.md), [a reranker](../research/2026-12-30-reranker-test.md)

## Summary

An agent cannot look up what was said or done in an earlier session, and the harness deletes the transcripts after a while. `recalld` keeps them and lets agents search them.

1. **A daemon of its own.** It does not need `onod` or `ono-worker`, and they do not need it. It uses the transcript readers in `ono-harnesses`.
2. **The record is the transcript's own lines**, with secrets taken out, compressed, in one SQLite file. Claude Code's long results, which it keeps in files beside the transcript, are in it too.
3. **Every answer comes from the record**, never from the harness's file. So whatever an agent is shown went through the redactor once, with all that was known of its session.
4. **The index can be deleted at any time** and is filled again from the record. It is a second file.
5. **A search first copies what is new**, so it finds the turn that it is called in. If it cannot catch up in time, the answer says so.
6. **Agents get three tools**: `search`, `open` and `scope`. What they find is a quote, marked with its source, and never an instruction.
7. **Nothing expires.** `recalld forget` removes a session for good, and `recalld redact` takes out what better rules find.

**This is half of issue #103.** The next holder of a role can look up what the last one learned, if it thinks of looking. A rule that it does not know of, it will not search for. The design has nothing for that. Ideas 1 and 19 in section 15 do.

### What is built now, and what is not

**Part 1 (sections 1 to 11) is steps 1 to 3, and is all that an implementer needs.** Part 2 is later or undecided. Nothing in part 1 waits for it.

| Now | Later, and not to be prepared for |
|---|---|
| Step 1: the redactor, and readers for all four harnesses | Step 4: the names of roles in `onod`'s assignment, and searching by role or `ono` project |
| Step 2: the daemon, the record, `status`, `forget`, `redact` | Step 5: `scan` (SQL for agents) |
| Step 3: the index by keywords, `recalld mcp`, `search`, `open`, `scope` | Step 6: vectors or a reranker, if a test on the queries that agents really send speaks for them |

# Part 1: steps 1 to 3

## 1. Processes

```text
agent ── MCP over stdio ── recalld mcp ── Unix socket ── recalld
                           one per agent                 one per user
```

| | |
|---|---|
| **`recalld`** | A LaunchAgent (`dev.ono-sendai.recalld`), started at login and after each end, as `onod` is. It holds a lock on its directory for as long as it lives, so there is only one |
| **`recalld mcp`** | A small program that the harness starts as a stdio server. It keeps nothing. It passes on each call, with the call's `_meta`, its own environment's session ID and its parent process. If the daemon ends, it connects again |
| **`recalld status`, `forget`, `redact`, `rebuild`** | Commands for a person. They ask the daemon over the same socket, and never open the databases themselves. `recalld mcp` does not offer them |
| **`recalld install`** | Sets up the LaunchAgent, and with step 3 adds one MCP server to each harness: with `claude mcp add` and `codex mcp add`, and for `agy` and Pi in their JSON files. `mcp.rs` in `ono-harnesses` knows where these are, but only reads. `recalld uninstall` takes both back and leaves the record |
| **If the daemon is not there** | Whoever needs it asks launchd to start it and waits up to 5 s. Then it is an error that says so, and never "nothing found". Anything else that is wrong with the directory or the socket is said at once, since a start would not help |

**One thread does all the writing, one job after the other.** A job is: copy at most one part (section 2), index at most one part, redact one session, or forget one session with its subagents. Nothing else is written while a job runs, so no job has to ask what another did meanwhile. Reading a session's files is no job, since it writes nothing. The same thread does it, at most 4 MiB at a time, and jobs that somebody waits for run in between. What a search waits for goes ahead of everything else, and the first import comes last. Searches read on threads of their own.

- **Why stdio and not HTTP.** All four harnesses can start a stdio server. It needs no port and no token, and the harness says more about the caller (section 6).
- **`ono-harnesses` depends on `ono-rex`**, so `recalld` is built with it, though it never talks to Rex. If `recalld` moves out of this repository, the readers become a crate of their own first.
- **It is a new crate, `crates/recalld`**, with threads and no async runtime, as `onod`. It adds two dependencies to the workspace, both decided: `rusqlite` with its own SQLite (3.42 or later, for section 7), and `zstd`.

## 2. The record

```text
~/Library/Application Support/recalld/
  record.db      cannot be made again: the lines, how far each file was read, what was forgotten
  index.db       can be deleted at any time
  lock, recalld.sock
```

Both databases are in WAL mode with `synchronous=FULL`, `fullfsync=ON` and `secure_delete=ON` from the first day. SQLite keeps only the first of these in the file, so each connection that writes sets the others again, and `foreign_keys=ON`. If `index.db` is there and `record.db` is not, or if `record.db` is damaged, `recalld` does not start and says so. It never begins a new record in place of a lost one, since the tombstones would be lost with it.

**`record.db` has a version of its schema from its first day**, in `user_version`, beginning with 1. It cannot be made again as the index can, so a later version has to know what it finds:

- **An older version** is brought up to date at the start, before anything else, in one transaction together with the new number. A crash leaves the old one.
- **A newer one**, or 0 in a file that has tables, is not opened. `recalld` says so and does not start.
- The version is of the tables alone. `rules` in `part` is that of the redactor, and `user_version` in `index.db` has nothing to do with either.

```sql
-- record.db. Its user_version is that of this schema
session  (id, name UNIQUE, harness, parent, folder, repository, branch, started, more_secrets)
source   (id, session REFERENCES session ON DELETE CASCADE, name, path, size, mtime, lines, bytes, hash,
          unknown, UNIQUE (session, name))
part     (source REFERENCES source ON DELETE CASCADE, first, lines, rules, data, PRIMARY KEY (source, first))
forgotten(hash PRIMARY KEY)
```

| | |
|---|---|
| **`session`** | `name` is the harness and its ID, such as `claude-4f1c…`. **A subagent is a session of its own**, whose `parent` is the name of the session that began it. In Claude Code it is `claude-<session>.<agent's ID>`. The readers give the harness's own IDs, and `recalld` puts the harness ahead of both, also before it looks for a tombstone. What the first lines do not say, such as the folder, is filled in when a later line does. `folder`, `repository` and `branch` can stay unknown, see below. `started` is the earliest of its files. `more_secrets` says that the session has named more secrets than are looked for (section 3), for `status` |
| **`repository`** | Git's common directory of the folder, looked up when the folder is first known. If the folder is gone, that of the nearest directory above it that is still there. Else none |
| **`source`** | What was read of one file. The first transcript of a session is named `0`, and each further one has the next number: a second file, or one that was written anew. The numbers say in which order `recalld` saw them, and nothing else. A long result is named by its file. `lines`, `bytes` and `hash` (SHA-256) are of all that was read of it, unpacked and before redaction. `path`, `size` and `mtime` are of the file as it was found last. `unknown` counts its lines that no reader understands |
| **`part`** | Whole lines, as JSONL in zstd level 3, at most 4 MiB unpacked or 5,000 lines, or one longer line. `rules` is the version of the redactor. The frame has zstd's own checksum, of the redacted lines, so damage is noticed. There is no other hash of a part: one of the original lines would help to guess what was taken out |
| **`forgotten`** | SHA-256 of a session's name (section 7) |

**New lines, the position and the hash are one transaction**, which checks that the position is still where the pass began. So a crash leaves either all of it or nothing, and no start has to repair or compare anything. New lines are added to the last part, which is written again with them until it is full. If the disk is full, the transaction fails, nothing is lost that was stored, and `status` says so.

**An address** is `claude-4f1c…/0:1234`: session, source, line. The line has this number for good: lines are only added, `redact` changes a line's text and not its number, and a second file, or one that was written anew, is another source. In a long result it is `claude-4f1c…/b1x2c3d4e.txt:12`.

| A line that | is stored |
|---|---|
| is no JSON | as text, redacted. It yields no events |
| is longer than 16 MiB | as `{"recalld":{"gap":"too long","bytes":…}}`, so that the next line has the right number |
| is not UTF-8 | as `{"recalld":{"gap":"not UTF-8","bytes":…}}`. There were 3 such lines among 1.08 million |
| is not finished (no line feed yet) | when it is finished |

### When a file is copied

**Every 5 minutes, before each search, and at the start.** `recalld` looks at the size and time of every transcript (about 90 ms for 8,158 files) and copies what is new, the session with the newest file first. In which order the files of one session come does not matter (section 3). A file whose path, size and time are those in `source` is not opened. It waits for no limit of a harness, since that is a setting (30 days in Claude Code), and since Codex can compress a file or write it anew after 7 days.

**No file is kept open between two passes.** Whoever deletes a transcript wants it gone.

**What can still be lost:** lines that were in the file for less than 5 minutes when a person deleted it, and all that a harness deleted while `recalld` did not run for weeks. What **was** copied stays after a person deletes the harness's file. Only `recalld forget` removes it, and `recalld install` says so.

**Files that are not in `source`** are remembered in memory, with path, size and time, and what was found: one that waits for its parent, one of a forgotten session, or a second copy. Each is looked at once more after a start, and again when its size or time changes. **A second copy is remembered with the secrets of its session, and dropped with them** (section 3). Else nobody would open the only file that is left with a name in it.

**One bad file holds up nothing but its own session.** A file can be damaged, closed to `recalld`, or gone since the pass has listed it, and so can a directory. The pass leaves that session for the next one and goes on. `status` says how the first of them failed. Only what concerns all of them ends a pass: a database that cannot be written, a full disk, or a command that somebody waits for.

- **A transcript that has grown since it was listed is no error.** `recalld` takes size and time from the file that it has opened. A long result is written once, so one that has changed meanwhile is still being written, and waits.
- **If a file of a session cannot be read, nothing new of the session is stored,** since that file can name a secret. If its names are in memory already, the others need not wait for it.

### Which source a file goes on with

A path and an offset do not name a line for good (measurements: Codex compresses, unpacks and can rewrite). **And a session can be in several files at once.** If a person goes back in Codex, it leaves the file as it is and begins another one beside it, with the same session ID in its first line. That one does not have the earlier turns. On the measured Mac 9 sessions of Codex have two or three files, and all of these are still there.

> **A file goes on with the source whose lines it begins with.**

`recalld` keeps in memory which file (device and inode) it has read and up to where, with the source, the hash and the secrets so far. If it has just started, or another file is at the path, or the file is shorter than before, it reads the file from the beginning. On the way it compares the hash of the first `bytes` bytes with that of each transcript that the session has in `source`:

- **One is the same:** it goes on with that one, or with the longest if there are several. `x.jsonl` and `x.jsonl.zst` are one file in this sense, also in another directory, since the session is named in the file. If both are there, the unpacked one is read.
- **None is the same:** a new source begins at line 1. The others stay, and their lines can still be opened. If a search finds the same text in two of them, it shows the one with the higher number.

**The source then gets the file's path, size and time, also if there was no new line.** Codex compresses a file, or moves it to `archived_sessions`, without a new line, and else every pass would unpack and compare all of these again.

**If two files are there that go on with the same source** (a copy in another directory, not seen so far), the one with more lines is read. If they are the same, it is the one that `source` has already. The other one is remembered in memory as a second copy, so the path does not go back and forth. If they differ later, one of them no longer begins with the source's lines, and gets a source of its own, once.

To recognize a shorter second copy without reopening an unchanged file, the writer keeps the SHA-256 of the prefix at each line of a cached transcript. This takes 32 bytes per line for the hashes. The writer drops them when the file disappears or the family is forgotten. They are never written to the database, which has only the hash at the stored position.

So nobody has to know why there is another file, and names of files mean nothing. An earlier draft compared a file only with the last source of its session. Then each of two files would have been taken for a new version of the other, and every pass would have stored both once more.

For `agy`, only `transcript_full.jsonl` is read, or `transcript.jsonl` if there is no full one. The `chunks` are copies of it.

**A file is copied as soon as its reader says whose it is** (`About`, section 5), and with that, whether it has a parent. In `agy` the message of the parent can stand behind the lines of start hooks, so a file that has only such lines waits. Stored before, a subagent of a forgotten session would be back. `status` counts the files that wait.

### Where a session worked

The scope of a search needs the folder, and not every transcript has it. **No transcript of `agy` names a folder or a branch** (1,373 files), and neither do the 64 oldest of Codex. `agy` has the folders in a database of its own: `workspace_uris` in `conversation_summaries.db`, for all but one of these. The first of them is the folder in which the person typed (2,005 of 2,005 prompts), and all 73 subagents have those of their parents. So the folder is the first that is known of these:

1. What the transcript says.
2. For `agy`, the first of `workspace_uris`, if it is a `file:` URI.
3. That of the parent.
4. If the session itself calls `recalld`, the folder that its harness works in.

- **The first three are step 2**, though only a search needs them. The record outlives the harness's files, and later there may be nobody left to ask. The fourth comes with `recalld mcp`. A folder that was found once stays.
- **A folder that is learned late goes to the subagents too**, and to theirs, as far as they have none, in the same transaction. In a session's first turn `agy` may not have written its database yet.
- **`agy`'s database** is `conversation_summaries.db` in the directory that has `brain`, by default `~/.gemini/antigravity-cli`. It is asked when a pass copies something of a session of `agy` that has no folder yet: `SELECT workspace_uris FROM conversation_summaries WHERE conversation_id = ?`. That is a list in JSON (in all 1,489 rows on the measured Mac). Its format is `agy`'s own affair and can change. It is normal that there is no database yet, no row or no folder in it. If the query fails, the other three are left, `status` says so, and the next pass that copies something of the session asks again.
- **How it is opened:** by its path below the resolved directory (section 8), with `SQLITE_OPEN_READONLY | SQLITE_OPEN_NOFOLLOW` and 200 ms to wait for a lock. It is in WAL mode. Tried with SQLite 3.54 on a database made for it: a link in any part of the path is refused, and so is a `-wal` that is a link. Rows that are only in the log are found, also while another process writes. `immutable=1` does not find those. But if `agy` has ended and taken its log away, a read-only open fails, since SQLite may not make a new one. **So `immutable=1` is used if there is no `-wal`, and only then.** Nothing is ever written to `agy`'s directory. The one exception is a mark in `-shm`, by which a reader holds its place in the log, as every reader of such a database does.
- **A session without a folder is only in the scope `all`.** `beyond` counts what is found there, so an answer does not hide it, and `status` says how many there are.

### Claude Code's long results

A result that is too long for the transcript is in a file beside it, `projects/<folder>/<session>/tool-results/<name>.txt`, and Claude Code deletes it too. On the measured Mac there are 5,109 such files with 463 MB. All were in the directory of their session, with none in a directory below that. Results of subagents are in that of the main session.

**`recalld` lists that directory, and never follows a path that a transcript names.** A transcript has text from web pages and tools, which could name any file. The result in the transcript does name the file: in `toolUseResult.persistedOutputPath`, or only in its text, on a line of its own (about 40% of the results). A few results name two files. Of each path only the last part is used, to show the address of a source that is already in the record.

- **Copied are regular files whose name matches `[A-Za-z0-9_-]+\.txt`** (5,087 of the 5,109). The others are pictures, PDFs and a few other files, and are left out.
- **Once, as soon as a file is 5 seconds old.** None of the 5,109 was changed later than 0.3 s after it was created. A later change would not be seen. A search in these 5 seconds finds only the beginning, which the transcript has.
- **As lines of plain text**, split at line feeds, in parts like any other source. The file is finished, so its last line is stored also if no line feed follows. Whether one did is not kept. What is not UTF-8 or is longer than 16 MiB (one file each) is stored as one line, with the same text as such a line of a transcript.
- **Also if the transcript is gone** (5 of 305 directories). The session then has only its name. A tombstone counts here as everywhere.
- **It belongs to the main session.** It is redacted with that session's secrets, and `forget` and `redact` treat it like the transcript.

### How large it gets

| | |
|---|---|
| All there is on the measured Mac, 27.7 GB | about 7 GB. The first import reads each file twice (section 3), so about 35 minutes of one core for the redactor, and the time to index comes on top |
| **A day like those of the last week**, 1.2 GB | **about 0.24 GB, or 90 GB in a year** |
| The index of keywords for such a day, from about 0.21 GB of text | about 0.08 GB, or 30 GB in a year |

"Nothing expires" has this price on a machine with this many agents. `recalld status` reports the size on disk including the log, the growth in allocated database bytes since start and the elapsed seconds. Emptying the log does not affect the growth count. A database does not get smaller when something is forgotten. The room is used again.

## 3. Redaction

**It happens once, before a line is stored.** Neither the index, a log nor an answer ever has the original. It is a net and no proof, so the record has to be guarded as if secrets were in it (section 8).

`redact()` in `ono-harnesses` takes one text and knows nothing of JSON or of other lines. `agents_history` uses it. Beside it, with the same rules, `history::redact` has this:

```rust
/// The version of the rules. Each change of a rule raises it.
pub const RULES: u32;
/// What one session has named as secret. In memory only, and without `Debug`.
pub struct Secrets { … }
impl Secrets {
    pub fn gather_line(&mut self, line: &str) -> bool;      // a line of JSON
    pub fn gather_text(&mut self, text: &str) -> bool;      // a whole long result
    pub fn redact_line<'a>(&self, line: &'a str) -> Cow<'a, str>;
    pub fn redact_text<'a>(&self, text: &'a str) -> Cow<'a, str>;
    pub fn has_more(&self) -> bool;                         // more than are looked for
}
```

- **First gather, then redact.** The next part says how.
- **`redact_line`** goes through the strings of the line, field names too, and gives each to the rules together with the name of its field: in `{"password": "horse battery"}` the string itself shows nothing. The strings of a list have the list's name. Only the finding is written anew. All other bytes stay, and the line stays valid JSON. A line that is no JSON is taken for a text.
- **`redact_text`** takes the whole text, since a private key goes over many lines. It leaves the line feeds of what it takes out, so no line gets another number, now or when `redact` runs later.

**What is missed:** a secret that nothing marks. A number, as in `{"password": 12345678}`, and a value whose name is itself a value, as in `{"name": "password", "value": "…"}`. The same secret written in another way, such as `\u0026` for `&` inside of quoted JSON. One that is named in a session and repeated in its subagent, or the other way round, since each has its own secrets. A long result of a subagent belongs to the main session (section 2), so what only the subagent's transcript names stays in it. And in lines that come after a restart, a secret that only a file named which is gone by then: in the record its value was taken out.

### Before new lines are stored

A secret can be named after it was there: in a later line, in a later part, in a long result that comes 5 seconds later, in another file of the session, or by better rules. Once the line that names it is stored, its value is nowhere in the record any more, and no later run could find the copies. So:

> **Before anything new of a session is stored, all that is stored of it is clean, by the rules in force and by every name that is known by now.**

When a pass finds something new in a session, it does this:

1. **Gather.** First from what is in the record already: the lines of each of its transcripts up to where they were read, and its long results. All from the harness's files, as far as they are there. While `recalld` runs it has these secrets in memory, so only a restart costs this. Then from all that is new: the new lines of all its files, and its new long results.
2. **Clean stored copies** when rereading a prefix restores a name that other sources could repeat. When there are new lines, also clean if they name a new secret or any part has older `rules`. This is the job of `recalld redact` (section 7) for this one session, with the secrets of step 1 and those that its stored lines name.
3. **Store the new lines**, one part for each job, redacted with all of that, and only up to where step 1 has read. Lines that came meanwhile wait for the next pass.

- **So the order does not matter**, neither of files nor of parts nor of long results. If it is broken off, also between two parts, the next pass reads the files from the beginning, and finds the names again together with the lines that are not stored yet.
- **If reading is interrupted or a job of a session fails**, as on a full disk, its secrets are dropped from memory, and the next pass begins with step 1 as after a restart. Else it would know the name already, take the stored lines for clean, and store the line that names it.
- **What is remembered of its files goes too,** such as that one is a second copy. The model found a way around that rule: a pass runs while the file that names the secret is away, and then the file is back and cannot be read. So `recalld` knows of each source whether its names are in memory, and as long as one is missing whose file may be there, it stores nothing.
- **A file that was away can name something that others repeat.** Before storing new lines without a source’s names, the writer invalidates its saved modification time. Even a rename back to the same path and time then calls for a read after a restart. A replacement for a finished long result cannot speak for the original. When a stored prefix teaches the writer a name and the session has other sources, it cleans their copies before accepting the file’s stamp, even with no new lines.
- **All parts of a session have the same `rules`** when a line is added, so a part never has lines of two versions.
- **The log is emptied after it** (section 7). If a search is running, a later pass tries again. Nobody was told that anything is done.
- `gather_line` and `gather_text` return true when they add a secret to look for in other lines.

**How often this matters**, counted in 2,185 transcripts of the measured Mac with 1.08 million lines, as if each line were stored as soon as it was written: 548 lines name a new secret, in 173 of the files, and at most 53 in one. **715 lines, in 46 files, have a secret that is named only later.** Without this rule they would keep it. Long results and sessions in several files were not counted.

**What it costs:** a line that names something new makes `recalld` read the session's record once, at about 40 MB/s, so 465 MB take about 12 s. Mostly nothing is found, and then nothing is written and the index stays as it is. A search that waits for this session says `complete: false` after 2 seconds.

### The rules that step 1 changed

Each row is a test in `crates/ono-harnesses`.

| | Before | Now |
|---|---|---|
| `password: Tr0ub4dor&xyz=1` | `&xyz=1` was left over | a value without quotes ends at `&` only in a URL: after `://`, or after a `?` with a field. In a form such as `password=x&page=2` the fields behind it go too |
| A key qualified by `cache`, `public` or `primary` | some prefixes made the value exempt | the same rules as for `key`, even if the name suggests a public value |
| A secret from another line | kept where nothing marks it | looked for in the whole session (`Secrets`). One without a digit only if it has 12 characters or more and one of them is no letter, or a placeholder such as `password: something` would take that word out of the whole session |
| More than 256 different secrets | the others were not looked for | 1,000 per session up to 16 MiB, plus a separate 1,000 and 16 MiB for ordinary values in vague JSON fields such as `cache_key`. These cannot crowd out passwords, headers, URLs or random tokens. Alternative ends count toward the bytes and share one slot. `Secrets::has_more` reports either limit |
| A cookie with a passphrase | hidden only in its header | remembered by the same rule as a password |
| `x-auth-token`, `access-token`, `access-key`, `private-key` | a short value could stay | treated like the names with underscores |
| Brackets inside a password | mistaken for a placeholder | taken out with the rest of the password, including in URLs |
| A quote or line break in a JSON token | the token or its end could stay | the decoded string gives the end, including in `Authorization` and `auth_header` with or without a scheme |
| A JSON credential shaped like a lookup or a template | a value such as `k[9M2p4Q8w1](x2)` could stay | the decoded field supplies the bounds, even for `key` or `token` |
| A URL password beginning with digits | a guess about the host could expose it | a dotted username and a number followed by `/`, `?` or `#` still allow a password |
| A URL password with both `/` and `@` | the first `@` could leave the end visible | hide through the last possible separator and also look for repeats of the shorter reading, for each login even when several URLs touch |
| An assignment named by a JSON field | repeats could destroy the boundaries | preserve paired tags and the Pi entry type. Inside a complete onod block in a vague field, still remove the secrets in its instructions |
| A message in `password_hint` that begins with a token | taken out to the end | the token goes and the message stays |
| A label from before | a label could exempt other bytes | an exact replacement label stands for a value already removed. A URL username like `[REDACTED:named-secret]` does not teach other lines the suffix `named-secret]`. The bytes beside it can still be a secret |

### Accepted over-redactions

When two readings are possible, hide the possible credential. These examples are invented.

- In `https://git.test:8443/org/repo/commit@main`, the port and the path up to the `@` can go. Queries, fragments, email addresses, package scopes and IPv6 literals have the same ambiguity. In `https://u:a1B2/c3d4@db.test/path@main`, the host and path up to the last `@` can go too.
- In `{"key":"items[0].getValue(42)"}`, the lookup goes. In `password=get(password=a1B2c3d4)` the outer call can go too. In a credential field the same applies to `$DB_PASSWORD`, `<your password>`, a description such as `Required`, and ordinary words.
- A build identifier after `cache key`, a public key, and a token after an earlier label such as `[REDACTED:named-secret]: a1B2c3d4` can go. A tab inside an authorization value can cost it the apparent scheme too. A replacement label can itself name a value on a later pass, so redacting an old record again can remove more text.
- In `password=$base?password=swordfishes&page=2`, the final field can go too. In `postgres://[REDACTED:named-secret]:a1B2/c3d4@db.test`, the colon in the label makes the whole login ambiguous. The old label and even the host can go with the password.
- When such a value meets the rules for repeats, copies in unrelated lines of the same session can go with it. This includes shorter readings such as `r4Nd0m12` in `Authorization: Basic r4Nd0m12&other=thing`. JSON must remain valid. The assignment block, including its boundaries and role, must survive with any secrets in its instructions removed.

The byte-coverage test in `history/redact/monotonic.rs` uses invented examples and generated combinations. It compares the same text with the redactor on main at `8b17a2f` and the one at `1e81ebe`, and JSON sessions with `1e81ebe`, including repeats and escapes. There are no permitted losses of coverage in those cases. `crates/ono-harnesses/drive/baselines.mjs` regenerates the ranges from both revisions.

### It must not take quadratic time

One line can have 16 MiB, and nothing else is written meanwhile. `8579f30` took four times as long for twice the input, which would have been about 10 hours for such a line. The cause was always the same: a rule found its beginning again inside of what it had just read, and read to the end once more. `main` has linear scans since `bf53167`. Step 1 keeps them so for the strings of a line and for the table of secrets.

A release build, 4 MB of the same text, on a busy machine:

| | `gather_line` and `redact_line` together | Times ordinary text |
|---|--:|--:|
| `password=` | 288 ms | 5 |
| `token:` | 339 ms | 6 |
| `key` | 472 ms | 9 |
| `eyJ` | 18 ms | 0.3 |
| `sk-ant-` | 40 ms | 0.7 |
| `xoxb-` | 26 ms | 0.5 |
| the slowest of all rules (`apikey=`) | 633 ms | 12 |

**The test:** 4 MB of each rule's beginning take at most 20 times as long as ordinary text of the same length, in a release build. So does 1 MB of each in a line of JSON, as one string, as many, and as fields. Ordinary text has words such as "key" and "session", or hardly any rule would look at it.

One more test loads 1,000 secrets that begin with the same 64 bytes, then repeats those bytes for 1 MiB. It also tries 1,000 phrases that end together inside a word. Each search has to finish within the time for 20 times as much ordinary text.

If a rule already covers the whole string, the writer skips looking for repeats inside it. Gathering still considers every match for use on other lines.

Aho-Corasick looks for the secrets in one pass, including overlapping matches. The session builds the search table on first use and reuses it until it learns another secret. If the longest match fails a word boundary check, the table gives at most two alternatives, the longest suffix that starts a word and the longest that needs no word boundaries.

A secret of 1 MiB or more would take too much space in that table. Each of those gets its own linear search in strings long enough to hold it. At most 16 fit in each budget. If there are multiple matches, a temporary Knuth-Morris-Pratt table finds the overlaps.

## 4. The index, and catching up

**The index is made from the record alone.** It has one row for each passage of at most 2,000 characters.

```sql
-- index.db. Its user_version is that of this schema and of the readers
passage (id, session, source, line, number, piece, kind, time, tool, abandoned)
        -- number: Codex's own number of the line, else null
words   USING fts5(text, content='', tokenize='porter unicode61')
        -- and once: INSERT INTO words(words, rank) VALUES('secure-delete', 1)
indexed (source PRIMARY KEY, lines, began, number)
        -- the time of the source's first line, and Codex's number of it
```

| Kind | Is indexed |
|---|---|
| What a person or another agent asked, what the agent answered | yes |
| Calls to tools, results of tools, long results | of each the first and the last 128 KiB |
| Reasoning, where the harness writes it | yes |
| The harness's own texts (system prompts, reminders, summaries after `/compact`, `onod`'s assignment) | yes, but searched only with `kinds: ["system"]` |
| Lines that no reader understands | yes, all their strings, with `kind: "unknown"` |
| Calls and results of `recalld`'s own tools | no, or a search would find earlier searches. They are in the record, like all lines |

**A call is one of `recalld`'s own** if its tool is one, or if its input names one. Codex often calls MCP tools from a script in its `exec` tool (1,348 such scripts on the measured Mac), and then the hits also stand in the script's output. `agy` has one tool, `call_mcp_tool`, with the server's name in its arguments. The result goes with its call.

128 KiB from each end hold 90% of the text of Codex's results. The first 8,000 characters would hold 54%, and an error is often in the middle.

The passages of up to one part, and `indexed`, are one transaction. The writer indexes whatever `part` has beyond `indexed`, and that is all there is to it: after a crash, after `redact`, and after the index was deleted.

**In goes the record first, out goes the index first.** A line is stored and then indexed, and is taken out of the index before it is removed or changed in the record. So at any moment, also after a crash, each passage has its line in the record. Nothing has to be compared at a start, with one exception: if `indexed` has more lines than `source`, a person has put back an old `record.db`, and the index is deleted.

**FTS5 has to be told the old text to erase it.** With `contentless_delete=1` a deleted row no longer comes up, but its words stay in the file, even with both kinds of secure delete on. Tried with 400 deleted of 24,000 rows, each with a random word of its own: 353 of these words were still in the file after the checkpoint. With the command `INSERT INTO words(words, rowid, text) VALUES('delete', …)` and both kinds of secure delete none were, also with 4,000 of 240,000 rows (0.7 ms each). The [measurements](../research/2026-12-30-embeddings-and-search.md) tried a single word and did not see this. So:

- **The text comes from the record**, through the same reader that indexed it. This is why the index goes first.
- **A new version of a reader means a new index**, or the wrong text would be given to the command.

### Lines that were given up

`abandoned` says that a person once went back to before this line. It can still be found, and the hit says so.

- **In one file** a reader says it with `Rewound`. That is about lines that are in the index already.
- **In Codex the later file says it.** Codex numbers the lines of a session through all its files, and a second file begins with the number that the person went back to: if the first one ends at 100 and the second begins with 93, then 93 to 100 of the first are given up. So **a line is given up if a file of the same session that began later begins with its number or a smaller one.** This is looked at from both sides, since the newest file is copied first: new lines look at the files that are in the index, and the first line of a file looks at the lines that are. Which file began later is said by the time of the first line, and not by the source's number. If two have the same time, or one has none, neither counts as later, and nothing is marked. **The number is kept for each passage**, and not worked out from the place in the source: a second file does not begin at 1, and a file that was written anew can lack lines.
- **The mark stays.** In Pi a person can go back to a branch that they had left. Its lines are still marked then. To take the mark back, the readers would have to keep the whole tree, for a word in a hit that hides nothing. None of the 5 sessions of Pi on the measured Mac has a branch.

### A search catches up first

1. The search waits for **a pass that begins after it came**. A pass that is already running may have looked at a file too early. Searches that come during a pass share the next one.
2. The pass looks at the size and time of all files. For new ones it reads the first lines, to know the session, its parent and folder. Then it copies and indexes the caller's session, then the others in the search's scope, and then the rest, newest first.
3. The search waits only for the sessions in its scope. A large log in another one does not hold it up.
4. After 2 seconds it is answered with what there is, and `complete: false`. `behind` has the number of sessions in the scope that are not copied and indexed to the end, and whether the caller's own is one of them. **The count beyond the scope has a `behind` too**, since nobody waited for those sessions. A zero there means "nothing" only if its `behind` is 0 as well.

All four harnesses had written the prompt, the text and the call itself before the tool ran. So the search finds the turn that it is part of. Searches read from a snapshot (WAL) and do not wait for the writer. A hit whose line is no longer in the record is left out.

### Making it again

`recalld rebuild`, a new version of the schema or a reader, or a damaged file: **`index.db` is deleted, and filled again, newest session first.** There is never a second index beside it, so nothing that was forgotten or redacted meanwhile can come back with one. Until it is full, each answer that lacks something says `complete: false`.

At the measured 6.5 MB of text a second a year's 78 GB need a bit more than 3 hours on one core, if the speed stays the same as the index grows. The last days are there after minutes.

## 5. What the readers give

The readers in `history/record.rs` are for `agents_history` and leave out results, reasoning and system texts. So `ono-harnesses` gets a second, full reader beside them, on top of the same reading of lines. The rules that both need (rewinds, `onod`'s assignment ahead of a prompt) are shared. Events are made from the stored lines when they are indexed and when `open` shows them, and are not stored.

```rust
pub struct Event {
    pub line: u64,
    pub time: Option<Timestamp>,
    pub source: Source,           // User, Agent, or System for all that the harness or `onod` put in
    pub what: What,
}
pub enum What {
    Text(String),
    Reasoning(String),
    Call { id: Option<String>, tool: String, input: String },
    /// `long` has the names of long results' files, and no paths. Nearly always it is one at most.
    Result { of: Option<String>, tool: Option<String>, text: String, is_error: Option<bool>, long: Vec<String> },
    /// Later lines of this file gave up everything from this line on.
    Rewound { from: u64 },
    /// All strings of a line that no reader understands.
    Unknown(Vec<String>),
}
/// What the first lines say. There is none until it is known whether the session has a parent.
pub struct About { pub session: String, pub parent: Option<String>, pub folder: Option<PathBuf>, pub branch: Option<String>, pub started: Option<Timestamp> }
```

A reader goes through a source from line 1 and keeps what it has to remember, such as which call has no result yet. After a restart it goes through the stored lines again, without indexing them. `Reader::number()` is Codex's number of the last line (section 4).

Traps that the readers have to know: Codex writes most messages twice; after a rewind it begins a second file with the same session ID and without the earlier turns; `agy` repeats `step_index` after a rewind, and only the order tells which result belongs to which call; Pi and Claude Code keep abandoned branches in the file, and Claude Code's `parentUuid` alone is not a rewind.

**Who the parent is:**

| | |
|---|---|
| Claude Code | The file is `<session>/subagents/agent-<ID>.jsonl`. Other files there are left out |
| Codex | `parent_thread_id` in the first line, or only in `source.subagent.thread_spawn` there. 518 of 3,203 subagents on the measured Mac have it only in the second place |
| `agy` | The `sender` of the first message, if nothing but the lines of start hooks stands ahead of it. In 34 of 73 subagents there are such lines |
| Pi | Nothing says it. A subagent is a session like any other |

So whoever wants to know the parent asks the reader, and does not look for a field by itself.

**A call to an MCP server** comes out the same for each harness: `tool` is `mcp__<server>__<tool>`, `input` its arguments as JSON, and `text` its result. In Codex that is the `McpToolCall` item, which is there also if a script made the call, and in `agy` it is unwrapped from `call_mcp_tool`.

`recalld status` counts the lines that no reader understands, so that a harness's new format is noticed. **From step 2 on each line that is copied goes through the reader**, which also says the folder and the branch when they come late. Its events are thrown away until step 3, but for the count of lines with `Unknown`, which is stored with them (`source.unknown`). It is the count of the reader that copied them.

## 6. Tools

| Tool | Takes | Returns |
|---|---|---|
| `search` | `queries`: one to four wordings of the same question; optional `scope`, `harness`, `folder`, `since`, `until`, `kinds`, `limit` (10, at most 50) | for each hit: address, time, harness, folder, kind, source, and up to 500 characters around it. And `scope`, `complete`, `behind`, `skipped`, `asWords`, and `beyond: {all: {hits, behind}}` |
| `open` | `address`; optional `before`, `after`, `as`: `"text"` (if nothing is said) or `"lines"` | what is around the address, up to 20,000 characters, and the address to go on from. `text` is the events as plain text, with one short line ahead of each: number, time, source, tool, and the address of its long result. `lines` is the stored lines |
| `scope` | nothing | who the caller is taken for and why, what its search covers, how many sessions that is, how many are behind, and the machine's name |

- **`scope`** is `"session"` (the caller's, with its subagents), `"repository"` or `"all"`. **If nothing is said, it is the repository** of the caller's session, with all its worktrees, and without a repository the folder (for a session of `agy`, see "Where a session worked" in section 2). Every answer says which was used and how much there is beyond it, and the tool's description says to widen. Step 4 adds `"role"` and `"project"`, and makes the project the default for a session that is in one (section 12).
- **Up to four wordings in one call.** The tool's description asks for them: different words for the same thing, such as those that the text itself would have used. It also names what FTS5 understands: phrases in quotation marks, `AND`, `OR`, `NOT`, parentheses, and `*` at the end of a word.
- **Each wording is first run as it was written.** If FTS5 calls it a syntax error, or it finds nothing in the scope, it is run as words: quoted for FTS5, without stop words, joined by OR, and with what stands in quotation marks as one phrase. So no wording fails for its syntax, and `asWords` names those that were run so. Both are ranked by `bm25`. The best 50 of each wording are joined by reciprocal rank fusion (k = 60), and if two are equal, the newer one comes first.
- **They are one search:** one pass, one snapshot of each database, one answer. For `forget` and `redact` it is running until that answer is out, text of the hits included (section 7).
- **Searching itself may take 3 seconds.** Then SQLite is interrupted. `skipped` names the wordings that were not finished, and `complete` is `false`.
- **`hits` beyond the scope** says how many of the best 50 of each wording, over everything, lie outside of it. All that match would be no useful number, since one common word is enough to match.
- **No more than four hits come from one session, and no more than six from a session together with its subagents**, with the number of the others. A long attempt that was given up has many passages, and would else push out the short session that decided the matter.

**Why as written, and why four.** Counted on the 340 English questions of the [reranker's test](../research/2026-12-30-reranker-test.md#afterwards-other-limits-without-a-model), four wordings each, without a model. How many have the answer, or at least a passage of its session, in the first 8:

| Wordings | Most hits of a session | The answer | Its session |
|---|--:|--:|--:|
| As words only (the last draft) | 2 | 121 | 313 |
| As words only | no limit | 170 | 306 |
| **As written, else as words** | 2 | 143 | 311 |
| | 3 | 163 | 308 |
| | **4** | **173** | **306** |
| | 5 | 177 | 305 |
| | no limit | 185 | 305 |

- **A low limit loses the passage and hardly ever the session.** An agent can still open that session, but has to find the place in it.
- **These numbers are from after the test**, on the questions that suggested the change, so they are likely too good. Whoever wrote the wordings had been asked for FTS5 queries, and 1,100 of the 1,360 had an operator. Agents may write otherwise. Step 3's trial shows it.
- Without the second run, a wording that finds nothing adds nothing. That found 189 instead of 185 without a limit. The second run is there for agents that write whole sentences, of which FTS5 wants every word.
- The six for a session with its subagents was not measured.

- **A line that was given up** by a rewind can be found, and the hit says so (section 4).
- **`open` stays in one source.** At the beginning of a file that a rewind in Codex began, it also names the address of the line that the conversation goes on from: in the other files, the last one ahead of this number that was not given up.

### Who asks

| Harness | How the call is matched with its session |
|---|---|
| Claude Code | `claudecode/toolUseId` is in the transcript when the call arrives. The environment's session ID is only a hint for where to look: its transcript, its subagents, and then the newest files of the same folder |
| Codex | `threadId` in `_meta` |
| `agy` | `antigravity.google/conversation_id` in `_meta` |
| Pi | Nothing is said. The newest call with this tool and these arguments, in a session of the same folder. If that is not exactly one, the caller is unknown |

If the caller is unknown, the search covers the repository of the folder that the harness works in, and the answer says `caller: unknown`.

**The scope is there to find the right things. It protects nothing.** An agent can ask for `all`, and can read the harness's files anyway. Only this machine is searched.

## 7. Forgetting, and redacting again

Both are jobs of the one writer, and both end in the same way:

> **Emptying the logs.** For each of the two databases: hold back new searches, wait until the running ones have been answered, and run `wal_checkpoint(TRUNCATE)`. It counts only if it returns `busy = 0` and has copied the whole log. Else it is tried again, and the command says that it waits. Until then the old text is still in the `-wal` file. **"Done" is said only after both.**

This also happens at each start, in case the last run ended before it.

### `recalld forget <session>`

It shows what would go and asks: the session, its subagents, and where the harness's own files are. **It is always the whole family**, since the long results of the session at the top may be a subagent's.

| Given | It does |
|---|---|
| A session at the top | as below |
| A subagent | nothing. It names the session at the top, and the command for it. The top is the last name that one finds by going from parent to parent, also if that one is not in the record itself. So an orphan can be forgotten too, by the name of its parent |
| A session that is not in the record | It says so, and asks. Then it does the same: the tombstone keeps it from being copied, and its subagents in the record go. Else the next pass would copy a session that the person wanted gone a minute after it began |
| Something that is not the name of a harness, a hyphen and an ID (`[A-Za-z0-9._-]+`) | an error |

1. **Out of the memory, and tombstones.** In memory `recalld` drops what it has of the family: the secrets, which files it has read and up to where, and lines that were read and are not stored. In one transaction the session gets a tombstone, and so does each of its subagents in the record, **with their subagents, down to the last**. From now on nothing of them is copied or indexed. Since no file of them is known any more, the next pass looks at each as at a new one, and comes to its tombstone.
2. **Out of the index**, with the text from the record.
3. **Out of the record**: the rows of the whole family in `session`, and with them all of `source` and `part`, **in one transaction**. If `session` went first and `recalld` ended then, no start would find the rest.
4. **Empty the logs**, and say that it is done.

If `recalld` ends in between, the next start sees sessions in the record that have a tombstone, and goes on at step 2 before it answers anybody.

**Another file of the session can turn up later**, as after a rewind in Codex. It names the same session, so the tombstone holds for it too.

**A subagent can turn up later:** its file was not read yet, or the forgotten session still runs and begins another one. So a pass that sees a new file looks at its parent, and copies nothing before it knows whether there is one (section 2). If the parent has a tombstone, the new one gets a tombstone too, and is not copied. If the parent is neither in the record nor forgotten, and its file is there, the parent's file is looked at first. One gap is left: if a subagent's file was deleted before `recalld` ever saw it, nothing says whose its own subagents were.

| | What happens to it |
|---|---|
| **Copies in other sessions** | Resuming or forking can copy lines to another session. From step 3 on, `forget` looks for the session's prompts in the index and names other sessions that have the same ones. Quotes are not found |
| **The harness's own file** | It stays, and `forget` says where it is. Idea 4 in section 15 would change that |
| **Backups, snapshots, and the disk's own copies** | Not touched, and `forget` says so. An old `record.db` that is put back has neither the tombstone nor the deletion |

### `recalld redact`

Runs the rules of this version over every session with a part whose `rules` are older, one session after the other. For each:

1. **Gather** the secrets from all its stored lines and long results, and redact them in memory. If nothing changes, only `rules` is updated.
2. **Take the whole session out of the index**, with the old text.
3. **Store all its changed parts in one transaction, and in the same one give all its other parts the new `rules`.** Else `status` would go on to name the session, and each further run would do all of it again. The number of lines stays the same. The text of a long result is put together from its parts first, since a private key can go over the end of one.
4. Index it again, like anything that is in the record and not in the index.

After the last session it empties the logs, also if there was nothing to change, and says how many lines changed. If it is broken off, a person runs it again, and it goes on with the sessions that are left. If a session is damaged, the others are done all the same, and the command ends with an error that says why.

- **Why a session at once and not each part.** If a part with the name of a secret were stored first, and `recalld` ended then, nobody would know the secret any more, and its copies in other parts would stay. The model found this.
- **What it cannot find:** copies of a secret whose named line was redacted already by older rules, since its value is nowhere in the record. The run before a copy finds it if the harness's file is still there. And lines of a subagent, as in section 3.
- **What it costs.** It reads everything twice, so about an hour of one core for 50 GB unpacked. While it works on a session nothing else is written, and searches say `complete: false` after 2 seconds. The largest transcript on the measured Mac has 465 MB, which is about half a minute for the redactor. To take a session out of an index of tens of gigabytes was not measured.
- **`status` says** how many sessions have older rules. **By itself it runs only for a session that has something new**, before that is stored (section 3). After an update these are the sessions that are still in use, one after the other. All others wait for the person.

## 8. Files and trust

### Who can read it

- **`recalld`'s own directory** is made with mode `0700`, and its databases with `0600`. At each start, before it opens anything in it, it checks with `lstat` that the directory is no link, belongs to its user, and gives **no right at all** to others (`mode & 0o077 == 0`). Else it does not start and says why. This also covers the socket, the logs and the lock, whatever their own mode is in the first moment.
- **If the daemon does not start,** the reason is in `recalld.log` in the same directory, which `install` makes for that.
- **The socket** is `0600`, and `recalld` checks with the kernel that the other side has the same user, as `onod` does.
- **The harnesses' files** are in `~/.claude/projects`, `~/.codex/sessions` and `~/.codex/archived_sessions`, `~/.gemini/antigravity-cli/brain`, and `~/.pi/agent/sessions`. Each of these is resolved once at the start, links included, since a person may keep it elsewhere (on the measured Mac `~/.claude` is a link). Below it no link is followed: each file is opened by its resolved path with `O_NOFOLLOW_ANY | O_NONBLOCK | O_CLOEXEC`, and read only if `fstat` says that it is a regular file. The first flag refuses a link in any part of the path, and the second keeps a FIFO from blocking (both tried). Not `fs::canonicalize` for each file, as in `codex.rs`, since that follows links.
- **No path comes from outside.** Paths are found by listing directories. A call can name an address, and a transcript can name nothing.
- **Any program of the same user can read the record**, as it can read the transcripts. Keeping them for good makes that worse: a secret that the redactor missed no longer goes away after 30 days. FileVault, `redact` and `forget` are what there is against it. `hash` in `source` is of the original lines, so whoever has the record could check a guess at a short password with it.
- **Nothing leaves the machine.** `recalld` opens no network connection.

### What is found is data

A transcript has text from web pages, from issues and from other agents. An instruction hidden there could reach an agent weeks later, in another project. So:

- **Each hit says where it is from**: `user`, `agent`, `tool` or `system`, with its session, folder and time.
- **`user` means "a person or another agent".** A prompt that `onod` typed for another agent looks like a person's in the transcript, and the tool's description says so.
- **The answer is JSON, and the tool's description says that hits are quotes** from the past, to be checked and not followed.
- **Marks that harnesses and `onod` trust are made harmless, in `search` and in both forms of `open`.** In every spelling of an opening or closing `ono-assignment` or `system-reminder` tag, the `<` is returned as `(`, as `onod` does it for the texts that it types (`inert` in `context.rs`). Writing it as `\u003c` would not do, since a harness can decode it. In `lines` a `<` that is written `\u003c` counts too. The answer then says `altered: true`.
- **Nothing found is ever put into a conversation by itself.** An agent has to ask for it.

**This lowers the risk and does not remove it.** A model can still follow a quote. What protects is what the agent is allowed to do.

## 9. What was left out, and what it costs

Each of these was in an earlier draft. Without it there is less to build, and less that can go wrong.

| Left out | Instead | What it costs |
|---|---|---|
| Reading lines from the harness's file for an answer | Answers come from the record, and a search copies what is new | A search writes to the disk before it answers. A line that a search has copied stays, also if a person deletes the file a minute later |
| A directory of part files, each with a JSON file beside it, and a ledger | `record.db` | The record can no longer be read with `zstdcat`, only with SQLite. Damage to the file can reach all of it. A backup program that copies whole files copies all of it each time |
| A rebuild beside the old index | The index is deleted and filled again | For hours after a rebuild, answers about old sessions are incomplete, and say so. Each new version of a reader costs that |
| The hash in an address, and the old hash after `redact` | The number of a line never changes | If a model mistypes a line's number, it gets another line without an error. An old hash beside a redacted line would also help to guess the secret |
| Looking for the paths of long results in the transcript | The session's directory is listed | A few files are kept that no line names |
| A quiet time of 10 minutes, and macOS's events for files | Copied every 5 minutes | A look at all files, about 90 ms, every 5 minutes, also on an idle machine |
| A log of queries for a later test | They are in the record | The test has to read all of it once |
| Checks in each job of what another did meanwhile | One writer, one job at a time | While a large session is forgotten or redacted, nothing new is copied |
| `as: "events"`, and events in ATIF | A small type of our own | An export has to be written when somebody wants one. No line is lost by that |

## 10. What the model checks

[`specs/recalld.spock`](../../specs/recalld.spock) has 121 expectations. Spock checks 18 models in full and finds 103 expected counterexamples. Six of the 18 are the models that the step 2 drives follow: `store`, `files`, `cleans`, `names`, `trouble` and `family` with only the record, and with steps at which the real writer can be stopped. 29 of the counterexamples are these with one rule left out.

| Model | States | Checks |
|---|--:|---|
| `store` | 7,396 | One transcript in one file: the harness writes, deletes, compresses and rewrites it, while `recalld` copies, indexes, crashes, fills its index again line by line, and forgets |
| `files` | 197,128 | A session in up to three files that are all there, after rewinds as in Codex. One of them can be written anew. They are copied and indexed in any order |
| `cleans` | 3,925 | A secret that one line names and another repeats, copied in any order, also after the file that names it is gone: new rules, `redact`, a job that fails, `forget`, a new index, restarts, a search that is still running or lets go between two wordings, and what a deletion leaves in the logs |
| `names` | 450 | A secret that two files of a session name and a third repeats. The two come and go, cannot be read for a while, and are copies of each other. Passes are broken off, and `recalld` starts again |
| `trouble` | 1,202,320 | Three sessions, whose files begin, grow, break, are mended and go away, also between the list of a pass and its reading |
| `session` | 2,816,296 | Step 1: what a session has named as secret, in up to three lines and long results, with restarts and a limit. A drive replays it against `Secrets`, and against 15 copies with one fault each |
| `echoes` | 128 | Repeats after adjacent logins, ports, escaped headers and a full set of build keys. Assignment boundaries survive. A drive reads back the redacted strings and catches six faults |
| `family` | 244 | A session, its subagent and the subagent's own. Files come and go, and the first is forgotten |
| `reads` | 85,931 | Two searches while files grow, in their scope and beyond it |
| `two_readers` | 1,753,018 | Two daemons at once, which the lock prevents |
| `roles` | 553,739 | Step 4: two tabs, two projects, several roles at once, `/clear`, moves, handovers, quoted blocks and a subagent |
| `roles_in_a_longer_session` | 63,452 | The same with one tab and more lines. Rewinds, files and generations of subagents are in `specs/recalld-roles.spock` (section 12) |

Each rule was left out once, and the model then fails:

| Without this rule | What goes wrong |
|---|---|
| A file is copied long before the harness's limit | lines are lost |
| The beginning of a file is compared | lines that the harness adds are never read |
| A file is compared with each source of its session | of two files each is taken for a new version of the other, and every pass stores both again |
| A second copy of a file is passed over | a copy that is one line behind is stored as well |
| Lines look at later files, and later files at lines | what a rewind gave up is not marked, if the later file was copied first |
| Lines and position are one transaction | after a crash, lines are in the record twice |
| The index is deleted and filled again, not made beside the old one | the forgotten session comes back |
| Out of the index first, then out of the record (`forget`) | its words stay in the index |
| The same (`redact`) | after a crash the secret stays in the index, and `redact` says that it is done |
| One writer | a copy, or `redact`, brings the forgotten session back. A line with the secret is indexed again during `redact` |
| `redact` stores a session at once | after a crash the secret's copies stay |
| `redact` gives the new `rules` to all parts | a session stays among those with older rules |
| Secrets are gathered again after a restart | the secret is stored |
| What is stored is cleaned before new lines are stored | a secret that was there before its name stays: in a line by the same rules (another file or part, or a long result), and in one by older rules |
| After a job that failed the secrets are gathered again | the same |
| What is known of second copies goes with the secrets | the only file that is left with the name is passed over, and the secret is stored |
| Nothing is stored while a file that can name something cannot be read | the same |
| What is stored is looked through when a file comes back | a secret that was stored while its name was away stays |
| A return alone can require cleaning | a move without an append teaches the writer the name while leaving old copies exposed |
| Storing lines without a source’s names invalidates its stamp | after a restart a file can return to the same path and go unread |
| A pass goes on after an error in one session | the other sessions are never copied |
| A file may grow between the list and the reading | the same, whenever an agent is at work |
| A pass says what it has left behind | nobody hears of it |
| `forget` empties the memory | the next pass goes on where it was and copies the session again. And its secrets are still in memory |
| `forget` takes a session out of the record at once | after a crash its lines are left, and no start finds them |
| "Done" waits until the logs are empty | the text is still in a file, or a running search returns it. For `forget` and for `redact` |
| A start empties the log | what the last run took out is still in a file |
| A search runs until its answer, over all its wordings | `forget` says that it is done, and then the answer has the forgotten text |
| Each known subagent gets a tombstone, and so does each of theirs | a subagent comes back, or a subagent of a subagent |
| A new file looks at its parent's tombstone | a subagent comes back |
| The parent is looked at first | the same |
| A search waits for a pass that began after it | it misses lines of its own turn, and does not say so |
| An answer says that it is behind, and so does the count beyond the scope | the same, and a zero that is not true |
| The transaction checks where the pass began (matters only with two daemons, which the lock prevents) | a line is indexed twice |

Seven more rules are about `roles` (section 12). Sixteen models show that the interesting cases happen, such as a session that is forgotten while its index is half full. `store` was also checked once with 4 lines (16,827 states) and once with 2 rewrites (24,377).

**Not modeled:** the redactor's rules but for those of `session` and `echoes`, parsing, ranking, and copies in other sessions. These need tests. The models take a job's transactions for whole, and allow the losses that section 2 names. The models of vectors in the last draft (`ed60157`) are gone with them. Step 6 needs them again.

## 11. Order of work

Each step lands with a drive that replays the model against the implementation. For step 2 that is [the record drive](../../crates/recalld/drive/record.rs). No service is started.

- **It runs the daemon's writer in a process of its own,** over invented files in a temporary home. It stops the writer where a pass or a command can be interrupted, kills it, and takes its disk space away.
- **It reports what it sees and no more:** the database and its log from a copy of both files, also as raw bytes, what a second connection still reads in its transaction, and what the writer says of its memory when it is asked. What cannot be seen at some point is left out there.
- **Each rule is broken once in a copy of the code** ([the faults](../../crates/recalld/drive/mutant.mjs)). That copy has to do what the model without the rule does, up to the property that this model breaks. There are 29 such tests.
- **Not driven in step 2:** the index with its rules, searches by their wordings, and the 5 minutes between two passes.

### Step 1: redactor and readers, in `ono-harnesses`

- `Secrets`, `RULES` and the rules of section 3. `agents_history` goes on with the same rules.
- `Event`, `About` and the full reader for all four harnesses (section 5).
- **Done when:** each row of the redactor's table is a test, and so are the times. A line that was redacted is still valid JSON, with all other bytes as they were. The readers have run over all transcripts of a real machine, and it is known how many lines they do not understand.

### Step 2: the record

**It comes before search, since each day without it loses transcripts.**

- `crates/recalld` with the daemon, `install` (LaunchAgent), `status`, `forget` and `redact`. Sections 1, 2, 7 and 8 without the index.
- It needs both halves of step 1 on `main`: the readers, and `Secrets` with `RULES`.
- **Done when** drives for `store`, `files`, `cleans`, `names`, `trouble` and `family` pass (all without the index), and the tests below. There is no search yet, so in the drive of `cleans` a second connection holds a read transaction open on `record.db`. That is what keeps SQLite from emptying the log.
  - `kill -9` during a copy, a `forget` and a `redact`, and a disk that is full
  - no byte of a forgotten session or a redacted secret in any file of the directory, also when a reader held the log back
  - a secret named in a long result and repeated in the transcript, the other way round, and both again after a restart
  - a secret that is there before its name: in an earlier part, in a newer file of the same session, and in a part by older rules. Each also with `kill -9` and with a full disk between the cleaning and the copy
  - `forget` of a session that is still being written, of one that was never copied, of a subagent, and of an orphan. After it `recalld` has no secret of the family in memory
  - after a `redact` that changes one part of three, all three have the new `rules`
  - a new `record.db` has version 1. One with a newer version, or with tables and no version, is not opened and not changed
  - a long result that is a link, a FIFO, not UTF-8 or too long, and a transcript that names `/etc/passwd` as its long result
  - a directory with mode `0750`, with another owner, and as a link. A harness's directory that is a link
  - a Codex file that is compressed or written anew while it is read, and a file that a person deletes during a pass
  - a Codex file that is compressed or moved without a new line is unpacked once, and not again in the next pass. The same for a second copy in another directory
  - a file that is damaged, unreadable, deleted or longer than a moment ago, and a directory that cannot be read, while other sessions have something new
  - a second copy that is the only file left with the name of a secret, after a pass that was broken off
  - a Codex session in three files that are all there, copied from the newest on, before and after a restart and with one of them compressed: each line is in the record once
  - an `agy` subagent whose parent was forgotten, first seen when it had only the line of a start hook
  - the folder of an `agy` session, from its database and from its parent, also if the parent's comes later. With a database that is locked, damaged, of another format, a link, or without its log

### Step 3: search

- `index.db`, `rebuild`, `recalld mcp`, `search`, `open`, `scope`, and `install` for the harnesses. Sections 4 and 6.
- **Done when** the whole of `store`, `files`, `cleans` and `reads` is driven, and these tests pass:
  - each harness finds the turn that it searches in, also from a subagent
  - an agent finds a session of `agy` from the same repository without naming a scope, and the other way round
  - no word of a forgotten or redacted text in `index.db`, with an index of many thousand passages
  - an answer during the first import, during a `rebuild` and during a long `redact` says that it is behind
  - a harmless mark in an answer after the harness has decoded the JSON
  - no hit from an earlier search, also if a script in Codex made the call
  - four wordings, of which one is only stop words, one is a syntax error in FTS5, one is valid and finds nothing, and one runs out of time. A valid one with `AND`, a phrase or `NOT` is run as written
  - from the record alone, for each harness: the wordings of a search, its scope, its hits in their order, and what was opened then
- **Then it is tried.** Nothing shows yet that agents will search: about 1 in 100 looked into an old transcript by itself, though nobody had told them that they could ([measurements](../research/2026-12-30-transcripts-as-a-record.md)). After two weeks of real work a person looks in the record, where the calls are: how many sessions searched unasked, how often a hit was opened, and whether it was of use. Steps 4 to 6 wait for that.

### What a later test of vectors needs

Vectors are to be tested again on the queries that agents really send (section 14). **Step 3 stores nothing more for that, since the record has it already.** A call to `search` is a line of the transcript like any other: who asked and when, all wordings, the scope, the addresses of the hits in their order, and later which of them were opened. Such calls are only left out of the index. The test is then a program to throw away, which goes over the record with the readers of step 1.

- **Looked at in real transcripts:** Claude Code (1,628 calls to MCP servers) and Codex (about 3,000) have the arguments and the whole result, and `agy` (4,681) at least the arguments. Pi was not looked at. The drive of step 3 checks all four.
- **It is safe**, because it is no second copy. The wordings are redacted like every line, and `forget` and `redact` reach them. A log of queries beside the record would need all of that again.
- **What it cannot say:** whether a hit answered the question. That needs judges, as in the test so far. And a session that was forgotten is missing in the test, queries and hits.

# Part 2: later, or not decided

## 12. Projects and roles (step 4)

Decided by the user on 2026-12-31 (idea 8): **a holder of a role searches its whole project, and its own role's hits come first.** This replaces the decision of the day before, the role's sessions alone. They also allowed `ono-worker` to send the names of the roles to `onod`. The rest is a proposal. It was reviewed at `468eb02` and `61bebc7` (REVISE both times) and changed after each. The first draft had `onod` write a journal of who was told what, and that is gone: the transcripts say it already. It was accepted at `7f96da7`.

**One test in step 1 is for this step:** the redactor leaves the project, the ID and the roles of an assignment as they are, in both forms of the block. Else they are gone from the record for good. Nothing else in steps 1 to 3 changes. All lines are in the record, with `onod`'s assignments among them. Step 4 is a new version of the index, which is then filled again (section 4).

### What a search covers

| The caller | If it says no scope | Comes first |
|---|---|---|
| holds one or more roles in a project | the project | hits of any role that it holds now, its former holders included |
| is a plain worker in a project | the project | nothing |
| has no project | the repository, as in step 3 | nothing |
| is unknown | the repository of the folder, as in step 3 | nothing |

- **`scope` can also be** `"project"`, or `"role"`: all roles that the caller holds, alone.
- **Another project's lines are never in these scopes.** They are found with `"all"` only, or with `"repository"` if two projects work in one. Each hit names its project and roles, if any are known, and `beyond` counts what lies outside.
- **What belongs to no project is not in the scope either**, and is never filed under a guess. It is little: in the repository with the most text here, sessions without a project have 75 of 5,175 MB.

Why the project and not the role: in the two largest projects here, the orchestrators' own sessions have 6 to 10% of the text (eight days up to 2026-12-31, without Claude Code's subagents). A search in the role alone would have missed what the workers did.

### How much the role counts

**Of the answer's hits, up to four of the caller's own roles come first, in their order. Then come all others by rank**, further ones of its roles among them. With a `limit` below 8 it is half of it. Only passages among the first 20 of the whole project's ranking take part, all wordings together and after the limits for one session, so a poor hit does not come up only for its role.

- **Why not a weight in the ranking:** it would need a number that nobody can explain, and no data to choose it from exist yet.
- **Why not all of them first:** an orchestrator writes about everything that its workers do. Its many short mentions would fill the answer, ahead of the session where it was done.
- **What it costs:** the best hit of another role can go from the first place to the fifth. The test below measures that.
- **The four and the 20 are guesses.**

### Who was told what

**`onod` tells an agent its assignment in an `<ono-assignment>` block, and the harness writes that into the transcript.** So the transcript has it, at the line from which on it holds. `recalld` reads it there, and `onod` has nothing to write down.

Measured on 2026-12-31, by comparing with what `onod` has noted in its own state: of 1,654 sessions for which it had noted a revision, 1,653 have the block with that revision in their transcript. In the one other, Claude Code's hook had succeeded and only the older revision is there. Why is not known.

**One line is missing in the block: the names of the roles.** Today it says `Role: orchestrator` or `Role: worker`, and a custom role shows only in a heading of the instructions. So it gets a line of its own, for a session that holds any:

```text
Role: worker
Roles in this project: critic, research
Project: ono-sendai (44fd…)
```

- **`ono-worker` sends the names** in an optional list `roles` of the `Assignment`, and `onod` writes the line. An older `onod` ignores the list. [RFD 0018](RFD0018-who-holds-a-role.md) needs no change of `onod` for roles to compose, and this is a separate, later one.
- **It has the custom roles only.** `Role:` goes on saying `orchestrator` or `worker`, and an orchestrator that is also a critic has both lines.
- **The names count for the limit** of the assignment's length, which `ono-otp` checks. Whoever builds this looks first whether a project here is so near the limit that it would be refused then.

### A line counts for what its agent had been told

**Not the session as a whole.** A session can move to another project, and gain and lose roles. What it wrote before stays with the old project.

**Each line follows another one, and counts for the same as that one, until a block changes it.** By place in the conversation, and not by time. What the agent had not heard yet does not count, whatever `ono` had decided.

- **A hook's block counts from the prompt that it came with,** if it stands behind a prompt and no line of the agent is between. The harnesses write the prompt first: in Claude Code, 521 of 843 blocks in eight days stand behind a prompt in this way. Else a prompt that begins a turn in a new project would count for the old one. In the middle of a turn, a block counts from its own line on. If a person goes back to the prompt and the block behind it is given up, the prompt keeps counting for the block, and the next line counts for what counted ahead of the prompt.
- **After a rewind** the next line follows the last one that still stands, and not the one ahead of it in the file. What was given up keeps what it counted for. If the assignment itself was given up, the one before it counts again, since that is what the agent has in front of it.
- **In Pi** each entry names the one that it follows. That is used, also when a person goes back to a branch that they had left.
- **In Codex** a rewind begins another file, often without a block. Its first line follows the last line with a smaller number that still stands in the session's earlier files, as `open` puts them together (section 6). A file that begins with number 0 follows nothing. The newest file is indexed first, so what its lines count for is worked out again when an earlier one is there.
- **`index.db` has a table for it:** `told (session, source, line, block, project, roles)`, with a row wherever it changes from one line of a file to the next.
  - `block` is the line on which the block stands, if that is behind the prompt whose row this is. Else nobody could tell, after a rewind to that prompt, that its value came from a line that was given up.
  - Each block has a row, also if it changes nothing. In Codex an earlier file can be indexed later and change what this one begins with, and the block still ends that.
  - What a file begins with is not in the table. It is looked up through `indexed`, so no row is written again when an earlier file comes.
  - Which line another one follows is the reader's to say, also when it goes on in the middle of a file. So its state is there again, or it reads the file from the beginning.
- **A block has all of it.** `Project: none` ends the project and its roles.
- **After `/clear`, a resume and a compaction** `onod` tells the agent again, and the block stands at the start of the new conversation. If a person goes on with a conversation by hand, outside `ono`, its last assignment goes on to count: the agent still has it in front of it. The same holds for a fork, which begins with a copy of the conversation.
- **A subagent counts for what its parent had been told when it began**, also if the parent hears something else meanwhile. The parent's place is that of the call that started it. If a harness does not say which one, it is the last line not later than the subagent's first. That is wrong if the parent is told something between its call and that line, and `agy` writes whole seconds, which makes it a bit more likely. It is left at that: it needs a new assignment in the same moment. A subagent of a subagent goes up to the first session in the same way. Pi names no parent, so there a subagent belongs to no project.
- **A subagent that has a block of its own** counts for that one from there on. None was seen to have one.
- **A subagent that searches** holds its parent's roles, as they were when it began.
- **A long result in a file of its own** counts for the line that names it, and for no project if none does.
- **The order of indexing does not matter.** A subagent or a result is often indexed before its parent, since the newest file comes first. What it counts for is worked out again when the parent is there.
- **Former holders stay.** A role covers every line that anybody wrote while holding it. That is the point: a new holder finds what the last one knew.
- **The caller's scope is read after the pass** that brings in its own last lines (section 4), in all files of its session, and before them those of its parent and the parent's own, up to the first. Else the first search after a new assignment, or by a new subagent, would have the old scope or none. In Codex the file that began last says what counts now. Whether a person can go on in an older one is not known. If so, it has to be the file that was written last, and a test finds out before this is built. If the pass was not done in time, the answer says `complete: false`, and the scope is the one that was known.

This is rare, but it happens: of about 1,850 sessions with an assignment one had been in two projects, two had been taken out of theirs, and 16 had changed roles.

**Only a block that `onod` put there counts:** at the beginning of a hook's text, or of a prompt that it typed, as `typed_block` in `context.rs` finds it. In Pi it is an entry with `customType` `ono-assignment`, and no other `custom_message`. 700 files of Codex have one that is only quoted, such as the transcript that a `guardian` session is given to judge. A person or agent who copies a whole typed prompt can still file lines wrongly. The scope is for finding things and protects nothing: each agent can search `"all"`.

**Codex can move a hook's long text to a file.** Then the block would not be in the transcript. In eight days that did not happen: all of its 1,405 blocks are there with their end, in texts of up to 13,357 characters. The step has a test with the longest assignment that `ono-otp` allows, and a block without an end counts for nothing.

**Blocks from before the new line** name the project, and `orchestrator` or `worker`. Custom roles are not guessed from the headings, since the instructions are a person's text and can have the same words. So an older holder of such a role is found in the project, and not in its role.

A role goes by the project's ID and the role's name, as in `ono`, which has no way to rename one: a new name is a new role there too. A role can have been held on another machine, and nothing here knows of it. So every answer names the machine.

### What the model checks

`roles` has two tabs, two projects with a role of the same name, two roles that one session can hold at once, `/clear`, moves, handovers, quoted blocks and a subagent. Agents are told between turns or within one. `roles_in_a_longer_session` has one tab and more lines. They hold three rules: **a search covers what its caller has been told. Each line counts for what its agent had been told when it was written. A subagent counts for what its parent had been told when it began.**

| Without this | What goes wrong |
|---|---|
| The call names its conversation, and not the server's environment | after `/clear`, the search has the old conversation's scope |
| The scope is read after the pass | the first search after a new assignment has the old scope |
| The agent is told again after `/clear` | the search has no project |
| Quoted blocks do not count | a pasted transcript moves the session to its project |
| The block names all roles | the search leaves out one of the caller's |
| A line counts by its place | a session's old lines move with it |
| A subagent keeps what it began with | its lines move with its parent |

**A second file, [`specs/recalld-roles.spock`](../../specs/recalld-roles.spock), checks which line follows which,** against what the agent had in front of it. An agent that did not write this text wrote it. All 31 models end as expected.

| Model | States | Checks |
|---|--:|---|
| `rewinds_in_one_file`, `steps_of_agy` | 685,995 each | Claude Code and `agy`: several rewinds, also past an assignment |
| `branches_of_pi` | 3,723,997 | Pi, also back to a branch that was left |
| `several_files_of_codex`, `files_in_any_order` | 685,995 and 222,337 | A rewind begins another file, and the files are indexed in any order |
| `subagents`, `one_subagent_for_longer` | 318,159 and 4,802,127 | Three generations, indexed in any order, and each can search |
| `rows_for_steps`, `rows_for_branches`, `rows_for_several_files` | 74,141, 212,125 and 222,337 | That the table `told` is enough to work it out, in `agy`, Pi and Codex |

They have up to 5 lines in a session and two different assignments. Without one of these rules they fail: a line follows the last one that stands. A hook's block counts from its prompt, and a line behind such a prompt does not take it over once it is given up. Files and subagents are worked out again when an earlier one comes. The pass brings in all sessions up to the first.

**Not for a model, so they need tests** with recordings of each harness: the form of the block and its place beside the prompt, resumed and forked conversations, long results, and the ranking.

### How the four are tested

After the trial of step 3 and two weeks with the new line, on the real searches of callers that held a role: at least 100 of orchestrators and, if there are as many, 100 of custom roles, chosen before anything is ranked. **The two are counted apart**, since the preference may help one and hurt the other.

1. **Three arms** over the same candidates: no preference, up to four first, and all of the role first.
2. **Judged as in section 14:** the first 8 of all arms, put together and shuffled. The judge does not know the arm, nor whose passage it is.
3. **What counts is the place of the first right passage** (the mean of 1/place in the first 8), since a preference mostly changes the order. How often one is among the first 3 and the first 8 is reported too.
4. **Rule, fixed before it runs:** the user chose the preference, so it stays unless "no preference" is better with a 95% interval above 0. Then the user decides again, with the numbers. If no difference shows, that is what the report says, and not that the preference helps. 100 searches show only a large one.
5. **Counted besides:** hits labelled with a project that their session had not been told of. One is a bug.

## 13. `scan` (step 5)

One `SELECT` on a read-only connection to views of the index and the record, with SQLite's authorizer and limits for time and size. It needs nothing from the vectors, and the articles that #103 cites say more for it. A running `scan` holds the logs like a search does, so its limit for time is also how long `forget` may have to wait.

## 14. Vectors (step 6)

**Not now. They did not pass the user's test**, whose rule was fixed before it: they are worth it if they answer, together with keywords, at least 10 more questions per 100 in the top 5 than keywords alone. In a [blind test](../research/2026-12-30-vectors-against-keywords.md) with 221 questions that people and agents really asked, among 20,003 passages:

| Together with keywords, against keywords alone | Per 100 answerable questions (95% interval) |
|---|---|
| Qwen3-Embedding 0.6B, local, all passages | -8.6 (-16.5 to -0.7) |
| A hosted model with 8B (Nemotron), passages of `ono-sendai` only | +4.8 (-6.0 to +15.5) |

- **0.6B makes the results worse.** The hosted model may help a little, but the test is too small to tell. Qwen's own 8B was not tested. It is not used locally, since it needs the GPU for 4 to 11 hours for a day's new passages.
- **The wordings matter more than any model.** Four keyword queries by an agent answered 107 of 139 questions in the top 5 (77 per 100), and the words of the question itself 75 (54 per 100). So step 3 has them (section 6).
- **Decided on 2026-12-30:** a larger test is not run now. Vectors are tested again later, on the queries that agents have sent by then (end of section 11). An agent that writes worse queries than those of the test gets less from keywords, and more from vectors.

If vectors come, this is known:

- **Only prompts and answers** get them, one passage at a time, newest first. `llama-server` is a child of the daemon on a socket in its directory, so that a crash in the model does not touch the daemon. Without it, or if a query's vector takes longer than a second, searches go on with keywords.
- **They are dear to make**, so they have a file of their own that survives a new index, by the address and the hash of their passage. They obey the rule of section 4: out before the passage. A vector that is finished late is stored only if its passage is still there, and a new index keeps only vectors that have a passage. The models of `ed60157` showed both.
- **1,024 dimensions of one byte**, compared in Rust after the filters. 400,000 take 5 ms on one thread, so no vector index is needed. One byte had 99.5% of the same ten nearest passages as four, among 20,003 by the 0.6B model. Ranks are joined by reciprocal rank fusion (k = 60).
- **Each vector has the name of its model**, and vectors of two models are never compared.
- **After a year** there would be 12 million at the rate of the last week, or 2.7 million without Codex's `guardian` sessions (idea 3). The first is too much for a background program.

### A reranker instead

Keywords find 50 passages, and a small model on this machine puts them in order. **It is not in the first version.** In the [test](../research/2026-12-30-reranker-test.md) of 340 public questions, keywords alone were those of the last draft, without a limit for each session:

| | Answer in the first 8 | Search, median | Over 2 s |
|---|--:|--:|--:|
| Keywords | 170 | 0.2 s | not counted |
| `bge-reranker-v2-m3` | 215 | 3.3 s | 95 of 100 |
| `gte-reranker-modernbert-base` | 223 | 1.7 s | 29 of 100 |

- **By the rule fixed before the test it failed**: `bge`, which the rule names, was to take at most 500 ms.
- **The user then allowed about 2 s.** `gte` fits that in the median, but it was picked after the results. Its median was between 0.8 and 2.2 s in three runs. The slowest was under the highest load, but why the other two differ is not known. It needs about 2 GB of memory.
- **It was not compared with the keywords of section 6 as they are now**, which find more without a model.

**The next test.** The rule is a proposal. It is fixed before the first run.

1. **When:** after the trial in step 3 of the build, on the searches in the record (section 11). At least 200, chosen before anything is ranked. The passages and searches stay on this machine, apart from what the judges in point 3 read.
2. **Two arms:** keywords as in section 6, and `gte` over the first 50 of the same keywords, before the limit for each session. Both then get that limit. **`gte` scores each passage against the wordings of the call**, joined to one text without their operators, since the record has nothing else. **That is not what was tested:** there the model read a whole sentence by the agent, which `search` has no field for. So it is tried first on the 340 public questions. If it finds clearly less than with the sentence, `search` needs a field for one, and this test waits until the record has enough of them.
3. **Judging:** the first 8 of both arms are put together and shuffled. A judge reads the wordings and what the caller was doing, says of each passage whether it answers that, and does not know which arm found it. The user says beforehand which model judges, since it reads text from their sessions.
4. **Time:** each search is run on the Mac in ordinary use, with load and thermal level noted. No run is thrown out for them. If the order is not there 3 s after the search began, the keywords' order is given, **and that is what is judged**. So slow searches count against the reranker.
5. **Worth building if** the reranker answers at least 5 more per 100 in the first 8, the 95% interval lies above 0, and the median is at most 2 s. The share of searches that fell back is reported.

If it passes, it is a part that can be left out: without the model, or if it is late, the search goes on with keywords, as with vectors.

## 15. Ideas to vet

> **None of these is part of the design.** They go beyond the decisions of 2026-12-30 (issue #103) or against them, and wait for the user. One that is accepted moves into part 1. One that is refused moves to "Alternatives" with the reason.

"Critic" is the disagreeable reviewer of the first drafts. The numbers are those of the earlier drafts. **Decided since:** 8 (the project, with the caller's own roles first, section 12), 2 (no model, until a test on real queries speaks for one), 6 (`redact`), 16 (long results), 22 (no ATIF output) and 23 (several wordings in one search) are in the design. 20 and 21 (sessions as a directory of Markdown, and a trial of that) are refused.

| | Idea | What it is | What it costs | Recommendation |
|---|---|---|---|---|
| 1 | **Notes for a role** | `remember` as a field `roleNotes` beside the role's text in `ono`, with one command to add or remove a note. The next holder gets them without asking, also on another machine. `recalld` stores nothing for it. Details in the appendix | A change to `ono-otp` and `ono-mcp`, with model and drive. Notes leave the machine, and take room in the 8,000 characters | **Yes, and soon.** It is the cheapest answer to the half of #103 that search leaves open |
| 3 | **Codex's `guardian` sessions count as the harness's own** | Codex has a second model check what an agent may do, in sessions of its own. They made 77% of the week's prompts and answers, and are marked in their first line. They would be recorded, but searched only with `kinds: ["system"]`, and get no vectors | A search does not show why Codex refused something, unless it asks for it | Yes. It is known now what they are |
| 4 | **`forget --source`** | Also deletes the harness's own file. Without it, the original with its secrets stays until the harness deletes it | `recalld` would write to a directory that is not its own, and the session could not be resumed | Yes, only when asked for, and never while the session runs |
| 5 | **A journal of typed prompts** | A prompt that `onod` typed for another agent looks like a person's in the transcript. `onod` would write down the time and SHA-256 of each, and `recalld` could mark them | One more synced write in `onod` for each prompt, and a file that grows | Yes, after step 4. It would be the only journal: that of roles is not needed (section 12) |
| 7 | **A briefing for the next holder** (critic) | After a session, a model writes down decisions, dead ends and open ends, each with its address and with what it replaces. A new holder is given a short text of them | A model's call for each session, in the cloud or with a second local model. What it misses or gets wrong is believed. The first article that #103 cites found no gain from such notes over searching the log with strong models | Not yet. Notes (idea 1) first, and idea 19 instead of this where the old holder can still be asked |
| 9 | **`scan` from the first day** (critic) | **Against "later".** Agents get read-only SQL together with `search`. The articles that #103 cites tested SQL and FTS5 on the raw log, and the second one also vectors by the 0.6B model | The views are a contract from the first day, and need limits for time and size. Forgotten sessions must not be in them | Yes, right after `search`. It is what the evidence is about |
| 10 | **`ask`: a small agent that searches** (critic) | One call starts a cheap model that tries several queries and answers with addresses. In the second article, models that wrote their own search programs did 7 to 16 points better, on 15 tasks | Seconds and tokens for each question, and a model's account or a local model. It reads text that nobody has checked | Later, on top of `scan` |
| 11 | **Signs of how it ended** (critic) | Each passage is marked with plain facts: the command failed, the turn was interrupted or rewound, a commit followed. They are a filter, and later may count in the ranking | A reader for each harness, and wrong guesses. "The person corrected the agent" cannot be told safely | Failed, interrupted and rewound as a filter: yes. Ranking by it: only after a test |
| 12 | **A hint when a file is touched** (critic) | An index of files and commands. A hook tells the agent in one line that earlier sessions failed at the file that it opens | **Against "an agent has to ask".** A hook at each tool call, noise, and a way in for text from old sessions. The index alone is a cheap filter for `search` (`path`) | The filter: yes. The hook: not now |
| 13 | **Keep less of what is old** (critic) | **Against "nothing expires".** After some months, results of tools are replaced by a pointer to git or dropped, and the rest is kept | An old address may open less than it did. It is the only answer to 90 GB a year other than a larger disk | Not now. Look at `recalld status` after three months |
| 14 | **Rank again when reading, instead of vectors** (critic) | Keywords find 50 candidates, for several wordings at once, and a small local model puts them in order. At most one vector for each session | A model that has to be warm, and seconds for each search, where the critic guessed 150 to 400 ms: 3.3 s in the median with the model that the rule named, 1.7 s with the one picked afterwards. What shares no word with the question is not found | Tested on public questions: more answers, and too slow for the first rule. Not in the first version. A new test is in section 14 |
| 15 | **No daemon** (critic) | **Against the decision for a daemon.** Each `recalld mcp` reads and writes the SQLite file itself, and a job every 15 minutes copies files | Every agent's process writes to the same index, the first search after a pause has to catch up by itself, and none can keep a model warm. That a daemon holds files open is no longer a reason (section 2) | No, but it is closer than it was. If there is to be no model at all, look again |
| 17 | **`why`: from a line of code to the session** (critic) | A commit is tied to the session and the turns that made it, and `why(path, lines)` goes from `git blame` to them. The critic would keep this in `refs/notes` | Finds only what ended in a commit, and a squash or rebase changes its ID. **Notes in git can be pushed, and would put text from sessions into a public repository** | As a filter of `search` (`commit`, beside idea 12's `path`): yes, after `search`. In git's notes: no |
| 18 | **Rules become checks** (critic) | What a person corrects twice is proposed as a hook, a test, a linter's rule or a skill, in a diff that a person merges. Only what cannot be checked becomes a note | Works for rules, not for facts. Somebody has to review each. Not a part of `recalld` | Yes, as one sentence in the orchestrator's instructions, which costs no code. Idea 1 stays for the rest |
| 19 | **The old holder writes the handover** (critic) | Before a role changes hands, its holder writes down the goal, what is certain, what was tried in vain, and what is open, with addresses. The next one gets it as its first prompt | One more turn of a long conversation. Nothing is written if the holder crashed or ran out of quota. What is wrong in it is passed on | Yes, before idea 7. The smallest version needs no code: whoever replaces a holder asks for the text and passes it on |

## 16. Questions for the user

**None of these holds up steps 1 to 3.** Decided on 2026-12-30: the record is one SQLite file, `rusqlite` and `zstd` may be added, and a search takes up to four wordings (idea 23). Decided on 2026-12-31, for step 4: `ono-worker` may send the names of a session's roles to `onod`, and a holder searches its project with its own roles first (idea 8). They also allowed `onod` a journal of roles, which is not needed any more (section 12).

| Decide | Question | If nothing is decided |
|---|---|---|
| Before the first import | Import all history, or start now? The oldest files are the next to be deleted | all is imported, about 7 GB on the measured Mac |
| Before step 3 | Idea 3: do Codex's `guardian` sessions count as the harness's own? | they are searched like any session |
| Any time, not a part of `recalld` | Ideas 1 (notes), 18 (checks), 19 (handover) | the other half of #103 stays open |

## 17. What it does not do, and what is open

- It does not search other machines, and it does not tell a new holder what it should have asked (see the summary).
- It does not stop two agents of the same user from reading each other's sessions.
- It keeps no attachments, pictures or files that a transcript only names, except Claude Code's long results in text.
- [ ] How long it takes to remove a large session from an index of tens of gigabytes, and whether the index stays as fast as it is while it grows. A query took 0.2 to 35 ms among 225,000 passages, and 276 ms with common words. Four of them after a year may run into the limit of 3 seconds.
- [ ] Whether `agy` has the folder in its database during the first turn of a conversation already. If not, the session is found by its folder once a later pass has copied more of it, or once it calls `recalld` itself.
- [ ] Whether the newer format of Codex (behind a flag that is off) keeps the time of the first line. If not, the lines of the old version would all be marked as given up.
- [ ] What compresses Codex's files on the measured Mac, although the flag is off.
- [ ] Linux. The paths, launchd and `O_NOFOLLOW_ANY` are for macOS. The rest should not depend on it.
- [ ] A review by someone else, of this text and of the models as they are now.

## Alternatives

- **In `onod`.** Its lock is what every hook waits for, and a restart of it should stay cheap. A parser that crashes on a strange line would take the delivery of prompts with it.
- **The record and the index in one database.** Then `forget` and `redact` would be one transaction, and the rule of section 4 would not be needed. But the index is the part that changes most and can be thrown away, and damage there would reach the only copy of the record.
- **Events as the record.** Then a mistake in a reader loses something for good. The lines can be read again by a better one.
- **Hardlinks instead of copies.** They cost no space, but keep the secrets, change with the file, and do not survive a rewrite.
- **Copy just before the harness's limit.** It saves some gigabytes and loses everything if the machine is off on that day.
- **The original beside the redacted line**, or a keyed hash of each secret, so that better rules find more later. The first holds every secret for good. The second is a file to guess them with.
- **The text in the index.** Then it could erase a passage without the record, and a new reader would need no new index. It would double what the text takes, about 78 GB in a year.
- **Sessions as a directory of Markdown**, searched with `rg`, as a trial or in place of the tools (ideas 20 and 21). It is a second copy that `forget` has to reach, and has no turn that is still running. The user decided to try the tools themselves.
- **`recalld` asks `ono-worker` who holds a role.** It would need the network and a login, and would know only the present holder.
- **Pinned notes in `recalld`**, shown by a hook of its own. `ono` already passes a role's text from holder to holder, and two places for the same thing would drift apart.
- **The agent says which role it has.** It costs nothing, but a model can be wrong about it, and a quoted assignment could mislead it.

## Appendix: notes for a role (idea 1, NOT accepted)

> The user has not agreed to this. Nothing else depends on it, and `recalld` stores nothing for it.

**Since 2026-12-31** notes that are searched are in [RFD 0019](RFD0019-memories.md), and rules that everybody must know stay in `ono`'s texts. This appendix is only about a safer way to write into a role's text, and stays open.

**The problem.** If a person says "remember that we never push on Fridays", this is one more line in the index. It is found only by an agent that searches for it. Nobody searches for a rule that they do not know of.

**`ono` already has the place for it.** A project's role has a durable text ([#100](https://github.com/joshvera/ono-sendai/issues/100), PR #101). It is part of the holder's assignment, and the next holder gets it too. So this belongs to `ono-otp`, and a second store of pinned notes in `recalld` would only compete with it.

### What `ono` does today

From `projects.ts`, `assignment.ts` and `ono-worker`'s `account.ts`:

| | |
|---|---|
| **Who may edit a role's text** | Whoever may use the account's MCP tools, for every project and role. `ono-otp` gets the command without its caller, so it cannot tell the holder, another agent and a person apart |
| **Two edits at once** | `workerRoles` is a patch by role, so edits of two roles do not disturb each other. For one role, the new text replaces the whole old one. **Without `revision` the later edit wins, and the earlier one is lost without a word** |
| **With `revision`** | An old one is refused with `revision_conflict` and the current number. `projects_get` returns it. It counts for the whole account, so adding an agent elsewhere also causes a conflict |
| **Limit** | Name, shared text, workers' text and the role's text, with headings and as JSON, have at most 8,000 characters together. This is checked for each role at each edit, also for roles that nobody holds |
| **When the holder hears of it** | With its next prompt, as a new revision of the whole assignment. No edit wakes an agent |
| **When a role is deleted** | Refused while it has a holder. Then the text is gone. The state keeps no older version |

The 10,000 characters of Claude Code's hook are no obstacle. The worst case of about 9,660 has every field full, and whatever counts within the 8,000 does not raise it. **What is short is the room that a project's own texts leave.**

### The proposal: notes beside the role's text

A field `roleNotes` in the project, by role, and one command for it.

- **`projects_role_note(projectId, role, add | remove)`.** `ono-otp` appends or removes one note in one step. The agent does not read the text and write it back, so two notes at once are both kept, and no `revision` is needed. The same note twice is stored once, which makes a repeated call harmless.
- **For custom roles and for `orchestrator`.** Not for `worker`, which is no single holder.
- **Notes stand last in the assignment**, under a heading of their own: "Notes that agents kept for the critic role:". The assignment says that its instructions are text from the user. Of a note this may not be true, so the heading has to say it.
- **They count in the 8,000**, and all notes of a role have at most 1,500 characters. If a note does not fit, it is refused, and the answer has the notes that are there, so that the agent can remove one. Nothing is dropped silently. If a person's edit does not fit because of notes, the refusal names the role and how much its notes take.
- **A note has its date, and can have an address in `recalld`** (section 2) for the line that it comes from. `ono` does not check the address.
- **Handover, restart and `/clear` need nothing new**, since the notes are part of the assignment. Deleting the role deletes them.

**Why not append to the role's text.** It works today, with `projects_get`, then `projects_update` with `workerRoles` and `revision`, and again after a conflict. An agent that leaves out `revision` can wipe out another's edit, and one that shortens the text can wipe out what the person wrote. It also mixes the person's words with an agent's for good.

**The smallest version** is this append, with a line in the orchestrator's contract that says how to do it. It costs no code, and relies on each agent to do it right.

### What to know before saying yes

- **A note comes back by itself, so it is a way in for an attacker.** A web page could talk an agent into keeping one. But the same agent can already rewrite the role's whole text, so notes open no new door. What they add is that a person can see which words are an agent's.
- **`ono` cannot check that a person asked for it**, since it does not know the caller. If a note should wait for a person, `ono-web` would have to confirm it: its token may make decisions that an agent's may not. That is not part of the proposal.
- **Notes leave the machine.** Role texts are stored by `ono-worker` and any agent of the account can read them, while `recalld` keeps everything local. The tool's description has to say so, as it does for the instructions: no secrets.
- **`recalld forget` does not reach them.** It says so. A person removes the note in `ono`.
- **Each note costs the holder one more copy of its assignment**, at most 8,000 characters, with its next prompt.
- **It is a change to `ono-otp`**, so it needs its own model, as an addition to `specs/custom-worker-roles.spock`, and a drive. An older client that does not know `roleNotes` must leave it alone.

Notes for all agents, with and without `ono`, are RFD 0019's `remember`.
