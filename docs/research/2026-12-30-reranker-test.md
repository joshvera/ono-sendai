# Does a local reranker help `recalld`? A measurement

The test planned in [vectors or a reranker](2026-12-30-vectors-or-a-reranker.md), steps 1 to 4. It changes no product code.

## In short

- **Verdict: fail. Not worth building as specified.** A search with `bge-reranker-v2-m3` on the agent's sentence (R1) takes **3.3 s in the median** (95th percentile 6.3 s), against a limit of 500 ms. All 100 timed searches were over 500 ms, and 95 were over 2 s.
- **The accuracy parts of the rule are met.** On the 340 English questions R1 finds the answer in the first 8 for 215, and K for 170: **+13.2 per 100** (97.5% interval +7.6 to +18.8).
- **A later decision, at about 2 s, made after the results were known:** `gte-reranker-modernbert-base` clears the gain bar (+15.6, +10.0 to +21.2) with a median of 1.7 s. The frozen rule does not name this model. See below.

## A later decision: about 2 s

Chosen by the user on 2026-12-30, **after the results were known**. It does not change the frozen rule or its verdict. The reason: the caller of a search is an agent, and each of its steps takes seconds.

**`gte`, all 50 sorted, clears the gain bar within 2 s:** 223 of 340 in the first 8, +15.6 per 100 (97.5% interval +10.0 to +21.2), median 1.7 s, 95th percentile 2.6 s.

- **The margin is thin.** 29 of the 100 searches took over 2 s. Its median in three runs on this Mac was 2.2 s (median load 157), 0.8 s (load 9) and 1.7 s (load 20), and why the last two differ so much is not known.
- **The model was picked after the results.** Departure 1 says that a good result of `gte` only justifies a new test. That still holds.
- **`bge` with all 50 sorted does not fit:** 3.3 s.

Sorting fewer hits, all exploratory. A choice of any of these needs a fresh run.

| Sorted | Median / 95th percentile | First 8, per 100 against K |
|---|--:|--:|
| `bge`, first 20 | 1.9 s / 2.5 s | +7.6 (+3.5 to +11.8) |
| `bge`, first 10 | 0.7 s / 1.2 s | +2.6 (+0.6 to +5.0) |
| `gte`, first 20 | 0.8 s / 1.2 s | +7.9 (+3.5 to +12.4) |
| `gte`, first 10 | 0.4 s / 0.7 s | +2.4 (+0.3 to +4.7) |

These times are from the two runs that count, 19:49 (`bge`) and 20:01 (`gte`), each after the 100 searches with all 50 sorted. The load after each was between 17 and 54, and the thermal level reached 2. They vary much: in the `gte` runs that do not count, the first 10 took 0.7 s / 1.6 s and 0.7 s / 4.8 s, and the first 20 took 1.2 s / 1.8 s and 1.2 s / 3.2 s.

## Frozen before the first run

Written and committed before anything was indexed or searched. Nothing in this section was changed afterwards. Departures are listed below it.

