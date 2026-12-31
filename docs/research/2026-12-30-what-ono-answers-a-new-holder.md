# What does ono answer a new holder of a role?

Somebody takes over a role, with no transcript of the holder before. The record of the work says that a prompt was sent. What do `projects_get` and `agents_submission` say of the role and of that prompt, and what does it prove?

- Date: 2026-12-30, at `efe87e1`. Asked again at `41c1b7c`, ono gave the same answers
- Since RFD 0018 ([A1](../rfds/RFD0018-who-holds-a-role.md)) finding 4 is over: a role that the project defines becomes vacant with the end of its session too, and `revision` rises. An `ono-worker` from before it still answers as below, so `ono-handoff` goes on asking for both answers
- For `crates/ono-handoff`
- How: [`probe.mjs`](../../crates/ono-handoff/fixtures/probe.mjs) drives the shipped state machine (`ono-otp`), the worker's queries (`AccountOtp`) and the tools (`ono-mcp`). onod, the clock and the store are made up, so this says nothing of what onod itself reports. One call to a deployed ono confirmed `unknownAgent`. Every other answer here is from the probe

## Findings

1. **`cancelled` does not prove that nobody read the prompt.** The orchestrator A gets a prompt and cannot confirm it. The role moves to B, and ono queues the prompt again for B, where it is cancelled. If A took it after all, ono still says `cancelled`. The reply has no trace of the first attempt. The same goes for a prompt to one worker: a person resends or releases it, and it is cancelled, or the worker's session just ends. Then ono says `cancelled` although nobody cancelled anything.
2. **`queued` does not prove it either**, for the same reason. It only proves that ono can still deliver it.
3. **A prompt to the orchestrator follows the role**, unless its delivery is `turn`. When B has taken it, the reply still has A as `agentId`. Asked of B, ono says `unknownSubmission`. A prompt to any other session stays with it, also to the holder of a role that the project defines.
4. **ono goes on naming an ended session as the holder of a role that the project defines**, until that session is erased. Only the orchestrator role becomes vacant when its session ends.
5. **`agents_submission` never says `not_found`.** It says `unknownSubmission` or `unknownAgent`, and the second one also of an agent that took the prompt and was erased since. `not_found` is what `projects_get` says.
6. **No tool shows the key of an `agents_create`.** After a lost answer, only another create with the same key tells, and that one opens an agent if the first had failed. ono also sends one without an answer again whenever the machine connects.
7. **`failed` with `unknown` does not prove that anybody read the prompt.** A person says of an unconfirmed prompt that the agent has it ("read"), and is wrong. ono says `not_linked`. Then the session ends, and ono says `failed` with `unknown`, and in its message "the prompt was taken". That is the same reply, to the last byte, as for a prompt that the agent was at work on: see `crates/ono-handoff/fixtures/ended-unknown/`.
8. **"Not found" does not say that ono is done with the prompt.** The orchestrator A gets a prompt that waits. The role moves to B, and A is erased. `agents_submission` says `unknownAgent`, and then ono gives the prompt to B. Before a prompt was sent, ono says `unknownSubmission`, and it can be sent after that.
9. **Once ono says `cancelled`, `busy` or that the prompt was delivered, it does not send that prompt again**, also not after the role moved and the agent was woken anew. A prompt that is `queued` goes out again.

## What the state of a prompt proves

| `state`, `error.code` | When | What it proves |
|---|---|---|
| `queued` | Waits, or was given to onod without an answer yet (`waitsOn` is `sending`) | ono can still deliver it |
| `running`, `unconfirmed` | Typed, and nobody can say whether the agent has it | Nothing. The agent can still take it |
| `running`, `not_linked` | Reported as taken, or a person said so, and no turn is known | That somebody said so. The turn can still become known |
| `running` | Its turn is known | It was taken |
| `completed` | The turn ended | It was taken. Not that the work is done |
| `failed`, `errored` or `interrupted` | The turn ended so | It was taken |
| `failed`, `unknown` | The session ended after the prompt was reported as taken, or after a person said so | It will not be delivered any more. **Not that it was taken.** See finding 7 |
| `failed`, `busy` | Refused, with delivery `turn` | It was never typed, but only if the machine is known to work as described in "What busy is worth" |
| `cancelled` | It was queued then, or its session ended | It will not be delivered any more. **Nothing of the time before**, whoever it was for. See finding 1 |
| `unknownSubmission`, `unknownAgent` | It was never sent, or not yet, or the agent was erased | Nothing. ono may still deliver it. See finding 8 |

