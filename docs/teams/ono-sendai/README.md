# How the ono-sendai team works

`team.toml` and the texts beside it define the roles, in the format that [RFD 0020](../../rfds/RFD0020-leads-and-spawned-roles.md) proposes. Until that is built, nothing reads them.

| Lead (fixed) | Starts when needed |
|---|---|
| `eng`, also the orchestrator | `executor`, `reviewer`, `lander`, `perf` |
| `research` | `researcher`, `formalizer`, `critic`, `backlog`, `auditor` |

Each agent reports to the lead that started it. The user decides on goals and designs.

## From an idea to `main`

| Step | Who | Goes on when there is |
|---|---|---|
| 1. Triage | backlog | A problem that was reproduced, or a clear request |
| 2. Investigate | researcher | An answer with evidence |
| 3. Design | research | A text with observable outcomes |
| 4. Challenge | critic | ACCEPT |
| 5. Decide | the user | A yes, where goals, authority or a design choice are at stake |
| 6. Model | formalizer, then a reviewer | An approved spec whose broken variants fail |
| 7. Offer | research to eng | eng accepts the task |
| 8. Build | executor | A commit and the results of its checks |
| 9. Review | reviewer, not the author, another model | APPROVE for that exact commit |
| 10. Land | lander | The commit on `main`, and its CI passes |
| 11. Check the outcome | research | It came about, or a new question goes to step 1 |

**Most work skips steps.** A routine repair against an agreed requirement goes from 1 to 8. Steps 3 to 6 are for changes of behavior that are not trivial. Step 5 is not asked again within what was decided.

Specs are reviewed by eng's reviewers: research asks eng for one.

## Two loops beside it

- **Speed.** `perf` takes one target at a time. Its changes go through steps 8 to 10.
- **Audit.** A timer of research starts `auditor` on one area. What it finds goes to step 1.

## What the texts cannot do

- **"Only the lander writes to `main`" is an instruction.** Git's permissions have to enforce it.
- The review of an exact commit and the green checks can be tested by a program before a push. That program is not built. Until then the lander does it by hand.
- Rules that a test or a type can enforce belong there. The texts are for judgment, and get shorter over time.

## Changing a role

Change the text here, give the reason in the commit, and have it reviewed. If a rule is there because of something that happened, say what. A blind comparison of old and new texts on past tasks would show whether a change helps. There is no such set of tasks yet, so there is no role for it either.

## Prior art

[@poteto's org chart](https://x.com/poteto/status/2138126085673914706) and [the posts before it](https://x.com/poteto/status/2137749795133354178) show backlog, research, formalizer, executor, a performance role and one writer to `main`, blinded reviewers of another model, one or two rounds that block only on live reproductions, batches of at most three with the core alone, and scheduled audits. The critic is our own. Two blinded builders for one task are left out, since they double the cost.
