# Do vectors find what keywords miss?

A blind test on real transcripts: 221 questions that people and agents really asked, 20,003 passages, keywords against two embedding models.

- Date: 2026-12-30, on one Mac (Apple M4 Max, 128 GB)
- For [RFD 0015](../rfds/RFD0015-recalld.md), ideas 2 and 14. It replaces the test with 19 questions in [embeddings and search](2026-12-30-embeddings-and-search.md)

## In short

**No, by the rule that was fixed before the test:** vectors are worth it if keywords and vectors together answer at least 10 more questions per 100 in the top 5 than keywords alone.

| Keywords and vectors together, against keywords alone, in the top 5 | Difference per 100 answerable questions | 95% interval | Rule |
|---|--:|--:|---|
| Qwen3-Embedding 0.6B, local, all passages | **-8.6** | -16.5 to -0.7 | not met |
| the same, passages of `ono-sendai` only | **-13.1** | -21.4 to -4.8 | not met |
| Nemotron 3 Embed 8B, hosted, passages of `ono-sendai` only | **+4.8** | -6.0 to +15.5 | not met, but +10 is not ruled out |

- **The small local model makes the results worse.** This is well supported.
- **The large hosted model may help a little.** 84 questions are too few to tell +5 from 0 or from +10.
- **How the keywords are chosen matters more.** Four queries written by an agent answer 20 to 23 more questions per 100 than the words of the question itself.

## Results

"Found" means that a passage in the top 5 or 10 answers the question by itself. A question is answerable if any arm's results had such a passage.

**Test A: all 20,003 passages, 221 questions, 139 answerable**

| | Top 5 | per 100 | Top 10 | per 100 |
|---|--:|--:|--:|--:|
| Keywords, four queries joined | **107** | **77.0** | 119 | 85.6 |
| Keywords, the question's own words | 75 | 54.0 | at least 92 | 66.2 |
| 0.6B alone | 65 | 46.8 | 72 | 51.8 |
| 0.6B with keywords | 95 | 68.3 | 114 | 82.0 |

**Test B: the 7,108 passages of `ono-sendai`, its 126 questions, 84 answerable**

| | Top 5 | per 100 | Top 10 | per 100 |
|---|--:|--:|--:|--:|
| Keywords, four queries joined | **58** | **69.0** | 68 | 81.0 |
| Keywords, the question's own words | 41 | 48.8 | at least 50 | 59.5 |
| 0.6B alone | 29 | 34.5 | 34 | 40.5 |
| 0.6B with keywords | 47 | 56.0 | 60 | 71.4 |
| Nemotron alone | 48 | 57.1 | 51 | 60.7 |
| **Nemotron with keywords** | **62** | **73.8** | 71 | 84.5 |

**The same questions, compared one by one, against the four keyword queries**

| | Top 5: gained / lost | p (McNemar, exact) | Top 10: gained / lost | per 100 (95% interval) |
|---|--:|--:|--:|--:|
| A: 0.6B alone | 11 / 53 | < 0.001 | 9 / 56 | -33.8 (-43.9 to -23.7) |
| A: 0.6B with keywords | 11 / 23 | 0.058 | 8 / 13 | -3.6 (-10.1 to +2.9) |
| B: 0.6B with keywords | 2 / 13 | 0.007 | 3 / 11 | -9.5 (-17.9 to -1.2) |
| B: Nemotron alone | 10 / 20 | 0.099 | 8 / 25 | -20.2 (-33.3 to -8.3) |
| B: Nemotron with keywords | 14 / 10 | 0.54 | 11 / 8 | +3.6 (-6.0 to +13.1) |

Per 100 of all questions, answerable or not, the differences in the top 5 are -5.4 (A, 0.6B), -8.7 (B, 0.6B) and +3.2 (B, Nemotron).

**Questions that only vectors answered**, and no keyword search in any form:

| | Top 5 | Top 10 |
|---|--:|--:|
| 0.6B, of 139 | 3 | 3 |
| Nemotron, of 84 | 4 | 5 |

The other way round, the four queries answered 56 in the top 10 that 0.6B did not, and 25 that Nemotron did not.

- **Read one after the other**, the top 5 of each of the four queries hold an answer for at least 125 of 139 (90 per 100) in A and 67 of 84 (80 per 100) in B. That is up to 20 passages to read instead of 5.
- **By project:** for the 55 answerable questions of the other projects, 0.6B with keywords was at +5.5 (-7.3 to +18.2). The loss in A comes from `ono-sendai`.
- **By who asked:** Nemotron with keywords gained about the same for people (+4.7) and agents (+4.9).