- A cancel is refused while onod has an attempt without an answer. The prompt then stays `queued`.
- An unconfirmed prompt to one session is only queued again by a person: with Resend ("The agent did not get it") or Release ("It should go to whoever is responsible now"). If they were wrong, or did not know, a later `cancelled` hides that as well. The fixtures in `crates/ono-handoff/fixtures/cancelled/` are the replies about a prompt that was never typed and one that the worker had. They differ only in their ID and times.
- After a move of the orchestrator role, `unconfirmed` turns into `queued`. With delivery `turn`, or for a role that the project defines, it stays `unconfirmed`.
- If the session of an unconfirmed prompt ends, that prompt stays `unconfirmed` for good: ono refuses what a person decides about it after that. One to the orchestrator becomes `queued`.
- A prompt that was sent to A and then to B can reach both. When B is known to have it, ono forgets the attempt to A, and that copy can still be typed.
- For `failed` with `unknown`, the `[ono record]` line in the text is there only if a turn was linked (`packages/ono-worker/src/otp.ts`). So ono knows the difference, and could say it in its answer.

## What busy is worth

ono says `busy` only of a prompt with delivery `turn`. When such a prompt is queued again, it waits like any other, and is never called `busy` after that. The question is whether the machine can say "I typed nothing" of an attempt that it did type. At `efe87e1` it cannot, going by the code, and at `41c1b7c` the code is the same there. No test was run against a real onod for this:

- onod stores that it types an attempt, and syncs that to the disk, before it types. Asked again about the same attempt, it answers from there (`Session::retry` in `crates/onod/src/delivery/input.rs`, `Log::update` in `crates/onod/src/log/mod.rs`). It takes that entry back only as long as nothing was typed.
- After a reconnect ono sends the attempt again, and the state machine would believe a late refusal of the first copy. The probe shows it: ono says `busy`, the agent takes the second copy, and ono still says `busy`. It cannot come to that, since the worker ignores what a replaced connection says (`webSocketMessage` in `packages/ono-worker/src/account.ts`), and onod does nothing for a connection that is closed (`answer` in `crates/onod/src/worker/connection.rs`).

But no tool says which onod answered, and one that lost its files would not know. So `busy` proves nothing until whoever runs the machine vouches for it (`facts::Busy`), for each prompt apart: two starts of one task can have gone to two machines. Even then it is only about the prompt, and says nothing of a job.

## Who holds a role

| | Orchestrator | Role that the project defines |
|---|---|---|
| Where | `project.orchestrator` | `project.roleBindings[role]` |
| Nobody has it | `"vacant"` | No such key. The same if the project has no such role: see `workerRoles` |
| Its session ended | `"vacant"` | Still that session. `agents_get` gives its status |
| Its session is archived | `"vacant"` | An `id` without a host |
| Its session is erased | `"vacant"` | No such key |

`revision` counts for the whole account. The role went from A to B and back to A at revisions 5, 6 and 7. Then two changes that had nothing to do with it made 9. So the same holder at another revision may or may not have held the role all the time, and an ended holder of a defined role does not change the revision at all.

## Reading a reply

- `structuredContent` is the answer. The text of `agents_submission` can have an `[ono record]` line after the JSON.
- No reply says when it was made. `createdAt` and `updatedAt` are about the prompt.
- A reply about a prompt names the session and the request, and neither the project nor the revision of any record.
- `projects_get` has the project's instructions in it, so a stored reply would store those.

## What changes in the proposed interface

| Proposed | Now | Why |
|---|---|---|
| `Prompt { session, request }` | The same. An earlier version also had `reaches`, for whom it was: that session, or the role | It was there to trust `cancelled` for one session. That was wrong, see finding 1, and nothing else needs it |
| One outcome for each start | Two that stay apart: did an agent get the prompt (`PromptFact`, by ono), and was what it asks for begun (`ActionFact`, by the product) | "Cancelled" and "busy" say nothing of a job, and a job that can never run does not undo a delivery |
| ono's facts: the project, and each prompt | Also `agents_get` of the holder, for a role that the project defines | Finding 4 |
| "Not found" | `unknownSubmission` and `unknownAgent` | Finding 5 |
| A product fact can say "not started" | It means "never ran and never can". It settles the action, and not the prompt. The task stays held as long as ono can still deliver | An unconfirmed prompt can still be taken |
| The product gives one fact for each start | It gives all its evidence, and `assess` weighs it | Whatever speaks against "not started" has to be seen |
| `ProductFacts::content(ref)`, `start(start)` | Both also get the task | IDs of starts are only unique within a task |
| `publish` takes the next record | It takes the contents, the tip that was read and an operation ID, and numbers the revision itself | The caller cannot name a wrong one, and can try again after a lost answer |
| | Each record has the digest of the one before | So that a changed file in the middle shows |
| Replies have a time | They have two: when it was asked, and when the answer came. Each fact has both, also those of the product | See "Earlier moments" |
| "Not found" and "busy" say that ono is done with the prompt | Only a reply that says so does, and "busy" only with a voucher | Finding 8 |
| `failed` is "taken" | Only with `errored` or `interrupted` | Finding 7 |
| A content matches, differs or is missing | It can also be unknown | A look can fail, or be from before the record was read |
| One flag for "busy" | One for each start | They can have gone to different machines |
| A product fact is one of the four | It can also be unknown because a receipt matches in part | See "What the product has to tell apart" |

