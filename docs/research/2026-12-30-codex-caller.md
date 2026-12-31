# Can `onod` tell which Codex agent calls through `ono mcp`?

2026-12-30, macOS 27.2, codex 0.180.0, Rex 1.1.0-preview.4, `ono` built from c95ed6c. A probe for
[RFD 0017](../rfds/RFD0017-role-inbox.md), section 3. No product code was changed.

## Answer

**Yes for the main agent of a Codex that runs in a tab with `--no-daemon`**, with the rule of `caller.rs` as it is.
Today it is refused only because `report::whose` refuses the harness. Telling its subagents apart is **not shown**
here, and the check may not stop the agent's own shell (see below).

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
2. Refuse subagents and the approval reviewer. A subagent has a second server, also a child of the tab's `codex`
   ([earlier probe](2026-12-29-report-status-probes.md)), so ancestry accepts it. `ono mcp` passes on only the
   *names* of `_meta` keys today; it would have to read `thread_source` in `x-codex-turn-metadata` and refuse all
   but the main agent's. The session files of this run say `user` for the main thread and `guardian_review` for the
   reviewer. What the main agent's `_meta` says at a call was not recorded: probe that first, and fail closed.
3. `ono` gives the server `env_vars = ["ONO_SOCKET"]`, at launch or in Codex's configuration.
4. `onod` launches Codex with `--no-daemon`, or such a session is refused. Check this for adopted agents too.
5. Say in the RFD that this identifies a process, not a model's intent: the agent's own shell may pass.

Then, per the project's rule, a Spock spec and a drive test.

## Not tried

- A subagent, a nested `codex` run by the agent's shell tool, and an agent that a person started without
  `--no-daemon`.
- A call abandoned by a time limit or by ending the session.
- The `node` fallback of npm's launcher, Linux, remote hosts, adopted agents, other Codex versions and models.

## Side effects

Codex wrote its usual session files, and its configuration and hooks files did not change. The private Rex server,
the second `onod`, the listener, the throwaway Codex and the example program are gone. The rig's folder `/tmp/ocx`
(logs and state of the private servers) is still there.
