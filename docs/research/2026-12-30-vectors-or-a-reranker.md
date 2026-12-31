# Vectors or a reranker, when an agent writes the queries

What published work says about adding vectors to keyword search, and about sorting the keyword hits again with a small model instead. With a plan for a test of the second.

- Date: 2026-12-30
- For [RFD 0015](../rfds/RFD0015-recalld.md), section 14 and idea 14. It goes on from [our own blind test](2026-12-30-vectors-against-keywords.md)

## In short

- **Vectors add little to keywords when an agent writes the queries**, mostly 0 to 4 per 100 in what was found. One older setup with smaller models had +6.4.
- **A reranker adds more.** On questions about real sessions of coding agents it found 11.1 more per 100 than BM25 alone. With the reranker in place, vectors added 0.6, which is within the noise.
- **Nobody has measured our exact case:** queries by an agent, transcripts of coding agents, and all of keywords, vectors and a reranker.
- **So the larger test of vectors stays off**, and a reranker is the next thing to test. The plan is below, and [what came of it](2026-12-30-reranker-test.md) is in its own note.

## The closest benchmark: recall-eval

[recall-eval](https://huggingface.co/datasets/huggingface/recall-eval) has questions about past sessions, each with the messages that answer it. 476 of its 676 questions are about sessions of coding agents (Claude Code, Codex, pi and others). The other 200 are about chats on programming, and are left out here. Its keyword search is BM25 in SQLite, as ours is. The questions are fixed, and share no four words in a row with the answer.

Found in the first 8 hits, counted again from the published hits ([BM25 and reranker](https://huggingface.co/datasets/huggingface/recall-eval/discussions/4), [vectors](https://huggingface.co/datasets/huggingface/recall-eval/discussions/6)):

| | Found, of 476 |
|---|--:|
| BM25 | 265 |
| BM25 with Qwen3-Embedding 0.6B | 273 |
| **BM25, first 30 sorted again by bge-reranker-v2-m3** | **318** |
| BM25 with Qwen3-Embedding 0.6B, first 30 sorted again | 321 |

| Difference per 100 questions (95% interval, bootstrap) | All 476 | The 340 in English |
|---|--:|--:|
| Vectors added to BM25 | +1.7 (-1.9 to +5.3) | +1.8 (-2.6 to +6.2) |
| **Reranker added to BM25** | **+11.1 (+7.6 to +14.7)** | **+12.9 (+8.5 to +17.4)** |
| Vectors added to BM25 with the reranker | +0.6 (-2.3 to +3.6) | -1.2 (-4.4 to +2.1) |

- **What the reranker cannot repair:** the answer has to be in BM25's first 30. It was for 346 of the 476 questions (73 per 100).
- **The gain may be smaller for us.** One fixed question is a weak query. Four wordings by an agent find more by themselves, so there is less left to win.

## Where an agent writes the queries

| Source | Searched | Keywords | With vectors |
|---|---|--:|--:|
| [UKP Lab](https://github.com/UKPLab/RecursiveDenseRetrieval/tree/main/browsecomp_plus) | web pages, 830 questions | 84.7 | 88.2 (p = 0.003) |
| [Agent Zero Memory](https://arxiv.org/html/2608.29606), section 5.4 | memory of chats, 500 questions | 93.4 | 95.2 |
| [ReFind](https://arxiv.org/html/2608.12888), table 4 | chats, two small sets | 93.2 and 89.3 | 91.3 and 86.7 |
| [LogicalRAG](https://arxiv.org/html/2605.27123), table 1 | Wikipedia, small and large corpus | 78.4 and 71.7 | 80.7 and 71.6 |
| [Budget-Constrained Agentic Search](https://arxiv.org/html/2603.08877) | Wikipedia, 467 questions, six models | not given as one number | +6.4 on average, +9.3 with a reranker too |

- All numbers are answers judged right, per 100. They cannot be compared between rows.
- UKP Lab gave the agent two tools instead of one joined list. LogicalRAG's keywords also have logical operators. Agent Zero Memory, ReFind and LogicalRAG are tests by the authors of the system.
- **A reranker without vectors, with an agent's queries:** [Revisiting Text Ranking in Deep Research](https://arxiv.org/html/2602.21456), table 9, has 57.2 with BM25 and 68.9 when monoT5-3B sorts the first 50 again (web pages, 830 questions).
- **Other hits for code:** in [Embeddings vs. Grep](https://arxiv.org/html/2611.20455), table 3, vectors help more (nDCG@10 from 0.507 to 0.609). There the query is the text of an issue, not one that an agent wrote for the search.

This fits our own test: +4.8 (-6.0 to +15.5) with a hosted 8B model, and -8.6 with the local 0.6B.

## Plan: does a local reranker help `recalld`?

**Steps 1 to 4 were run on 2026-12-30, narrowed on the way: see [the measurement](2026-12-30-reranker-test.md).** The plan below is as it was before.

**Question.** If an agent sends up to four wordings, does sorting the joined hits again with a small local model bring more answers into the first 8, fast enough for a search?

**Data.** The four sets of recall-eval about coding agents. They are public, and the answers are marked, so no judges are needed and no transcript of ours is sent anywhere. The main result is the 340 questions in English. The 136 in Chinese and Portuguese are shown apart, since `porter` is made for English.

**Queries.** Agents (Claude Sonnet) that see only the question write four wordings for each, with the prompt of our first test, and one sentence that says what is looked for. All are written once and then frozen.

**Arms**

| | Candidates | Order |
|---|---|---|
| K | four wordings, FTS5 with `porter`, 50 each, joined by reciprocal rank fusion (k = 60), as in section 6 of the RFD | as joined |
| R1 | the first 50 of K | reranker, against the agent's sentence |
| R2 | the first 50 of K | reranker, against each wording, best score counts |
| Q | the first 50 of K | reranker, against the original question. Only a ceiling: the tool never sees the question |

R1 and R2 are the point where the benchmark does not answer us. `search` gets wordings and not the question, and a reranker is made for sentences. If only R1 helps, `search` needs one more field.

**Models.** bge-reranker-v2-m3 (568 million parameters) decides. Qwen3-Reranker-0.6B (596 million) and gte-reranker-modernbert-base (150 million) are run beside it, the last to see what a faster one costs. All three have the Apache 2.0 license.

**Measured**

1. Found in the first 8 (main number) and in the first 5, R1 and R2 against K, by question: gained, lost, exact McNemar, 95% interval from a bootstrap.
2. How often K's first 50 hold an answer. That is the most a reranker can reach.
3. Time to sort 50 passages again: median and 95th percentile, with the model warm, on an idle machine and beside the usual agents. Also the time to load the model, and its memory.

**Proposed rule.** Worth building if R1 or R2 finds at least 5 more per 100 in the first 8, the interval lies above 0, and a search takes at most 500 ms in the median with the machine in use. With two arms tried, each gets a 97.5% interval.

**What it can tell.** If the pairs differ as often as in recall-eval (about 19 per 100 questions), 340 questions give an interval of about ±4 to ±5. That is enough to see a gain like the published one, and not enough to tell 3 from 0.

**Steps**

1. Freeze this plan and the version of the data set.
2. Build the index from its messages, cut into passages as in the RFD. A hit on a passage counts for its message. Check K against the published BM25 with the original question: 112 of 240 and 58 of 100 in the English sets, about the same if the setup is right.
3. Write and freeze the wordings.
4. Run the arms, then the times. The RFD's limit of two hits for each session is left off in the main result, as in the benchmark, and shown as a second view.
5. Only if the rule is met: repeat with questions from our own sessions, on this machine, before anything is built.

**What could make it wrong.** The questions avoid the words of the answer, which is hard on keywords and may flatter a reranker. The sessions are of other people, though of the same kind of work. A gain in hits is not yet a gain for the agent that searches.

## How this was looked up

An agent searched for studies with both arms and wrote a report. The numbers here were then read again in the sources, except that LogicalRAG's are rounded from its table. The intervals for recall-eval were computed again from its published hits. Left out are studies from the report whose numbers were not checked again. A search like this can miss work, and most of the papers are preprints.
