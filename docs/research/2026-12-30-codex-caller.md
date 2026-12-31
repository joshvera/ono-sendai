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

## Which tab a hook ran in

A fourth round, the same day, for a design in which a `PreToolUse` hook tells `onod` the `tool_use_id` of a call.
Claude Code 2.1.358 in its terminal UI, macOS. The hook ran the real `ono hook --harness claude --event …`, and
`ONO_SOCKET` pointed at a throwaway listener that ran the real `caller::started_by` and `session_of`, with the
`claude` of the tab as the only root. The event name told the forms apart. `report::whose` begins with `started_by`;
its other checks are about the session and were not run here.

### The hook's parent chain

The same for the main agent's call and a subagent's.

| Hook command | Chain above `ono` | `started_by` | `session_of` |
|---|---|---|---|
| `ono hook …`, the form `ono` installs | `claude` | accepted | accepted |
| `VAR=1 ono hook …` | `claude` | accepted | accepted |
| exec form (`command` and `args`) | `claude` | accepted | accepted |
| `ono hook … 2>/dev/null` | shell, `claude` | **refused** (`Nested`) | accepted |
| `ono hook …; true` or `\|\| true` | shell, `claude` | **refused** | accepted |
| `cat \| ono hook …` | shell, `claude` | **refused** | accepted |

`onod` takes hooks by `session_of` today, which accepts any descendant of the tab that is not below a second agent.

### What the agent's own shell can do

Run through the Bash tool by the main agent:

| Command | Chain above `ono` | `started_by` |
|---|---|---|
| `ono hook … </dev/null` | `zsh`, `claude` | refused |
| `true; ono hook … </dev/null` | `zsh`, `claude` | refused |
| `exec ono hook … </dev/null` | `claude` | **accepted** |
| `exec ono mcp < <(cat request.jsonl; sleep 2)` | `claude` | **accepted** |

`exec` replaces the tool's shell, so what follows is the agent's direct child. The last row sent a `report_status`
request written by hand. **This concerns `report_status` as it is on `main` now**, not only the planned hook: the
caller check that `report::whose` begins with accepts such a report (that the rest of `whose` would take it for an
adopted session is inferred). Claude Code asked for permission for that command, since it cannot check a command used
as a file. The other three ran with an allow rule written for exactly them.

### The smallest safe rule

- `onod` takes a hook's word about a call only if `started_by` names a tab, and it is the tab of the call's caller.
  `session_of` is too wide: it accepts whatever the agent's shell starts.
- For one `tool_use_id`, "a subagent" wins over "the main agent", in whichever order they come.
- The hook has to be one command, best in the exec form, which needs no shell at all. The shell form `ono` installs
  passed because the shell ran its only command in its own place; a shell that does not would be refused (inferred,
  Linux not tried). `ono hooks install` knows its own entries by `command`, so the exec form needs that changed.

**What the rule does and does not do.** It stops a subagent that calls the tool as told, by mistake or not: its hook
says `agent_id`. It does **not** stop an agent that sets out to get around it. With two `exec`s it can send a hook's
word without `agent_id` for an id it makes up, and then a call with that id. No rule on ancestry alone can tell these
from the real hook and server. The design should say that reports rest on the agent not doing this.

**Not run:** the `exec` commands from a subagent's Bash tool (nothing suggests a difference), a background Bash
command, other shells, Linux, and a real `onod` taking the forged report.

## Is a Codex call's `thread_id` the conversation that `onod` knows?

A fifth round, the same day: one Codex 0.180.0 TUI with `--no-daemon`, in a private Rex server. The hooks were the
installed `ono hook` entries, with `ONO_SOCKET` pointed at a throwaway listener in place of `onod`; the user's other
hooks were turned off for this run with `-c hooks.state`. A tee in front of `ono mcp` logged a hash of each id in a
call's `_meta`. "The hook's id" below is `session_id`, the only conversation id in what these hooks were given. The
calls' `threadId` and `x-codex-turn-metadata.thread_id` were equal every time.