## Time and money

| | |
|---|---|
| 0.6B (Q8_0), 20,003 passages, one-minute load average of 127 to 340, low priority | 26 minutes: 13.0 passages and 2,592 tokens a second |
| Nemotron, 7,108 passages written and embedded | 33 s |
| Nemotron, one query, with the network | 336 ms median, 952 ms worst |
| Cost of the hosted run | about $0.13, of which $0.07 for 1.33 million tokens |

## Method

The plan was written before any search was run. Each later change is named here.

1. **Passages.** Prompts and answers, redacted, at most 2,000 characters, exact repeats once: 7,108 from `ono-sendai` and 12,895 from three other projects of the user, 971 sessions in all. No Codex `guardian` sessions, and none that worked on `recalld`.
2. **Questions.** Sentences about earlier work, word for word as they were asked, that can be understood alone. 118 by people, 103 by agents. They were chosen from their text only, before any search.
3. **As if asked again today.** Left out are passages from the question's own message, later ones from its own session, and those that repeat it word for word. The first plan allowed only passages older than the question, which would have left few answers. This was changed before any search.
4. **Keywords.** Agents (Claude Sonnet) that saw only the questions wrote four queries for each. FTS5 with `porter`, `bm25`, joined by reciprocal rank fusion (k = 60).
5. **Vectors.** The question as asked, 1,024 dimensions. 0.6B ran in `llama-server` and was compared with one byte for each dimension, as in the design. Nemotron ran at Turbopuffer, exact search, `f32`.
6. **Together.** Reciprocal rank fusion (k = 60) of the joined keywords and the vectors, 50 of each.
7. **Judging.** The top 10 of all arms for a question, and the top 5 of its own words, were put together in random order: 6,694 pairs. 19 judges (Claude Sonnet) graded them without seeing arm or rank. 2 is an answer, 1 the same matter, 0 anything else.
8. **Second judging.** 44 questions with 1,327 pairs were graded again by other judges. They agreed on "answers or not" in 98.6% (kappa 0.88). With their grades instead, the three differences are -7.8, -11.8 and +5.9.
9. **Intervals** are from a bootstrap over the questions.

The 8B model was not run locally: it is too slow on this machine for this many passages. The user approved the hosted run for the redacted passages and questions of `ono-sendai` only. The namespace was deleted afterwards, and a request for it then gave 404.

## Checked after the results

- **The vectors are right.** 80 passages embedded again gave the same vectors. The end token that the model needs is there.
- **One byte is enough.** Among 20,003 passages, one byte and `f32` had 99.5% of the same top 10.
- **The instruction for 0.6B was not its best.** The test used one written for this purpose. With the one from the model's authors, 0.6B alone answers 73 instead of 65 in A. So it was ranked again, and the passages in the new top 5 that had no grade yet were judged blind (380, with the next point's; 4 were answers). **Together with keywords it is still behind:** -5.0 (-13.6 to +2.9) in A, and -8.2 (-17.6 to +1.2) in B. Turbopuffer's documentation says that it adds a model's own query prefix, so this does not concern Nemotron.
- **If an agent sends only the question**, vectors help more. In B, the question's own words with Nemotron answer 51 instead of 41 in the top 5: +11.8 (+3.5 to +20.0). With 0.6B it is +7.1 in B and +8.6 in A. **But the four queries without any vectors still find more: 58.** This view was not planned, so it is a hint and no result.

## What could make this wrong

- **Too few questions for the hosted model.** If its true gain is about +5, some 500 questions would be needed to rule out +10.
- **The keyword queries are good ones.** An agent that writes worse queries gets less from keywords, and more from vectors.
- **The questions were picked by one agent**, which knew part of one project. People and agents often use a project's own words, which favours keywords. Somebody who has forgotten the words was not tested.
- **All judges are the same model.** They agree with each other, which does not show that they are right.
- **An answer that no arm found is not counted.** 82 of 221 questions had none.
- **One user, English, prompts and answers only.** No calls to tools and no results.
- **Not tested:** the 8B model of the design (Qwen3-Embedding 8B), other ways to join the lists, other weights, and a model that ranks the keyword hits again.
