# What does ono answer a new holder of a role?

Somebody takes over a role, with no transcript of the holder before. The record of the work says that a prompt was sent. What do `projects_get` and `agents_submission` say of the role and of that prompt, and what does it prove?

- Date: 2026-12-30, at `efe87e1`
- For `crates/ono-handoff`
- How: [`probe.mjs`](../../crates/ono-handoff/fixtures/probe.mjs) drives the shipped state machine (`ono-otp`), the worker's queries (`AccountOtp`) and the tools (`ono-mcp`). onod, the clock and the store are made up, so this says nothing of what onod itself reports. One call to a deployed ono confirmed `unknownAgent`. Every other answer here is from the probe

## Findings

1. **`cancelled` does not prove that nobody read the prompt.** The orchestrator A gets a prompt and cannot confirm it. The role moves to B, and ono queues the prompt again for B, where it is cancelled. If A took it after all, ono still says `cancelled`. The reply has no trace of the first attempt. The same goes for a prompt to one worker: a person resends or releases it, and it is cancelled, or the worker's session just ends. Then ono says `cancelled` although nobody cancelled anything.
2. **`queued` does not prove it either**, for the same reason. It only proves that ono can still deliver it.
3. **A prompt to the orchestrator follows the role**, unless its delivery is `turn`. When B has taken it, the reply still has A as `agentId`. Asked of B, ono says `unknownSubmission`. A prompt to any other session stays with it, also to the holder of a role that the project defines.
4. **ono goes on naming an ended session as the holder of a role that the project defines.** Only the orchestrator role becomes vacant when its session ends.
5. **`agents_submission` never says `not_found`.** It says `unknownSubmission` or `unknownAgent`, and the second one also of an agent that took the prompt and was erased since. `not_found` is what `projects_get` says.
6. **No tool shows the key of an `agents_create`.** After a lost answer, only another create with the same key tells, and that one opens an agent if the first had failed.

## What the state of a prompt proves

| `state`, `error.code` | When | What it proves |
|---|---|---|
| `queued` | Waits, or was given to onod without an answer yet (`waitsOn` is `sending`) | ono can still deliver it |
| `running`, `unconfirmed` | Typed, and nobody can say whether the agent has it | Nothing. The agent can still take it |
| `running`, `not_linked` | Reported as taken, or a person said so, and no turn is known | That somebody said so |
| `running` | Its turn is known | It was taken |
| `completed` | The turn ended | It was taken. Not that the work is done |
| `failed`, `errored` or `interrupted` or `unknown` | The turn ended so, or the session did | It was taken |
| `failed`, `busy` | Refused, with delivery `turn` | It was never typed, but only if the machine is known to work as described in "What busy is worth" |
| `cancelled` | It was queued then, or its session ended | It will not be delivered any more. **Nothing of the time before**, whoever it was for. See finding 1 |
| `unknownSubmission`, `unknownAgent` | | Nothing |

- A cancel is refused while onod has an attempt without an answer. The prompt then stays `queued`.
- An unconfirmed prompt to one session is only queued again by a person: with Resend ("The agent did not get it") or Release ("It should go to whoever is responsible now"). If they were wrong, or did not know, a later `cancelled` hides that as well. The fixtures in `crates/ono-handoff/fixtures/cancelled/` are the replies about a prompt that was never typed and one that the worker had. They differ only in their ID and times.
- After a move of the orchestrator role, `unconfirmed` turns into `queued`. With delivery `turn`, or for a role that the project defines, it stays `unconfirmed`.

## What busy is worth

ono says `busy` only of a prompt with delivery `turn`. When such a prompt is queued again, it waits like any other, and is never called `busy` after that. The question is whether the machine can say "I typed nothing" of an attempt that it did type. At `efe87e1` it cannot, going by the code. No test was run against a real onod for this:

- onod stores that it types an attempt, and syncs that to the disk, before it types. Asked again about the same attempt, it answers from there (`Session::retry` in `crates/onod/src/delivery/input.rs`, `Log::update` in `crates/onod/src/log/mod.rs`). It takes that entry back only as long as nothing was typed.
- After a reconnect ono sends the attempt again, and the state machine would believe a late refusal of the first copy. The probe shows it: ono says `busy`, the agent takes the second copy, and ono still says `busy`. It cannot come to that, since the worker ignores what a replaced connection says (`webSocketMessage` in `packages/ono-worker/src/account.ts`), and onod does nothing for a connection that is closed (`answer` in `crates/onod/src/worker/connection.rs`).

But no tool says which onod answered, and one that lost its files would not know. So `busy` proves nothing until whoever runs the machine vouches for it (`facts::Busy`). Even then it is only about the prompt, and says nothing of a job.

## Who holds a role

| | Orchestrator | Role that the project defines |
|---|---|---|
| Where | `project.orchestrator` | `project.roleBindings[role]` |
| Nobody has it | `"vacant"` | No such key. The same if the project has no such role: see `workerRoles` |
| Its session ended | `"vacant"` | Still that session. `agents_get` gives its status |
| Its session is archived | `"vacant"` | An `id` without a host |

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
| A product fact can say "not started" | It means "never ran and never can". It settles the action, and not the prompt. The item stays held as long as ono can still deliver | An unconfirmed prompt can still be taken |
| The product gives one fact for each start | It gives all its evidence, and `assess` weighs it | Whatever speaks against "not started" has to be seen |
| `ProductFacts::content(ref)`, `start(start)` | Both also get the item | IDs of starts are only unique within an item |
| `publish` takes the next record | It takes the contents, the tip that was read and an operation ID, and numbers the revision itself | The caller cannot name a wrong one, and can try again after a lost answer |
| | Each record has the digest of the one before | So that a changed file in the middle shows |
| Replies have a time | They have two: when it was asked, and when the answer came. Each fact has the second one, also those of the product | See "Earlier moments" |
| A product fact is one of the four | It can also be unknown because a receipt matches in part | See "What the product has to tell apart" |

## Earlier moments

ono tells only the present state of a prompt, and keeps no earlier ones. A prompt that reads `completed` now may have been queued when an amendment was published a minute ago. So `Observed::as_of(moment)` gives

- nothing for a moment before the answer came, whatever the fact is
- the fact for the moment of the answer
- for a later moment, only what cannot change any more: "not started", and "taken" with its turn over.

The time is that of the answer and not of the question, since the state can have changed in between. `updatedAt` does not help: it is by another clock, and does not say what the state was before.

## What the product has to tell apart

- **A receipt that matches in part.** An admission can have a key, a time and a size of its own, while the number of the job is known only from a report. This is `Why::MatchedInPart`, with the names of the fields that agree and of those that are not proved. The start stays unknown and holds its item: it is not "started", and it is not missing either. It also outweighs the product's own "not started".
- **A commit that was there for a moment.** This is wholly the product's job, so the crate has no type for it. An amended commit can exist, even as the head, and then be reset. The crate compares no commits and does not judge progress. `ProductFacts::content` says what the product has to do: look at the head that is retained now and at its ancestry. Its answer also counts only for the moment when it looked.

## Limits

- **Many cancelled prompts hold their item although they were never typed.** Nobody can tell from ono's answers. The product has to make sure that what they ask for never ran and never can, or a person has to look. ono could help by keeping that there was an earlier attempt.
- **What the product proves is believed.** If it says "not started" of something that can still run, `assess` is wrong.
- **The end of a history can be lost.** Only somebody who knows of it, such as by a wake, shows that. See [Git as a store of handoffs](2026-12-30-git-as-a-store.md).
- **How onod behaves was read in its code, and not probed.** That goes above all for `busy`.