**Data.** [huggingface/recall-eval](https://huggingface.co/datasets/huggingface/recall-eval) at revision `e47b98d531af993bfc3fc290000dd8c80851b44f`. Its sets about coding agents: `funes-memory` (240 questions) and `thomasmustier-pi-sessions` (100), in English, and `swe-chat` in Chinese (100) and Portuguese (36). The sessions that a set's list names in other datasets are read at the revisions the list gives.

**Pass rule.** Worth building if R1 or R2, with `bge-reranker-v2-m3`,

1. finds at least 5 more per 100 in the first 8 than K, on the 340 English questions,
2. its 97.5% interval (paired bootstrap over the questions) lies above 0,
3. and a search of that same arm takes at most 500 ms in the median with the machine in use.

A search is the four queries, their fusion, and the model's scoring of the arm, with the model warm. The other two models are shown beside it and do not decide.

**What the plan left open, decided now**

- **Messages.** Reasoning, text, each call to a tool, and each result are parts of their own. Of a call or a result, the first and the last 128 KiB. System messages are left out, as the RFD's default search leaves them out. A gold message among them counts as not found.
- **Passages.** Each part is cut into pieces of at most 2,000 characters: at the last line break after character 1,000, else at the last space after it, else at 2,000. No overlap. Each passage is a hit of its own, and counts for its message.
- **Index.** One for each set, FTS5 with `porter unicode61`, ranked by `bm25`.
- **A wording, as in section 6 of the RFD.** What stands in quotation marks is one phrase. The other words are quoted one by one, stop words are left out, and all are joined by OR. So `AND`, `OR`, `NOT`, parentheses and `*` of a wording have no effect. The stop words are Lucene's 33 English ones.
- **Joining.** The best 50 of each wording, reciprocal rank fusion with k = 60. Ties go to the newer passage: later session, then later message, then later piece.
- **Reranker input.** The passage, cut by the model's tokenizer so that query and passage make at most 512 tokens, as in the benchmark. R1 reads the agent's sentence. R2 reads each wording without its operators, parentheses, quotation marks and `*`, and takes the best score. Q reads the original question. Equal scores keep K's order.
- **Second view.** At most two hits of one session, applied to each order before the first 8 and 5 are taken.
- **Also shown, outside the rule.** K with each wording run as the FTS5 query it is, as the first test ran them.
- **Intervals** are 97.5% for every arm, from 100,000 resamples.

## Wordings

Written once by nine Claude Sonnet 5.6 agents, each given only a file of questions under neutral ids, and frozen before any search with them. 476 questions, 4 wordings and one sentence each. SHA-256 of the joined file: `982edd07e44d3e252d9a7f3f39aa9837d62441d43f73ac2dac8608ec55f3dabb`.

## Departures

**1. Narrowed for latency, on 2026-12-30, before any accuracy result was seen.** The scoring run showed that `bge-reranker-v2-m3` sorts about 12 passages a second on this Mac, far from what 500 ms needs. When this was decided, no reranked order had been scored against the answers, and K with the wordings had not been either.

- **Dropped:** `Qwen3-Reranker-0.6B`, R2, Q, and the Chinese and Portuguese sets.
- **`bge`:** R1 on the 340 English questions. The 16 questions already scored with all arms are not analysed by themselves.
- **`gte-reranker-modernbert-base`:** R1 is timed. Its 340 questions are scored only if its median is at most 500 ms.
- **Times:** R1 only, on the same 100 questions, with the load and the use of the GPU beside each. The first timing run also timed R2. It was to be stopped, but had just finished, so its numbers are below.
- **Added, exploratory:** R1 with only the first 10 or 20 hits of K sorted, from the same scores.

**The pass rule is unchanged.** If `bge`'s R1 takes more than 500 ms in the median in ordinary use, the verdict is "not worth building as specified", whatever the accuracy. R2 cannot pass if R1 fails on time, since it scores four times as many passages. `gte` cannot pass this test, since the rule names `bge`. A good result of it only justifies a new test.

**2. Times count only at thermal level 0, added on 2026-12-30.** macOS's thermal pressure level (`notifyutil -g com.apple.system.thermalpressurelevel`) had been 1 or 2 since about 12:32 local time, which parks most performance cores and slows the GPU. So the first timing, started at 13:31, and the rate of 12 passages a second in departure 1 were taken throttled, and neither decides the 500 ms rule. A timing counts only if the level is 0 before, during and after it, and the median load is under 30. The level is recorded with every run. If level 0 does not come, no verdict on time is given. The accuracy scores do not depend on it.

**3. Sessions from other datasets.** The `pi` sessions of `thomasmustier-pi-sessions` and those of `pi-web` are not in `recall-eval` itself. They were read, at the listed revisions, from the 17 public datasets that its session lists name.

**4. The thermal condition dropped, on 2026-12-30, after the throttled times were seen.** Three runs had started at level 0 and none stayed there. The user's word was to forget the thermal rules and run it. The level and the load are still recorded. This undoes the thermal part of departure 2, not the 500 ms. Of the runs that count, `bge`'s started at 19:49 at level 0 and load 13, and `gte`'s at 20:01 at level 1 and load 17. The level was 1 or 2 for most of both.

**5. `gte` scored although its time is over 500 ms**, for the later decision above. Departure 1 had ruled it out.

**6. `gte` was scored on a CPU**, in float32, on a rented 8-vCPU x86 Linux machine without a GPU, to take the work off the Mac. Only the public passages, the questions, the wordings and `bge`'s scores went there, and it was deleted afterwards. First, `bge` on 20 random questions was compared with its scores from the Mac (MPS, float16): median rank correlation 0.99998, lowest 0.9995, on average 7.95 of the same top 8 and 5 of the same top 5, and for all 20 the same answer to whether it is found in the first 8 and 5. The largest difference of a score was 0.0018. `gte` itself was not compared, having no scores from the Mac. The analysis there gave the Mac's earlier figures again, all of them equal.

## The setup check

With each original question as one search, K found the answer in the first 8 for 101 of 240 (`funes-memory`) and 48 of 100 (`pi`). The published BM25 has 112 and 58. The benchmark's own method (whole messages, all words) gives exactly 112 and 58 on the same loaded data, so the data and the answers are read right. The loss comes with the RFD's passages (with system messages left out, not measured apart). Porter and stop words changed little. All questions have their answers in the index.

Chinese, seen in the same check before those sets were dropped: 19 of 100, against 67 for the benchmark, which splits Chinese into pairs of characters. `porter unicode61`, as in the RFD, takes a run of Han characters for one word. Portuguese: 28 of 36, as published.

## Accuracy

The 340 English questions, no session limit. Intervals are 97.5%, per 100 questions, against K. p is from an exact McNemar test.

| | First 8 | Gained / lost | Per 100 | p | First 5 | Gained / lost | Per 100 | p |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| K | 170 | | | | 139 | | | |
| **R1, `bge`** | **215** | 60 / 15 | **+13.2 (+7.6 to +18.8)** | < 0.001 | **197** | 80 / 22 | **+17.1 (+10.9 to +23.5)** | < 0.001 |
| R1, first 10 sorted (exploratory) | 179 | 10 / 1 | +2.6 (+0.6 to +5.0) | 0.012 | 169 | 39 / 9 | +8.8 (+4.4 to +13.2) | < 0.001 |
| R1, first 20 sorted (exploratory) | 196 | 34 / 8 | +7.6 (+3.5 to +11.8) | < 0.001 | 182 | 57 / 14 | +12.6 (+7.4 to +17.9) | < 0.001 |
| R1, `gte` | 223 | 67 / 14 | +15.6 (+10.0 to +21.2) | < 0.001 | 204 | 82 / 17 | +19.1 (+12.9 to +25.3) | < 0.001 |
| `gte`, first 10 sorted (exploratory) | 178 | 10 / 2 | +2.4 (+0.3 to +4.7) | 0.039 | 169 | 38 / 8 | +8.8 (+4.4 to +13.2) | < 0.001 |
| `gte`, first 20 sorted (exploratory) | 197 | 38 / 11 | +7.9 (+3.5 to +12.4) | < 0.001 | 187 | 59 / 11 | +14.1 (+8.8 to +19.4) | < 0.001 |
| K, wordings run as FTS5 (outside the rule) | 189 | 41 / 22 | +5.6 (+0.3 to +10.9) | 0.023 | 169 | 49 / 19 | +8.8 (+3.5 to +14.1) | < 0.001 |

- **K's first 50 hold an answer for 255 of 340** (75 per 100): 180 of 240 and 75 of 100. That is the most a reranker could reach.
- **By set, first 8:** `funes-memory` 123 to 148 (+10.4, +3.8 to +17.1), `pi` 47 to 67 (+20.0, +11.0 to +30.0). With `gte`: 123 to 158 (+14.6, +7.9 to +21.2) and 47 to 65 (+18.0, +8.0 to +28.0).
- **`bge` and `gte` were not tested against each other.** Their figures against K do not show that either is better.
- **The wordings as FTS5 queries did better than as section 6 of the RFD took them at the time of the test** (as words, joined by OR), 189 against 170. So part of what R1 gains may also be had without a model, by keeping `AND` and phrases. The writers were asked for FTS5 queries, which real calls need not be. R1 over those candidates was not run.
- **44.5% of R1's pairs were over 512 tokens** and had the end of the passage cut off. A longer limit was not tried.

**Second view, at most two hits of one session:**

| | First 8 | Per 100 against K | First 5 | Per 100 against K |
|---|--:|--:|--:|--:|
| K | 121 | | 114 | |
| R1, `bge` | 184 | +18.5 (+12.1 to +25.0) | 175 | +17.9 (+11.2 to +24.7) |
| R1, `gte` | 179 | +17.1 (+10.9 to +23.5) | 174 | +17.6 (+11.2 to +24.1) |

**This limit costs K much:** 170 falls to 121. For 51 of the 170 questions with an answer in K's first 8, the limit drops every passage that answers, because two others of the session stand before it. The 50 candidates come from 16 sessions on average. Section 6 of the RFD had this limit at the time of the test. What came of it is in the next section.

## Afterwards: other limits, without a model

Counted after the results were known, on the same 340 questions and the same index, to choose what section 6 of the RFD does now. Exploratory: the questions that suggested the change also measure it. How many have in the first 8 a passage that answers, or at least any passage of a session that has one:

| Wordings | Most hits of a session | The answer | Its session |
|---|--:|--:|--:|
| As words, joined by OR | 2 | 121 | 313 |
| | no limit | 170 | 306 |
| As FTS5 queries, else as words | 2 | 143 | 311 |
| | 3 | 163 | 308 |
| | 4 | 173 | 306 |
| | 5 | 177 | 305 |
| | no limit | 185 | 305 |

"Else as words" means that a wording with a syntax error, or one that finds nothing, is run as words. Of the 1,360 wordings, 131 found nothing and none had a syntax error. 1,100 had an operator, a parenthesis, a quotation mark or a `*`. Without the second run the FTS5 queries have 189, as in the table under "Accuracy".

## Time

A search is the four queries, their fusion, reading the passages, and the sorting of 50. Apple M4 Max (16 cores), 128 GB, PyTorch 2.16.0 on its GPU (MPS), sentence-transformers 6.3.0, float16, batches of 32. Median / 95th percentile, 100 questions, model warm.

**The last two runs, in bold, are the ones that count** (departure 4). The earlier ones do not.

| | When | Load (1 minute) | Thermal level | Whole search | Queries alone | Sorting 50 |
|---|---|---|---|--:|--:|--:|
| `bge` | 13:31 to 14:21 | 198 at the start, 353 at the end | not recorded, 1 or 2 by departure 2 | 6.3 s / 9.7 s | 1.8 s / 4.9 s | 4.6 s / 5.7 s |
| `gte` | 14:50 to 14:56 | 103 to 176 | 1 (30 searches), 2 (70) | 2.2 s / 3.8 s | 0.9 s / 2.7 s | 1.3 s / 2.0 s |
| `bge` | 15:38 to 15:46 | median 196 | 0 (1), 1 (40), 2 (59) | 3.8 s / 5.4 s | 0.6 s / 2.7 s | 3.1 s / 4.0 s |
| `bge` | 16:00 to 16:07 | median 135 | 1 (44), 2 (56) | 3.6 s / 5.9 s | 0.3 s / 1.4 s | 3.2 s / 5.4 s |
| `gte` | 16:17 to 16:19 | median 9 | 0 (44), 1 (13), 2 (43) | 0.79 s / 1.21 s | 0.10 s / 0.37 s | 0.66 s / 0.99 s |
| **`bge`** | **19:49 to 19:57** | **median 56** | **0 (11), 1 (45), 2 (44)** | **3.3 s / 6.3 s** | **0.21 s / 0.79 s** | **3.0 s / 6.2 s** |
| **`gte`** | **20:01 to 20:05** | **median 20** | **1 (18), 2 (82)** | **1.7 s / 2.6 s** | **0.18 s / 0.72 s** | **1.5 s / 2.3 s** |

- **Other use of the GPU:** before the first `bge` run, 0 to 15%. During the first `gte` run, `WindowServer` had 7.9% and the rest was the test. In the 10 seconds before the 19:49 run the GPU was 95 to 97% busy with something that was not identified. No other process had a measurable share during the 100 searches of either run that counts (one that ended during a run would not be seen).
- **R2** in the first `bge` run, before it was dropped: 21.0 s / 25.7 s.
- **Loading, with the files in the cache:** `bge` 7.3 s after 18.7 s of imports, `gte` 1.4 s after 4.4 s.
- **Memory:** peak footprint of the process 4.2 GB with `bge`, 2.0 GB with `gte`. Loading from a cold disk was not measured.
- **There was no idle time.** Other agents used the machine throughout.

## Not answered

- **Whether `search` needs a field for a full sentence.** R2 and Q were dropped before they were scored in full.
- **Chinese and Portuguese** with a reranker.
- **Our own sessions** (step 5 of the plan). Not run.
- **A configuration for the 2 s limit.** None was tested as one chosen in advance.

## How it was run

- **Wordings:** nine writers, by set, in batches of 36 to 60 questions. To the prompt of the first test were added the file to write the answers to, and that each question was to be thought about, not derived by a program. That they read only their questions rests on the instruction. Each made 3 to 5 tool calls.
- **Models:** `BAAI/bge-reranker-v2-m3` at `953dc6f`, `Alibaba-NLP/gte-reranker-modernbert-base` at `f7481e6`, both from the Hub without code of their own.
- **Scripts, data and raw results** are kept outside the repository.