## Earlier moments

The rules here are [`specs/handoff-answers.spock`](../../specs/handoff-answers.spock).

ono tells only the present state of a prompt, and keeps no earlier ones. A prompt that reads `completed` now may have been queued when an amendment was published a minute ago. Nor does an answer say when it was made. The state was read at some moment between the question and the answer, and it can have changed again before the answer was there.

So each fact has a span, from the question to the answer, and it was so at **some** moment of that span. `Observed::as_of(moment)` is about one **given** moment. It gives

- nothing for any moment up to that of the answer, whatever the fact is
- nothing for something that can change, at any moment
- after the answer, what cannot change any more: "not started", "started", "refused", and "taken" with its turn over.

An answer counts only if it was asked for after the record was read. All times are in milliseconds, and two things in the same one can have come in either order, so "after" is a later number.

**Who has a role that the project defines** takes two answers, since ono goes on naming an ended session. `projects_get` names the session, and `agents_get` says whether it lives. A session that has ended never lives again. So if the second was asked for when the first was there, or later, a session that lives by the second also lived at the first, and had the role then. The span is that of the **first**. The role can have moved between the two, so the second says nothing of who has it. Asked for earlier, the second is worth nothing: the session can have ended since.

`updatedAt` does not help: it is by another clock, and does not say what the state was before.

## What the product has to tell apart

- **A receipt that matches in part.** An admission can have a key, a time and a size of its own, while the number of the job is known only from a report. This is `Why::MatchedInPart`, with the names of the fields that agree and of those that are not proved. The start stays unknown and holds its task: it is not "started", and it is not missing either. It also outweighs the product's own "not started".
- **A commit that was there for a moment.** This is wholly the product's job, so the crate has no type for it. An amended commit can exist, even as the head, and then be reset. The crate compares no commits and does not judge progress. `ProductFacts::content` says what the product has to do: look at the head that is retained now and at its ancestry. Its answer also counts only for the span in which it looked.

## Limits

- **Many cancelled prompts hold their task although they were never typed.** Nobody can tell from ono's answers. The product has to make sure that what they ask for never ran and never can, or a person has to look. ono could help by keeping that there was an earlier attempt.
- **A prompt that was unconfirmed when its session ended, or whose agent was erased, holds its task for good**, also if the product has proof that the work was begun. No reply can say any more that it will not come again. A person has to look. The one exception since is a prompt with delivery `turn` whose session has ended and is not archived: with such a proof it is cleared ([`specs/handoff-unconfirmed-start.spock`](../../specs/handoff-unconfirmed-start.spock)).
- **A worker that finished cleanly and is erased later holds its task for good**, if nobody assessed the task before that. "Not found" is the only answer from then on.
- **So does a prompt that was noted and never sent**, since its writer died in between. ono says `unknownSubmission` for good, and not even "it never can be started" helps: it could still be sent.
- **So does one that is `failed` with `busy` and has no voucher.** This does not change any more, and says nothing of what the machine typed.
- **So does one that stays `not_linked`** in a session that lives on. It can end some day, and until then nothing changes.
- **An `agents_create` that never opened an agent holds its task for good.** No tool says that ono will not send it again.
- **"For good" is about `assess`.** `pending::rebuild` drops a task as soon as the product says that its work is over. That is a decision of a person or of the owner, and no proof of what became of the start.
- **What the product proves is believed.** If it says "not started" of something that can still run, `assess` is wrong.
- **The end of a history can be lost.** Only somebody who knows of it, such as by a wake, shows that. See [Git as a store of handoffs](2026-12-30-git-as-a-store.md).
- **A start that somebody forgot to note cannot be noted later.** Do not give it a false `against`. Put what is known of it into `evidence`, and tell the owner. `assess` knows nothing of it then, and does not hold on it.
- **How onod behaves was read in its code, and not probed.** That goes above all for `busy`.

## Working rules for live use

- **Archive an agent that an open task names. Do not erase it.** ono still answers for an archived one.
- An `agents_create` that never opened an agent may be repeated **with the same key and the same arguments**. ono then opens at most one. That is a decision, and `assess` never says that it is right.

## Needed before live use, and not built

A way to add a start late, and a way to clear a proven start whose session ended while the prompt was unconfirmed. The second is built since, for delivery `turn` alone. What each has to fulfil is in [the models of a handoff](2026-12-30-handoff-models.md#needed-before-live-use-and-not-built).
