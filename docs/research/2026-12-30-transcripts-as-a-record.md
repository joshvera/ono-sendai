# Transcripts as a record: when lines are written, what becomes of the files, and who calls an MCP server

`recalld` reads transcripts in place while an agent works, and has to know which agent asks. This looks at what the four harnesses do.

- Date: 2026-12-30, on one Mac (Darwin 27.2.0, Apple M4 Max, 16 cores, 128 GB)
- Claude Code 2.1.358, Codex 0.180.0, `agy` 1.6.6, Pi 1.10.0
- For [RFD 0015](../rfds/RFD0015-recalld.md)
- Goes on from [2026-12-23-agents-history.md](2026-12-23-agents-history.md) and [2026-12-24-transcript-activity.md](2026-12-24-transcript-activity.md)

## In short

| | Written before the tool runs | Its file later | What a call to an MCP server says of the caller |
|---|---|---|---|
| Claude Code | prompt, text, the call itself | deleted after `cleanupPeriodDays`, 30 by default | the ID of the tool call; the session's ID is in the environment |
| Codex | the same | can be compressed, unpacked again, or written anew | thread, session and turn |
| `agy` | the same | nothing seen | the conversation |
| Pi | the same | nothing seen | **nothing** |

**So a search that first reads the new lines finds all of the turn that it is called in.** And a path with an offset does not name a line for good.

## Lines during a turn

Each harness ran one turn in print or exec mode, in an empty home of its own, against a local server that posed as the model. The turn was: a shell command, a call to an MCP server, another shell command, a last text. Each tool read the transcript when it began, and again after 0.1, 0.25, 0.5, 1 and 2 s.

In all four, and in every look from the first on, these were in the file: the prompt, the text said just before the call, the call itself, and all earlier texts and results. No line was seen half written.

This is one clean run for each harness. `agy` took three, since it refused the first calls for wrong arguments. The earlier note found lines of `agy` 3.7 s behind (median), counted from the time that the step began. Here nothing was missing when a tool started.

## What becomes of the files

**Codex**, from its source at `rust-v0.180.0` (`rollout/src/compression.rs`):

- A file that was not modified for 7 days can be replaced by `<name>.jsonl.zst`. To go on with the conversation, Codex unpacks it again. The flag, `local_thread_store_compression`, is off by default.
- On this Mac `codex features list` says that it is off, and yet there are 1,387 such files in `sessions` and 1,931 in `archived_sessions`. None is younger than 7 days. What compressed them is not known.
- Another flag, `background_paginated_rollout_migration`, is under development and off. It replaces a file with one in a newer format that keeps the conversation as the model sees it, and not each line.

**`agy`** writes `transcript_full.jsonl`, a shorter `transcript.jsonl`, and `chunks/transcript_full/NNNNNNNN.jsonl`. In all 1,335 conversations that have the full file, the chunks add up to exactly its size. They are copies, so whoever reads both has each line twice. 16 conversations have no full file.

**Who the parent of a subagent is**

| | |
|---|---|
| Claude Code | the file is in a directory of the parent's session, and its lines have the parent's `sessionId` (150 of 150 looked at) |
| Codex | `parent_thread_id` in the first line (828 of 1,200 files of this month, which is all that have a `subagent` as `source`) |
| `agy` | the first line of the file is a `SYSTEM_MESSAGE` with `sender=` and the parent's ID. 43 files name another conversation there, and in 40 of them that one had called `invoke_subagent`. The parent's own lines do not name the child. The hooks and `_meta` have `root_conversation_id` |
| Pi | nothing in the first line |

**Permissions.** The files of the current month in Codex, and all that were looked at in `agy`, can be read by every user of the machine (`rw-r--r--`), and so can the directories. Claude Code's directory is `rwx------`.

## What an MCP server learns of its caller

A stdio server wrote down what it was given: the environment, its parent, and `_meta` of each call.

| | `_meta` of the call | Environment |
|---|---|---|
| Claude Code | `claudecode/toolUseId` | `CLAUDE_CODE_SESSION_ID`, `CLAUDE_PROJECT_DIR`, and what Claude Code itself was given |
| Codex | `threadId`, `sessionId`, `x-codex-turn-metadata` with `turn_id` | filtered, so nothing of the kind |
| `agy` | `antigravity.google/conversation_id`, `root_conversation_id`, `artifacts_dir` | what `agy` was given, no ID |
| Pi | only `progressToken` | what Pi was given, and `PI_CODING_AGENT=true`, no ID |

- In all four the harness is the parent process of the server, and the work folder is the server's.
- Claude Code's tool call ID was already in the transcript when the call arrived. So it names the conversation, even if the environment is from an earlier one. Whether `CLAUDE_CODE_SESSION_ID` goes stale after `/clear` was not tried.

## How much text a hook may add in Claude Code

`onod` keeps to 10,000 characters for the assignment. Two hooks for `SessionStart` each gave a text of their own:

| Each hook | Reached the model |
|---|---|
| 9,900 characters | both, whole |
| 10,100 characters | of both only the beginning, with the path of a file that has the rest |

**The limit is for one hook, not for all together.** One run each. The other harnesses were not tried.

## How much there is

Counts of this Mac's files, without their text:

| | Files | Unpacked | Lines |
|---|--:|--:|--:|
| Codex | 5,175 | 20.3 GB | 4,408,533 |
| Claude Code, 986 of them subagents | 1,647 | 6.8 GB | 1,693,476 |
| `agy` | 1,336 | 0.6 GB | 158,872 |
| Pi | 5 | 1 MB | |

| | |
|---|---|
| Size and time of all 8,158 files | about 90 ms (Python, one thread, the machine under load), 195 ms the first time |
| zstd, level 3, in parts of 4 MiB, about 250 MB of each | Claude Code 9.6 times smaller, Codex 3.4, `agy` 4.5. **All of it would take about 7 GB** |
| Unpack a part of 4 MiB (Claude Code and Codex, 40 parts) | 1.4 ms (median) |
| Written on a day of the last week (seven days, by the lines' own time) | Claude Code 510 MB, Codex 570 MB, `agy` 80 MB on average. **With the ratios above about 0.24 GB a day compressed, or 90 GB a year** |
| Files written within the same 10 minutes, in that week | 8 (median), 40 (95%), **210 at most** |
| Files that launchd lets a program have open | 256, which the program can raise itself (`launchctl limit maxfiles`: 256, unlimited) |
| The redactor of `ono-harnesses`, one thread | 28 MB/s (393 MB). All of it would take about 17 minutes |

## Do agents look into past sessions today?

Main sessions of 14 days with at least one call to a tool, without those about `ono-sendai` or about transcripts. Counted is a call that names a transcript of another session.

| | Sessions | With such a call | Of these, no prompt had a word like "transcript", "history" or "previous session" |
|---|--:|--:|--:|
| Claude Code | 267 | 38 | 11 |
| Codex | 465 | 4 | 4 |
| `agy` | 877 | 5 | 0 |

**About 1 session in 100 did it unasked.** No agent had been told that it could. The words are common ones, so a few more may have done it by themselves. Whether it was of use was not looked at.

## What the redactor misses

`redact()` as it is, on made-up secrets:

| Text | Result |
|---|---|
| `password=correct-horse-battery-staple` | **kept**. A value has to have a digit |
| `PROD_PASS=correct-horse-battery-staple` | **kept**, for the same reason, and `pass` is no name that it knows |
| `password: Tr0ub4dor&3xyz` | `password: [REDACTED:named-secret]&3xyz`. **The end is left over** |
| `Cookie: session=8f3K…` | **kept** |
| `CLOUDFLARE_API_TOKEN=Abc9…`, `AWS_SECRET_ACCESS_KEY=wJal…` | taken out |
| the same Cloudflare token without its name | **kept**. It has no shape of its own |
| `cache key: build-a81bc81b-…` | taken out, though it is no secret |

It takes one text at a time. So a secret that is named in one text and stands alone in another is kept there.

## Not measured

- An interactive session, a turn with calls that run at the same time, and the last text of a turn. The earlier note found that one missing for up to 21 ms after the hook in 7 of 42.
- A machine that loses power. "Written" means that another process can read it.
- Whether a harness ever writes a file anew soon after its last line. None was seen to.
- Compression in Codex as it happens. What is said here is from the source and from the files that are there.

## Added later the same day: several files, folders, long results

Found by the review of the full readers, and counted again on the same Mac, a few files later. Counts and names of fields only.

**A Codex session can be in several files at once.** 5,218 files belong to 5,207 sessions: 9 of these have two or three files, all in `archived_sessions` at the same time. The name of a second file has the session's ID and then one of its own. Its first line has the same `id`, and the time of the rewind.

- Each line has an `ordinal`, except in the 64 oldest files. In these 20 files it grows by one with each line, without a gap.
- The first file begins with 0. Each later one begins at most 8 before the last number of the file ahead of it, or with 0 again (twice), and does not repeat the turns before that.

**Who the parent is.** Of 3,203 Codex files with a parent 926 name it in both places, 1,759 only in `parent_thread_id` and 518 only in `source.subagent.thread_spawn`. Of 73 subagents of `agy` 39 have the parent's message in the first line. In the other 34 it is the second, behind that of a `SessionStart` hook. So the 43 files above were not all.

**`agy` and folders.** No transcript has a folder, a branch or a workspace. `conversation_summaries.db`, in the same directory as `brain`, has `workspace_uris` for 1,372 of 1,373 conversations with a transcript: a JSON list with one `file:` URI, or two in about 130. The first is the `workspace` that `history.jsonl` has for each of 2,005 prompts. All 73 subagents have the same list as their parent. For 616 of all 1,381 rows the folder is gone, and for 410 of these a directory above it is still in a repository.

**Where Claude Code names a long result.** 5,235 results and events name 5,246 files. 11 of them name two: a script returned a long result of a call, and that was cut once more. 5,098 of the 5,114 text files in `tool-results` are named.

| | Names |
|---|--:|
| `toolUseResult.persistedOutputPath`, always on a line with a single result | 3,067 |
| Only in the text: `Output too large (…). Full output saved to: …`, on the line behind `<persisted-output>` | 277 |
| Only in the text: `<log>Part of this output was cut. The uncut text is saved to: …</log>`, as a line of its own | 1,652 |
| One of these two with `&lt;` for `<`, in what a script returned from other calls | 41 |
| Events of scripts, in an attachment of the type `poll_events` | 209 |

Lines of the type `api-request-blob` have copies of some of these and are not counted.