| Step | Hooks before the next prompt | Hooks with the prompt | Hook's id = call's `thread_id`? |
|---|---|---|---|
| first prompt, main agent | (none at launch) | `SessionStart` (`startup`), `UserPromptSubmit` | **yes** |
| its subagent | | `SubagentStart`, `UserPromptSubmit`, `SubagentStop`, all with `agent_id` | **no**: the main agent's id; the call has its own |
| `/fork` | none | `SessionStart` (`fork`), `UserPromptSubmit`, a new id | **yes** |
| `/new` | none | `SessionStart` (`startup`), `UserPromptSubmit`, a new id | **yes** |
| back to the first thread with `/resume` | none | `UserPromptSubmit` only, the first id | **yes** |

- **`session_id` is not always the thread.** A subagent's hooks and calls carry the main agent's `session_id` and a
  `thread_id` of its own. So the rule has to compare the call's **`thread_id`** with the hook's id. Comparing the
  call's `session_id` would let every subagent pass.
- **Changing threads is silent.** `/fork`, `/new` and `/resume` sent no hook by themselves. `onod` hears of the new
  conversation with its first prompt, which came before the call each time. So "the conversation that `onod` knows"
  has to follow `UserPromptSubmit`, not only `SessionStart`: after `/resume` there was no `SessionStart`.
- **A hook of a subagent has to be left out** when `onod` notes the conversation. It has the same `session_id`, and
  `agent_id` marks it.
- `/new` says `startup` as its source, not `clear`.

**Not run:** `/clear`, `codex resume` from the command line, switching to a thread that is still working, moving
among agent threads with the agent command center, a side chat, a turn that no prompt opens, and a real `onod`. A
thread that goes on working after the TUI has left it would call with an id that is no longer the latest, and be
refused (inferred).

## Codex: hooks, a resume and the shell tool against the caller check

A sixth round, the same day: Codex 0.180.0 in a tab with `--no-daemon`, `SHELL=/bin/zsh`, macOS, a private Rex server,
and the real `started_by` and `session_of` behind a throwaway listener. The hooks ran the real `ono hook`. They were
given on the command line and trusted for these runs only (`-c hooks.state.…trusted_hash`); the user's hooks were off.

### a. A hook's parent chain

A Codex hook's `command` is a string, run as `$SHELL -lc`. **There is no exec form** (no `args`; read in the source).
The same for `SessionStart` and `UserPromptSubmit`, with the native binary and with npm's launcher.

| Hook command | Chain above `ono` | `started_by` accepts? |
|---|---|---|
| `ono hook …`, the form `ono hooks install` writes | `codex` | **yes** |
| `ono hook … 2>/dev/null` | `codex` | **yes** |
| `exec ono hook … 2>/dev/null` | `codex` | **yes** |
| `ono hook … \|\| true` | `zsh`, `codex` | **no** |
| `ono hook …; true` | `zsh`, `codex` | **no** |

`session_of` accepted all five. npm's launcher left no `node` in the chain.

- The shell is the user's, so what is replaced by its last command depends on it. Claude Code's `sh` kept a shell for a
  redirect, which `zsh` does not. Other shells were not run. `exec ono hook …` says it outright.
- Codex trusts a hook by a hash of its definition. A changed command has to be trusted again by the person.

### b. `codex resume <id>` from the command line

| | |
|---|---|
| hooks before a prompt | none |
| `source` of `SessionStart` | `resume` |
| the id unchanged? | **yes**, in `SessionStart` and `UserPromptSubmit` |
| chains | as in a |

### c. The model's shell tool

`-s workspace-write -a never`, so no command could leave the sandbox. `ONO_SOCKET` was set in the shell.

| Sandbox | reaches `ONO_SOCKET`? | reaches `onod`'s real socket? (connect and close) |
|---|---|---|
| `workspace-write`, network off (the default) | **no** (`Operation not permitted`) | **no** |
| `workspace-write`, `network_access=true` | **yes** | **yes** |

