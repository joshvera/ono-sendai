# Can `onod` tell which Codex agent calls through `ono mcp`?

2026-12-30, macOS 27.2, codex 0.180.0, Rex 1.1.0-preview.4, `ono` built from c95ed6c. A probe for
[RFD 0017](../rfds/RFD0017-role-inbox.md), section 3. No product code was changed.

## Answer

**Yes for the main agent of a Codex that runs in a tab with `--no-daemon`**, with the rule of `caller.rs` as it is.
Today it is refused only because `report::whose` refuses the harness. A subagent's call can be told apart too
([below](#telling-a-subagents-call-from-the-main-agents)), but the check may not stop the agent's own shell.

"Seen" was observed here. "Not tried" was not.

## Rig

- A Rex server of its own, and a second `onod` of its own with its own state directory, built from this checkout.
- A throwaway example program that listens on a socket and runs the real `caller::connected`, `started_by` and
  `session_of` on each connection. `ONO_SOCKET` was a symlink that pointed at the second `onod` or at this listener.
- A wrapper as the MCP server: it connects to the sockets, then `exec`s `ono mcp`, so pid and parent stay.
- One thread of Codex, then a resume and further launches without a prompt, with hooks off, `-c mcp_servers.…` for
  these runs only and `env_vars=["ONO_SOCKET"]`. Four model turns. Codex's approval reviewer ran as a thread of its
  own besides.

## Seen

| Case | Server's parent | `started_by`, root = that Codex |
|---|---|---|
| start | the tab's `codex` | accepted |
| `codex resume` | the new `codex` | accepted |
| started through npm's `codex` (`codex.js`) | the tab's `codex`; no `node` is left | accepted |
| server killed: Codex had started a new one 5 s later, before any further call | the same `codex` | accepted |
| the background service's servers (the running one, only looked at) | `codex app-server --managed-daemon` | **refused** with a tab's Codex above it as the root (`Nested`; `session_of`: `OtherCodex`) |

- **End to end.** `ono mcp` under Codex reached the second `onod`, which answered and logged
  `Not reported: this version of ono has no reports for Codex.` That refusal comes after the caller check, so
  `onod` had found the tab and accepted the caller. It found the Codex from Rex alone, with hooks off.
- **npm.** `codex.js` replaces `node` with the native binary (`process.execve`). It spawns a child instead where
  `node` has no `execve`, and on Windows. Then the tab's root is `node` and `started_by` would refuse. Not tried.
- **`onod`'s real socket.** A server with `ONO_SOCKET` passed through `env_vars` could connect to it. The wrapper
  connected to its default path and closed without sending anything. No report was sent to the running `onod`.
- **`/clear`** started no new server. During a call Codex refuses it: "'/clear' is disabled while a task is in
  progress."
- **Esc during a call** ended the held connection at once (1.6 s after the call arrived, right after Esc was sent;
  `ono mcp` would have given up at 5 s). The server lived on.
- **The background service is a child of the Codex that started it**, so its servers are grandchildren of that tab's
  root and are refused. Once that Codex has ended they should descend from no tab (inferred).

## What passes the check

A command typed with `!` in Codex's composer (no model turn):

| Command | Chain | `started_by` |
|---|---|---|
| `python3 wrap.py </dev/null` | python, `codex` | **accepted**: the shell `exec`ed its only command |
| `true; python3 wrap.py </dev/null; true` | python, `zsh`, `codex` | refused (`Nested`) |

So a process that a shell of Codex `exec`s is a direct child of Codex. Ancestry cannot tell it from an MCP server.
Whether the model's own shell tool does the same, and whether its sandbox lets it reach the socket, was not tried.
This is probably not special to Codex, but it was not checked for the other harnesses.

## What a fix needs

1. `report::whose` takes `Codex`. The caller rule stays as it is.
2. Refuse every call that is not marked as the main thread's (see below): `ono mcp` has to read
   `x-codex-turn-metadata.thread_source` and pass a call on only if it is `user`.
3. `ono` gives the server `env_vars = ["ONO_SOCKET"]`, at launch or in Codex's configuration.
4. `onod` launches Codex with `--no-daemon`, or such a session is refused. Check this for adopted agents too.
5. Say in the RFD that this identifies a process, not a model's intent: the agent's own shell may pass.

Then, per the project's rule, a Spock spec and a drive test.

## Not tried

- A nested `codex` run by the agent's shell tool, and an agent that a person started without `--no-daemon`.
- A call abandoned by a time limit or by ending the session.
- The `node` fallback of npm's launcher, Linux, remote hosts, adopted agents, other Codex versions and models.

## Side effects

Codex wrote its usual session files, and its configuration and hooks files did not change. The private Rex server,
the second `onod`, the listener, the throwaway Codex and the example program are gone. The rig's folder `/tmp/ocx`
(logs and state of the private servers) is still there.

## Telling a subagent's call from the main agent's

Probed the same day in a second round: codex 0.180.0, Claude Code 2.1.358. A tee in front of `ono mcp` logged the key
names of each call's `_meta` and the value of `thread_source`, nothing else of it. `ono mcp` was given a socket that
does not exist, so no `onod` heard these calls.

| | Can a subagent's call be told apart and refused? |
|---|---|
| Codex | **Yes**, by `thread_source` in the call's `_meta` |
| Claude Code, from the call alone | **No** |
| Claude Code, with a `PreToolUse` hook | **Yes** |

### Codex

One prompt: the main agent calls, then one subagent does.

| | server process | `_meta` keys | `thread_source` |
|---|---|---|---|
| main agent | first | `callId`, `itemId`, `progressToken`, `sessionId`, `threadId`, `windowId`, `x-codex-turn-metadata` | `user` |
| subagent | second | the same | `subagent` |

Inside `x-codex-turn-metadata` both had `auto_review_enabled`, `codex_version`, `model`,
`node_repl_auto_review_required`, `node_repl_disabled`, `reasoning_effort`, `sandbox`, `sandbox_mode`, `session_id`,
`thread_id`, `thread_source`, `turn_id`, `turn_started_at_unix_ms`, `turn_trigger` and `workspaces`. The subagent also
had `parent_thread_id` and `subagent_kind`.

The **approval reviewer** ran (its session files say `guardian_review`) and made no call. Read in the source
(tag `rust-v0.180.0`): its configuration has no MCP servers (`core/src/guardian/tests.rs` asserts it), so it has no
`_meta` to carry. The same source says of other threads, none of them run here:

| Thread | `thread_source` |
|---|---|
| subagent, `/review` | `subagent` |
| memory consolidation | `memory_consolidation` |
| side chat, thread title and other features | a name of their own, such as `tui_side_chat` |
| a thread the terminal UI starts or forks | `user` |

The field is optional in the source, so a call can come without it.

**The rule:** pass a call on only if `_meta["x-codex-turn-metadata"].thread_source` is exactly `user`. Refuse any other
value, and a call that lacks the key or the object. It follows that a thread recorded without a `thread_source` cannot
report (inferred).

### Claude Code

Headless runs (`claude -p`, Haiku), each with its own `--mcp-config` and `--settings`, without the user's settings.

**From the call alone there is nothing to go by.** The main agent and a `general-purpose` subagent called through the
same server process, and both calls had only `claudecode/toolUseId` and `progressToken` in `_meta`.

**A `PreToolUse` hook does tell them apart.** Its input had `agent_id` and `agent_type` for the subagent's call and
neither for the main agent's. Its `tool_use_id` was the call's `claudecode/toolUseId` both times. The hook ran to its
end (it slept 1.5 s) before the call reached the server.

| Case | Result |
|---|---|
| the hook answers `deny` when there is an `agent_id` | the subagent's call never reached the server; the main agent's did |
| a main agent started with `--agent` | `agent_type` is there, `agent_id` is not. So the rule has to use `agent_id` |
| the hook exits 1 | **the call goes through** |
| the hook exits 1 and has `"onFailure": "block"` | blocked, nothing reached the server |

Two ways to use it:

1. **The hook refuses.** A matcher for the one tool, `deny` on `agent_id`, and `onFailure: "block"`. Small. But where
   hooks do not run at all (turned off by a setting or a policy), every subagent passes and `onod` cannot tell.
2. **`onod` asks for the hook's word.** The hook tells `onod` the `tool_use_id` and whether there was an `agent_id`;
   `ono mcp` passes on the call's `claudecode/toolUseId`; `onod` takes a report only for an id it has heard of without
   an `agent_id`. No hook, no report. This fails closed and is the better of the two. Not built or tried.

### Limits of both

`_meta` and a hook's input come from the caller's side, and may only refuse. Neither stops a process of the agent's own
shell that passes the ancestry check and writes what it likes.

Not tried in this round: a subagent with MCP servers of its own, another version of either harness; for Codex, a call
from `/review` or a side chat. Claude Code's terminal UI came in a third round, below.

Side effects of this round: one Codex prompt and five short `claude -p` runs (`--no-session-persistence`), in a second
private Rex server that is stopped. Codex wrote its usual session files. Its configuration did not change.

## Claude Code in its terminal UI

A third round, the same day: Claude Code 2.1.358 in its terminal UI, Haiku for every agent, in a private Rex server,
without the user's settings. Each caller sent a label of its own, so a `PreToolUse` hook's input and the call that the
server got could be matched.

| Caller | `agent_id` in the hook's input | `agent_type` | As the rule needs? |
|---|---|---|---|
| main agent | absent | absent | **yes** |
| main agent, in a turn that a finished background agent had opened | absent | absent | **yes** |
| main agent after `/compact` | absent | absent | **yes** |
| main agent after `--resume` | absent | absent | **yes** |
| foreground subagent | present | `general-purpose` | **yes** |
| background subagent | present | `general-purpose` | **yes** |
| forked subagent (`subagent_type: "fork"`) | present | `fork` | **yes** |
| workflow agent | present | `workflow-subagent` | **yes** |
| teammate, in the same process (experimental agent teams) | present | its name | **yes** |
| subagent after `/compact` | present | `general-purpose` | **yes** |

- **The id.** In all 11 calls of this round the hook's `tool_use_id` equalled the call's `claudecode/toolUseId`. All
  came through the session's one server process (a new one after the resume).
- **Foreground.** In the first session, a subagent asked to run in the foreground ran in the background all the same.
  The foreground row is from the resumed session, with `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1`.
- **Set for these runs only:** that variable, `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` and
  `CLAUDE_CODE_SUBAGENT_MODEL`.

**Not run:** a teammate in a process of its own (in a terminal pane), compaction that starts by itself, a `/fork` typed
by a person, a subagent of a subagent, a subagent that is resumed, `--agent` in the terminal UI (seen headless above).

A teammate in a process of its own would be a whole Claude Code, not a subagent. Whether its hooks say `agent_id` is
not known. Its server would not be a child of the tab's agent if the teammate is not (inferred), and then the ancestry
rule would refuse it.

Side effects: Claude Code kept the probe session's transcript under this worktree. The private Rex server is stopped.
