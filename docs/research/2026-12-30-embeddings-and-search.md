# Qwen3-Embedding on a Mac, and search in SQLite

What the search of `recalld` costs: vectors by the 0.6B and the 8B model, keywords by FTS5, and whether vectors find more.

- Date: 2026-12-30, on one Mac (Apple M4 Max, 16 cores, 128 GB, Darwin 27.2.0)
- llama.cpp b13815 (Metal), SQLite 3.53.1
- For [RFD 0015](../rfds/RFD0015-recalld.md)

## In short

| | 0.6B, Q8_0 | 8B, Q4_K_M |
|---|---|---|
| Passages a second, of about 250 tokens, under high and under low load | 11 to 36 | 0.8 to 2.5 |
| The 402,000 passages of prompts and answers on this Mac | 3 to 10 hours | 2 to 6 days |
| **A day's new ones, about 33,000** | 15 to 50 minutes | **4 to 11 hours** |
| **The same without Codex's `guardian` sessions, about 7,500 a day** | 3 to 11 minutes | **1 to 3 hours** |
| With the calls to tools as well, about 88,000 a day | 40 minutes to 2.3 hours | 10 to 30 hours |
| Memory while it runs (RSS) | 1.3 GB | 5.4 GB |
| **Found among the first 5, of 19 questions, with keywords** | 16 | 16 |
| Keywords alone | 16 | |

**The 8B model can keep up with prompts and answers, and hardly with the calls.** And this small test does not show that either model finds more than keywords do. **A larger one has since replaced it:** [vectors against keywords](2026-12-30-vectors-against-keywords.md).

## The model

The official GGUF files, with their SHA-256 as Hugging Face states it, in `llama-server --embeddings --pooling last -ngl 99`. The texts were passages of real transcripts, at most 2,000 characters. They stayed on the machine.

| | File | Slots | Passages | Tokens/s | Passages/s | Footprint / RSS | One query: median / worst | A query during a batch |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 0.6B Q8_0 | 639 MB | 4 | 400 | 4,504 | 16.0 | 731 MB / 1.27 GB | 30 / 56 ms | 200 ms |
| the same, high load | | 4 | 600 | 2,950 | 10.6 | 730 MB / 1.27 GB | 19 / 59 ms | 216 ms |
| the same, high load | | 16 | 1,200 | 3,450 | 12.4 | 2,086 MB / 2.65 GB | 34 / 90 ms | 1,172 ms |
| 8B Q4_K_M | 4,677 MB | 4 | 24 | 403 | 1.3 | 895 MB / 5.38 GB | 93 / 128 ms | 3,560 ms |
| the same, high load | | 4 | 40 | 224 | 0.8 | 895 MB / 5.38 GB | 185 / 212 ms | 6,852 ms |
| 8B Q8_0, high load | 8,047 MB | 4 | 24 | 223 | 0.7 | 899 MB / 8.67 GB | 209 / 235 ms | 6,395 ms |

One passage at a time, on a Unix socket, at a load average of 9 to 25, with a query about every 2 seconds in between:

| | Passages | Tokens/s | Passages/s | A query meanwhile: median / worst |
|---|--:|--:|--:|--:|
| 0.6B Q8_0 | 300 | 8,475 | 36.1 | 22 / 31 ms |
| 8B Q4_K_M | 90 | 593 | 2.5 | **237 / 672 ms** |

**So batches gain nothing here.** They only make a query wait longer. How much of the higher rate comes from the lower load was not separated.

- The machine was never idle. "High load" is a load average of 40 to 150 from other builds, the other rows of the first table 25 to 50. The GPU was otherwise about 6% busy.
- In the comparison below, the 8B model took 295 s for 425 passages (1.4 a second) and the 0.6B model 26 s (16 a second). So the short runs are not far off.
- The footprint leaves out the weights, which are mapped from the file. RSS has them.
- The server was ready after 0.6 to 1.4 s, and after 10.7 s the first time.
- **A query waits for the batch that is running.** With four passages for the 8B model that is 3.5 s or more, with one 0.24 s.

## Does it find more?

425 passages: all texts by Claude Code of 250 to 2,000 characters in the main sessions about this repository. 19 questions in other words than the text, each with the passages that answer it named beforehand. The query had an instruction, as the model's authors advise. Ranks were joined by reciprocal rank fusion (k = 60).