So in the default sandbox neither `exec ono hook` nor `exec ono mcp` gets as far as the check. With network access:

| Run by the shell tool | Chain above `ono` | `started_by` accepts? |
|---|---|---|
| `exec ono hook … </dev/null` | `codex` | **yes** |
| `ono hook … </dev/null` | `codex` | **yes** |
| `true; ono hook … </dev/null` | `codex` | **yes** |
| `exec ono mcp < <(cat request.jsonl; sleep 2)`, a hand-written `report_status` | `codex` | **yes** |

**No `exec` is needed with Codex:** `zsh` replaces itself with the last command of what it is given. With network access,
any command of the model that ends in the call passes. The default sandbox is what keeps the model's shell out, not the
caller check. Hooks and MCP servers are not under that sandbox, since theirs connected.

The first time, the model declined to run the commands as unfamiliar programs, and ran them once told what they were.

**Not run:** `read-only` and `danger-full-access`, a command that is let out of the sandbox by an approval (it should
behave as with network access, inferred), a subagent's shell, other shells, Linux, and a real `onod`.

## Claude Code's Bash sandbox and `onod`'s socket

A seventh round, 2026-12-30 to 31: Claude Code 2.1.358 in its terminal UI, macOS, Haiku, a private Rex server.
`sandbox: {enabled: true, failIfUnavailable: true}` was given in `--settings`; the user's settings were left out.
`ONO_SOCKET` pointed at a throwaway listener, and the Bash probe connected to it and closed without sending.

| Question | Answer |
|---|---|
| does a Bash command reach `ONO_SOCKET` by default? | **no** (`Operation not permitted`) |
| from a `general-purpose` subagent? | **no** |
| does `ono mcp`, as an MCP server, still reach it? | **yes** |
| does `ono hook`, as a `PreToolUse` hook, still reach it? | **yes** |
| can the model get a command out with `dangerouslyDisableSandbox`? | **yes** (below) |
| does `allowUnsandboxedCommands: false` stop that? | **yes** |

- With the default settings, a command with `dangerouslyDisableSandbox` asked the person (the prompt says
  "unsandboxed") and, approved, connected. **With a `permissions.allow` rule that matches the command, it left the
  sandbox and connected with no prompt at all.**
- With `allowUnsandboxedCommands: false` the flag did nothing: both commands stayed in the sandbox, the allowed one
  too, and neither connected.
- The sandbox does not turn on auto-allow by itself: sandboxed commands still asked for permission in manual mode
  (`autoAllowBashIfSandboxed` was not set).

So the sandbox keeps the model's shell from the socket as Codex's does, if `allowUnsandboxedCommands` is `false`.
Without that, whatever the person, a rule or a permission mode approves gets out.

### What ordinary work breaks

Run as one script in the sandbox, in a linked git worktree.

| Work | Works? |
|---|---|
| `git status`, `git commit` (the shared `.git` is outside the worktree) | **yes** |
| `cargo build -p ono` (dependencies already fetched) | **yes** |
| writing to `$TMPDIR` | **yes** |
| writing outside the folder | **no** |
| `git ls-remote` over HTTPS, `curl` | **no** at first: the host is not on the sandbox's list, and the person is asked once the turn ends |
| `ps` | **no** (`/bin/ps: Operation not permitted`) |
| `pgrep` | **no** (`sysmond service not found`) |
| binding a Unix socket, also under `$TMPDIR` | **no** |
| `cargo test -p onod --lib caller::` | **no**: five tests fail, at least one of them where it waits for `pgrep` |

So this repository's own tests of `onod` would not pass in that sandbox. An agent that works on it would have to be
let out for them, which `allowUnsandboxedCommands: false` rules out unless the commands are excluded.

**Not run:** `excludedCommands` (and whether the agent can add to it), `network.allowUnixSockets`, auto mode and
`bypassPermissions`, a network host once it is allowed, `git` over SSH, `gh`, fetching crates, Linux, and a
project's own settings beside the ones given in `--settings`.
