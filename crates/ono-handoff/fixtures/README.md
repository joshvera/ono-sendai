# Fixtures

Every name, ID and content is made up.

## `falsifier/`

Revision 1 has the start `s`, a prompt to A (`h:session-a`). Revision 2 has another acceptance. Then the role `lead` moves to B (`h:session-b`). ono says that `s` is `running` and `unconfirmed`, A is idle, and the only wake names revision 1.

| | |
|---|---|
| `records/` | Both revisions, as they are published. `2.json` names the digest of `1.json` |
| `contents/` | What the locators lead to |
| `wake.json` | Names revision 1 |
| `replies/project.json` | `projects_get` |
| `replies/holder.json` | `agents_get` of B |
| `replies/start.json` | `agents_submission` for `s`, with A |
| `replies/requested_session.json` | `agents_get` of A. Nobody has to ask for it. It is here because "A is idle" invites a wrong conclusion |

The replies are results of `tools/call`, recorded from the real tools:

```sh
pnpm install && node crates/ono-handoff/fixtures/probe.mjs --write
```

From these files alone, with every reply asked for after the record was read, contents that match, and a product that says nothing of `s`:

| | |
|---|---|
| Record | revision 2, with `contents/acceptance-2.md` |
| Holder | `h:session-b` |
| `s` | unknown (unconfirmed), against revision 1 |
| Holds | `s`, for `example-item` only |
| `s` at any moment before its answer came, such as when revision 2 was published | unknown |

It fails if `s` counts as running, as not started, or as safe to repeat.