| | First | Among 5 | Among 10 | Mean reciprocal rank |
|---|--:|--:|--:|--:|
| Keywords (FTS5, `porter`, words joined by OR, stop words left out) | 11 | 16 | 16 | 0.68 |
| 0.6B | 9 | 10 | 14 | 0.54 |
| 0.6B with keywords | 10 | 16 | 16 | 0.64 |
| 8B Q4, 1,024 of 4,096 dimensions | 9 | 13 | 16 | 0.59 |
| 8B Q4, 1,024 dimensions, with keywords | 12 | 16 | 17 | 0.72 |
| 8B Q4, all 4,096 dimensions | 9 | 14 | 16 | 0.60 |
| 8B Q4, 4,096 dimensions, with keywords | 12 | 15 | 17 | 0.72 |

- **The differences are one or two questions, which is no evidence of a better model.** That the 0.6B model alone finds less among the first 5 (10 against 16) is the largest one.
- **It favours keywords.** Whoever wrote the questions had seen the passages, and 425 is a small haystack.
- A quarter of the dimensions did about as well as all.
- The larger set, with questions that agents and people really asked, is in [vectors against keywords](2026-12-30-vectors-against-keywords.md).

## Keywords, and comparing vectors

| | |
|---|---|
| Index 224,829 passages, 194 MB of text, in an FTS5 table without content | 30 s, 73 MB |
| Six queries on it | 0.2 to 35 ms, and 276 ms for one that joins common words by OR |
| Add 400 passages | 26 ms |
| Compare one vector with 400,000 of 1,024 dimensions, in Rust, one thread | `f32` 24 ms, `i8` 5 ms |
| The same, four threads | `f32` 8 ms, `i8` 2 ms |

**So no vector index is needed.** 400,000 vectors take 1.6 GB as `f32` and 0.4 GB as `i8`. The vectors were random and already in memory. With real vectors of 300 (0.6B) and 90 passages (8B), `i8` had 99.5% and 99.2% of the same ten nearest neighbours as `f32`, and the same nearest one in all 120 cases.

## Is a deleted passage gone from the file?

A word and a blob were deleted from a database in WAL mode, and then its files were searched for their bytes.

| | Right after the delete | After `wal_checkpoint(TRUNCATE)` |
|---|---|---|
| FTS5 without content, `secure_delete` off | in the WAL | **still in the database** |
| FTS5 without content, `secure_delete` on | in the WAL | gone |
| the same, with FTS5's own `secure-delete` | in the WAL | gone |
| FTS5 with content, both on | in the WAL and the database | gone |

So `secure_delete` has to be on from the start, and forgetting is done only after the checkpoint.

## How many passages there are

Passages of at most 2,000 characters, without exact repeats. Of calls and results only the first 8,000 characters are counted. In Codex that is 97% of the text of calls, but **only 54% of that of results**. 256 KiB hold 90%. Only 4% of the results are longer than 8,000 characters.

| | Prompts | Answers | Calls | Results | Reasoning |
|---|--:|--:|--:|--:|--:|
| Codex | 212,108 | 131,894 | 527,097 | 1,109,633 | |
| Claude Code | 20,282 | 19,311 | 269,578 | 187,216 | 21,977 |
| `agy` | 8,483 | 9,593 | 97,034 | 211,549 | |

- Written in the last 7 days: 232,000 prompts and answers, and 381,000 calls.
- **Text to index from these 7 days**, with 128 KiB from each end of calls and results: Claude Code 0.60 GB, Codex 0.89 GB, of which `guardian` 0.40 GB. So about 0.21 GB a day. At the speed and size of the table above, a year is an index of about 30 GB that takes a bit more than 3 hours. This is reckoned, and `agy` is not in it.
- **Most of it is Codex's `guardian`**, a second model that checks what an agent may do. Each check is a session of its own, marked in the first line of its file (`source: {"subagent": {"other": "guardian"}}`). Its prompts hold parts of the conversation that it checks.

| Codex sessions, by who began them | Files | Prompts and answers | Of these in the last 7 days |
|---|--:|--:|--:|
| `guardian` | 1,734 | 225,775 | **179,500** |
| A person, in the terminal or the editor | 1,675 | 101,396 | 16,831 |
| Another agent of Codex (`thread_spawn`) | 1,444 | 15,433 | 272 |
| `exec`, `review`, or not named | 323 | 1,483 | 0 |

So without `guardian` there are 176,000 prompts and answers in all, and 52,500 of the last week.
- **A harness's own texts are not in the table.** Codex has 527,065 more passages of system and developer text. It also writes most answers twice.

## Not measured

- One passage at a time with the 8B model on a busy machine. Four at once took 6.9 s there, so one takes more than a second.
- FTS5 with tens of gigabytes.
- MLX, and other programs that run the model.
- The machine at rest, on battery, or for hours at a time.
- Whether 8B Q8_0 finds more than Q4_K_M.
- Questions in other languages than English, and questions about calls and results.
