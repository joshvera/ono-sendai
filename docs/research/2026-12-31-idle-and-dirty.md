# Why an idle Claude Code tab can answer `dirty`

An empty composer and `agents_get` reporting `idle` are compatible with a
`busy` refusal for `delivery=turn`. This reproduced the second observation in
issue #90. The issue has too little history to tell whether the same events
led to it.

## Probe

On macOS with Claude Code 2.1.358, use a private Rex server and the local
Worker, daemon and model fixture from the [end-to-end tests](../../crates/ono/tests/support).
Open a fresh Claude Code tab per case. Let a control prompt finish normally.
For the next prompt, have just that tab's `UserPromptSubmit` command return
success without calling ono. Leave the other hooks in place. Verify that the
model received the prompt and wait for `onod` to give up on confirmation.
Read the Rex program status and pass the same tab's styled screen and cursor
through `Screen::is_empty_composer`. Ask for an immediate turn with a new key.

| Model reply | Rex | Empty | `agents_get` | New turn | What released the tab |
|---|---|---|---|---|---|
| Normal | `done` | yes | `idle` | `busy(dirty)` | Two good reads about a second apart |
| Usage error | `error` | yes | `idle` | `busy(dirty)` | A `read` decision for the earlier message and two good reads |

In both cases `waiting_for` changed from `typing` to `dirty` about ten
seconds after the paste. The earlier submission was `unconfirmed` and the
new text never reached the model. In the first case the tab opened on its
own. Repeating the refused request then gave the same refusal. With the
hook restored, a separate prompt completed. A draft left in the free tab
produced `busy(composer)` and stayed intact.

## Telling these apart

- `idle` describes activity. [The daemon](../../crates/onod/src/delivery/mod.rs)
  can refuse a different attempt as `dirty` before reading the screen. This
  covers an earlier unconfirmed delivery and a settled one still holding the
  tab. An empty screen alone cannot rule out a prompt about to start.
- A repeated request can return the original refusal after the tab opens.
  MCP used to say the agent could not take a turn “now” in both cases.
  `error.data.duplicate: true` identifies a repeat. The state belongs to
  the original request. Keep the request IDs and timestamps private.
- At the first refusal, compare the tab's `waiting_for` in `ono ls --json`
  with the refusal and the preceding abandoned or late attempt in `onod.log`.
  Check the earlier submission with `agents_submission` if its ID is known.
  A later lookup by itself cannot establish when the tab was free. For a
  queued prompt, inspect `waitsOn` without sending another prompt.

[Recovery rules](../rfds/RFD0001-ono-sendai-architecture.md) cover when a
tab opens. [The refusal model and drive](../../specs/turn-refusal.spock)
cover what MCP reports and whether a repeat goes back to the tab.
