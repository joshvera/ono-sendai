# Which conversation does Claude Code vouch for?

On 2026-12-31, Claude Code 2.1.358 (Haiku 5.5, macOS, interactive in Rex)
gave the current conversation's `session_id` to `PreToolUse` for all six
live calls. This supports [RFD 0017, rule 4](../rfds/RFD0017-role-inbox.md)
for these transitions. A fork acquired a new ID. Plain `--continue` resumed
that fork under the same ID.

## Observations

IDs below are invented, with equality preserved. Paths are relative to the
project's transcript directory. Each file contained an assistant `tool_use`
block with the indicated ID, tool and label. The enclosing record's
`sessionId` matched the hook in every row.

| Label and case | Hook session_id | File holding the new call | Hook agent_id | Hook tool_use_id | MCP claudecode/toolUseId |
|---|---|---|---|---|---|
| A, fresh main | X | `X.jsonl` | absent | t1 | t1 |
| S, background subagent | X | `X/subagents/agent-g1.jsonl` | g1 | t2 | t2 |
| B, main after `/clear` | Y | `Y.jsonl` | absent | t3 | t3 |
| R, main after `/resume X` from Y | X | `X.jsonl` | absent | t4 | t4 |
| F, restart with `--resume X --fork-session` | Z | `Z.jsonl` | absent | t5 | t5 |
| C, restart with `--continue` | Z | `Z.jsonl` | absent | t6 | t6 |

For S the hook's `transcript_path` pointed to `X.jsonl`. The call itself
was in the child file, whose record also had `agentId` g1. The session ID
alone therefore cannot distinguish the two callers.

**Copied history can mislead a later lookup.** Before the fork, t1 and t4
were in X. Afterward both also appeared in Z with the same tool IDs and
`sessionId` Z. Neither generated another hook or server request. Compare
the new call at the time it runs. A historical tool ID can appear under
more than one conversation ID.

## Steps

1. Open a new Rex tab in the probe worktree. In a temporary directory D,
   put a Python stdio MCP server named `probe` in `mcp.json` under
   `mcpServers`. Expose one read-only `ping` tool with a required string
   `label`. Append each `tools/call` JSON request to a log and return
   `pong`. In `settings.json`, match `^mcp__probe__ping$` under
   `hooks.PreToolUse`. Use a command hook with `/usr/bin/python3` and
   script arguments to append the JSON from stdin to a separate log.
2. Run the following command, initially without extra arguments. Keep
   the same flags on both restarts. The UI showed auto mode throughout.
   No trust or permission prompt appeared. No settings files outside D
   were edited for the probe.

   ```sh
   claude --model haiku --settings "$D/settings.json" --strict-mcp-config --mcp-config "$D/mcp.json"
   ```

3. For each main row use “Call mcp__probe__ping once with label A. Reply
   only done.” Substitute the row's label. After A, take X from the hook
   and check the transcript. For S use “Use one foreground Haiku
   general-purpose subagent to call mcp__probe__ping once with label S.
   Do not call it yourself. Reply only done.” Claude backgrounded it.
   Wait for completion.
4. Run `/clear`, send B, then run `/resume X` with the original UUID and
   send R. Check the calls before leaving with `/exit`. Restart with
   `--resume X --fork-session`, send F and exit. Restart with
   `--continue`, send C and exit. Close only the probe tab.
5. Join each hook's `tool_use_id` to the transcript block's `id` and
   the server request's `params._meta["claudecode/toolUseId"]`. Check
   the label in all three records. The JSON-RPC request ID is separate.

This was one run on one version. It did not establish a universal guarantee,
exercise a foreground subagent, or test a subagent still running during a
conversation switch. The probe measured identity only. It did not test
enforcement by ono-sendai.
