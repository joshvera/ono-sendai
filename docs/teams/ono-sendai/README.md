# How the ono-sendai team works

`team.toml` and the texts beside it define the roles, in the format that [RFD 0020](../../rfds/RFD0020-leads-and-spawned-roles.md) proposes. Until that is built, nothing reads them.

| Lead (fixed) | Starts when needed |
|---|---|
| `eng`, also the orchestrator | `executor`, `reviewer`, `lander`, `perf` |
| `research` | `researcher`, `formalizer`, `critic`, `backlog`, `auditor` |

Each agent reports to the lead that its role belongs to. The user decides on goals and designs.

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
| 9. Review | reviewer, not the author, another model | APPROVE for that exact commit, with the model of the reviewer |
| 10. Land | lander | The same patch on `main`, and its CI passes |
| 11. Deploy, if it has to be | eng, within what the user has allowed | It runs, and research is told |
| 12. Check the outcome | research | It came about, or a new question goes to step 1 |

**Most work skips steps.** A repair against an agreed requirement, and what the user asks eng for directly, go to eng at once. **eng decides whether a change of behavior is not trivial and writes that into the brief.** If it is, step 6 is needed also for a small repair, and eng asks research for it. The project's rule is that such a change lands only with a Spock spec and a drive test that replays it against the real code. Step 5 is not asked again within what was decided.

**The way back:** if the model shows that the design is wrong, it goes to step 3, and to the user again if what they decided changes. Conflicts and findings go to the author of the commit.

Specs are reviewed by eng's reviewers: research asks eng for one, and eng passes the verdict on.

Offers in step 7 need the role inbox (RFD 0017), which is not used live yet. Until then the two leads send each other prompts.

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
