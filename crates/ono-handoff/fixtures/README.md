# Fixtures

Every name, ID and content is made up.

## `falsifier/`

Revision 1 has the start `s`, a prompt to A (`h:session-a`). Revision 2 has another acceptance. Then the role `lead` moves to B (`h:session-b`). ono says that `s` is `running` and `unconfirmed`, A is idle, and the only wake names revision 1.

| | |
|---|---|
| `records/` | Both revisions, byte for byte as they are stored. `2.json` names the digest of `1.json` |
| `requests/` | What the writer asked for, once for each revision |
| `store.fast-import` | The store after both, for `git fast-import` into an empty bare repository. `original-oid` is the ID that each object has to get |
| `receipt.json` | The answer to the second request, also if it is tried again |
| `contents/` | What the locators lead to |
| `wake.json` | Names revision 1 and its digest |
| `replies/project.json` | `projects_get` |
| `replies/holder.json` | `agents_get` of B |
| `replies/start.json` | `agents_submission` for `s`, with A |
| `replies/requested_session.json` | `agents_get` of A. Nobody has to ask for it. It is here because "A is idle" invites a wrong conclusion |

The replies are results of `tools/call`, recorded from the real tools:

```sh
pnpm install && node crates/ono-handoff/fixtures/probe.mjs --write
```

`--write` also stores `cancelled/` and `ended-unknown/`. `ono.mjs` is the ono that the probe asks, and the drives of `specs/handoff-recovery.spock` and `specs/handoff-unconfirmed-start.spock` replay each history on it. `git-probe.sh` shows what Git does with the refs of a store. It needs only Git, and works in a directory of its own.

From the store, the wake and the replies alone, with every reply asked for after the record was read, contents that match, and a product that has looked for `s` and found nothing:

| | |
|---|---|
| Record | revision 2, with `contents/acceptance-2.md` |
| Holder | `h:session-b` |
| `s`, the prompt | unknown (unconfirmed), against revision 1 |
| `s`, its action | unknown (no evidence) |
| Holds | `s`, for `example-task` only |
| `s` at any given moment, such as when revision 2 was published | unknown |

It fails if `s` counts as running, as not started, or as safe to repeat.

## `cancelled/`

What `agents_submission` says of two prompts to one worker that were cancelled. The first was never typed. The second was unconfirmed, a person released it, and the worker had it. The replies are the same but for the ID and the times, so from either of them the prompt is unknown, and its task is held.

## `ended-unknown/`

The same for `failed` with `unknown`, which ono says when a session has ended. The first prompt was typed, nobody could say whether the worker had it, and a person was wrong to say so. The worker was at work on the second. ono's own message for both is "the prompt was taken", and only one was.
