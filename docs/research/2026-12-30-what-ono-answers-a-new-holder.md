# What does ono answer a new holder of a role?

Somebody takes over a role, with no transcript of the holder before. The record of the work says that a prompt was sent. What do `projects_get` and `agents_submission` say of the role and of that prompt, and what does it prove?

- Date: 2026-12-30, at `efe87e1`
- For `crates/ono-handoff`
- How: [`probe.mjs`](../../crates/ono-handoff/fixtures/probe.mjs) drives the shipped state machine (`ono-otp`), the worker's queries (`AccountOtp`) and the tools (`ono-mcp`). onod, the clock and the store are made up, so this says nothing of what onod itself reports. One call to a deployed ono confirmed `unknownAgent`. Every other answer here is from the probe

## Findings

1. **`cancelled` does not prove that nobody read the prompt.** The orchestrator A gets a prompt and cannot confirm it. The role moves to B, and ono queues the prompt again for B, where it is cancelled. If A took it after all, ono still says `cancelled`. The reply has no trace of the first attempt.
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
| `failed`, `busy` | Refused, with delivery `turn` | It was never typed |
| `cancelled` | It was queued then | It will not be delivered any more. See finding 1 |
| `unknownSubmission`, `unknownAgent` | | Nothing |

- A cancel is refused while onod has an attempt without an answer. The prompt then stays `queued`.
- An unconfirmed prompt to one session is only queued again by a person: with Resend ("The agent did not get it") or Release ("It should go to whoever is responsible now"). If they were wrong, or did not know, a later `cancelled` hides that as well.
- After a move of the orchestrator role, `unconfirmed` turns into `queued`. With delivery `turn`, or for a role that the project defines, it stays `unconfirmed`.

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
| `Prompt { session, request }` | It also says whom it `reaches`: that session, or the role | Findings 1 and 3. `cancelled` settles only a prompt to one session. For one to the role it stays unknown, until the product rules it out |
| ono's facts: the project, and each prompt | Also `agents_get` of the holder, for a role that the project defines | Finding 4 |
| "Not found" | `unknownSubmission` and `unknownAgent` | Finding 5 |
| A product fact can say "not started" | It means "can never start". It settles a prompt only if ono has no such prompt, or says that it was cancelled | An unconfirmed prompt can still be taken |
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

- **A receipt that matches in part.** An admission can have a key, a time and a size of its own, while the number of the job is known only from a report. This is `Why::MatchedInPart`, with the names of the fields that agree and of those that are not proved. The start stays unknown and holds its item: it is not "taken", and it is not missing either. If ono says that a prompt was cancelled or refused, and the product has such a match for it, that is unknown too.
- **A commit that was there for a moment.** This is wholly the product's job, so the crate has no type for it. An amended commit can exist, even as the head, and then be reset. The crate compares no commits and does not judge progress. `ProductFacts::content` says what the product has to do: look at the head that is retained now and at its ancestry. Its answer also counts only for the moment when it looked.

## Limits

- **A person who releases or resends a prompt that the agent had.** If it is then cancelled, `assess` says "not started" of a prompt to one session, and is wrong. ono would have to keep that there was an earlier attempt. The control `a_person_releases_what_was_typed` in `specs/handoff-recovery.spock` shows it.
- **`reaches` is what the sender believed.** If the session got the orchestrator role just before the prompt came, `session` was wrong. If in doubt, it is `role`.
- **The end of a history can be lost.** Only somebody who knows of it, such as by a wake, shows that. See [Git as a store of handoffs](2026-12-30-git-as-a-store.md).
- **How onod behaves was not probed**, such as whether it always reports `busy` before it types.
