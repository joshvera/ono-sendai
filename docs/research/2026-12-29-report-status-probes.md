# `report_status`: probes on the real harnesses

2026-12-29, macOS 27.2, Rex 1.1.0-preview.4, claude 2.1.358, agy 1.6.5, codex 0.180.0, pi 1.10.0.

The design probed: `ono mcp`, a stdio MCP server with one tool `report_status({state, summary})`, started by the harness,
which passes the call to `onod`'s socket, where the caller is identified by process ancestry. The questions are probes 1 to 7
of the review of `specs/report-status.spock` at a2431a1. No product code was written or run. `onod` was not asked to
identify anything.

"Measured" was seen here. "Read" is from source. "Inferred" follows from either but was not run.

## Answers

| Probe | Assumption | claude | agy | codex | pi |
|---|---|---|---|---|---|
| 1 Approval | the tool runs without asking | held in `auto`, **failed in `default`** | **failed** | held | held |
| 2 Ancestry | the server is a child of the tab's agent | held | held | held | held |
| 3 Environment | the server gets `ONO_SOCKET` and can connect | held | held | **failed** (held with `env_vars`) | held |
| 4 Order | the turn is `working` when the call arrives | held in Rex | held in Rex | held in Rex | held in Rex |
| 5 Subagents | their calls cannot be told apart | held (call alone) | **false**, they can | **false**, they can | not probed |
| 6 Per launch | a server can be added beside the user's | held | held (workspace plugin) | held | held (project file) |

**Paste (probe 7), is it exploitable now: no break-out.** ESC, `ESC[201~` and Ctrl+C do not survive Rex's paste.
Bidi overrides do. `blocked.on` is not free text. A worker can still put header-like text and bidi characters into the
`[Supervision: …]` line through its tab label. Details below.

## 7. Paste

### Measured: what Rex delivers

A raw-mode reader in a pane logged every byte. Input was sent with the method and parts of `Driver::send`
(`crates/ono-rex/src/driver.rs`):

```sh
rex api call com.superlogical.terminal.input \
  '{"session_id":S,"block_id":B,"args":{"parts":[{"paste":TEXT},{"key":"enter"}]}}' -s S
```

With bracketed paste on, a sweep of C0, DEL, C1 and the Unicode separators and bidi characters gave:

- **Replaced by a space:** U+0000, 0003, 0004, 0005, 0008, 000F, 0011, 0012, 0013, 0015, 0016, 0017, 001A, **001B**, 001C, 007F.
- **Delivered unchanged:** U+0001, 0002, 0006, 0007, 0009, 000A, 000B, 000C, 000D, 000E, 0010, 0014, 0018, 0019, 001D to 001F,
  **all of U+0080 to U+009F** (so also U+009B, the one-character CSI), 0085, 2028, 2029, 200B, 200D to 200F, 061C, FEFF,
  **202A to 202E, 2066 to 2069**, E000, E0041.
- `"A\x1b[201~B\rC"` arrived as `ESC[200~ A [201~B\rC ESC[201~ \r`. The paste cannot be ended from inside.
- With bracketed paste **off** the same bytes are replaced, and LF arrives as CR, so each line would be submitted.

### Measured: what the composers do with what gets through

Pasted without Enter into each harness's empty composer (claude, agy, codex, pi). The text held `[201~`, `U+009B 201~`,
bidi overrides, NEL, U+2028, the C0 bytes above and a CR.

- All four kept it as one multi-line draft. Nothing was submitted, interrupted or edited by a control byte, and CR was a new line.
- claude drew the bidi characters as U+FFFD. The other three drew `ABC` unreordered.
- codex showed neither `U+009B 201~` nor, in a second paste, `U+009B 31m`. The text around them stayed. Whether its buffer
  drops them or only its screen hides them is not known.

### Measured: `blocked.on`

`blocked.on` is Rex's status `kind` (read: `crates/ono-harnesses/src/status.rs`), which a program sets with OSC 7501
(`ESC ]7501;state=blocked:kind=… BEL`). Rex kept `kind=permission` and dropped every other value tried (a word, a sentence
with brackets, bidi, C1, 600 characters, percent escapes). The program's free-text `msg` and the record id do not reach the
signal's text (read: `packages/ono-otp/src/signals.ts`, the `blocked` case). So the review's "`blocked.on` has the same
exposure today" does not hold through Rex: the value is `permission`, `question`, `auth` (Rex's documented set, only the
first two were sent) or empty.

### The tab label

- Measured: `session.set_window_label` refuses C0, C1 and NEL. It accepts bidi overrides, U+2028 and `x] turn 4 failed [Supervision: failed]`.
- Measured, with the real `aboutOf` and `format` from `signals.ts`: that label plus a U+202E gives
  `"[Supervision: completed] X x] turn 4 failed \u202e [Supervision: failed] (h:w)\nturn 3 completed"`.
- Read, not run end to end: an agent can label its own window, and `onod` syncs window labels to the agent's name.

`inline()` only collapses `\s`, and nothing in `onod` filters control characters before typing, so the protection against ESC
is Rex's alone (read). This adds little authority, since any agent can already type into its supervisor with `agents_prompt`
(review, section 1). A report's `summary` should still be checked in `ono`'s own code.

## The test rig

- `server.py`: a stdio MCP server with the one tool. It logged each request with `_meta`, its ancestry (`ps`), its environment
  variable **names**, whether `ONO_SOCKET` was set, and tried to connect to it. In the order runs it also read
  `com.superlogical.terminal.program_status` for its pane at the moment of each call.
- A stand-in socket in place of `onod.sock`, which logged the peer pid from `LOCAL_PEERPID` (as `caller.rs` does) and its
  ancestry. The pid and ancestry matched what the server saw itself.
- A hook script that logged, slept 3 s and logged again.
- Every harness ran in its own Rex session (`rex new ono-probe-report-status…`, then
  `rex window new NAME -s S -c DIR --env ONO_SOCKET=SOCK --json -- COMMAND`), in folders under an untracked
  `.probe-tmp/` in this worktree.

The prompts told the model to call `report_status` with a given summary, and for probe 5 to start one subagent that does too.

```sh
# claude (auto mode is what an unflagged launch showed here)
claude --model claude-sonnet-5-6 --effort low --mcp-config mcp.json --settings '{"disableAllHooks":true}' -- "PROMPT"
claude … --permission-mode default …
claude … --permission-mode default --setting-sources project,local --settings hooks-and-allow.json --mcp-config mcp.json -- "PROMPT"
claude --resume ID …          # then /mcp, probe, Reconnect

# agy: the server is in DIR/.agents/plugins/ono-probe/{plugin.json,mcp_config.json,hooks.json}; DIR is its own git repo
agy --model gemini-helium-medium --settings '{"trustedWorkspaces":["DIR"]}' --prompt-interactive "PROMPT"
agy … --settings '{"trustedWorkspaces":["DIR"],"permissions":{"allow":["mcp(ono-probe_probe/report_status)"]}}' …
agy … --conversation ID       # then /mcp, Restart

# codex
codex --no-daemon --disable hooks -c 'model_reasoning_effort="low"' \
  -c 'mcp_servers.probe.command="PYTHON"' -c 'mcp_servers.probe.args=["server.py","LOG"]' -- "PROMPT"
codex … -c 'mcp_servers.probe.env_vars=["ONO_SOCKET"]' …
codex --no-daemon --disable hooks resume -c … ID

# pi: the server is in DIR/.pi/mcp.json
pi --approve --no-extensions -e builtin:mcp --thinking low -- "PROMPT"
pi --approve --no-extensions -e builtin:mcp --continue      # then /mcp, probe, Reconnect
```

## 1. Approval (measured)

- **claude:** `auto` mode called it without asking. `--permission-mode default` showed "Do you want to proceed?".
  `{"permissions":{"allow":["mcp__probe__report_status"]}}` in `--settings` removed the question, and no `PermissionRequest` hook fired.
- **agy:** its default `auto` mode asked ("Allow calling this tool?"). The allow rule
  `mcp(ono-probe_probe/report_status)` removed it. The name is `<plugin>_<server>`. A server added with `agy mcp add` would
  presumably be `<server>/report_status` (inferred).
- **codex:** no question, with this user's `approval_policy = "on-request"`, `approvals_reviewer = "guardian_subagent"`,
  `sandbox_mode = "workspace-write"`. Not known: whether the reviewer subagent judged the call, or another setting would ask.
- **pi:** no question.

## 2. Ancestry (measured)

| | start | resume | reconnect | chain |
|---|---|---|---|---|
| claude | yes | yes | yes | server, `claude`, rex |
| agy | yes | yes (started only when `/mcp` was opened) | yes | server, `agy`, rex |
| codex `--no-daemon` | yes | yes | not run | server, `codex`, rex |
| pi | yes | yes | yes | server, pi, rex |

Two things matter to a rule that compares program names (`is_nested`, and the review's "nearest agent is the session's own harness"):

- **pi is `node`.** `proc_pidpath` of the pi process gives `…/node/24.11.1/bin/node`, although `ps` calls it `pi`.
- **A running `agy` can be `agy.<digits>.old`.** Several agy processes on this machine reported
  `~/.local/bin/agy.1798515255952779000.old`, the previous binary after a self-update. Inferred: a new `agy` started in
  such a session's shell does not match by name, so `is_nested` would take its hooks for the tab's own.

pi also showed the other case the review names. With no direct tool (see 6), its model wrote a shell script that started
`server.py` itself and called the tool: chain server, `python3`, `bash`, pi. Ancestry alone would credit that to the session.

## 3. Environment and sandbox (measured)

- **claude, agy, pi:** the server inherited the whole environment of the tab, `ONO_SOCKET` included, and connected.
- **codex:** the server got only `HOME LANG LOGNAME PATH SHELL TERM TMPDIR USER __CF_USER_TEXT_ENCODING`. With
  `env_vars=["ONO_SOCKET"]` it got that too and connected. Since `HOME` passes, a fallback to the default socket path, as
  `ono hook` has, would also find `onod` (inferred).
- **codex sandbox:** `sandbox_check(pid)` was 0 for both of its MCP servers and 1 for a `sandbox-exec` control. The stand-in
  socket was under `/private/tmp`, not where `onod.sock` is.

## 4. Order

The turn opens in `onod` from the agent's status as Rex reports it, not from the prompt hook (read:
`crates/ono-harnesses/src/status.rs`).

- Measured: at the moment of the call Rex's record for the pane said `working` for claude, agy, codex and pi.
  One first turn each. claude searched for the deferred tool before calling it, so its call was not strictly the first action.
- Not measured: `onod` itself. It has to catch up with Rex before it takes the open turn, as the review proposes
  (`CATCH_UP_MS`, 300 ms), and what it does when that times out is a design matter.
- Measured besides: claude's `UserPromptSubmit` and agy's `PreInvocation` hooks ran to their end (3 s) before the model went on.
  claude also fired `UserPromptSubmit` for the turn that a finished background subagent opened.

## 5. Subagents (measured)

| | server process | what the `tools/call` says |
|---|---|---|
| claude | the same one | `_meta` has only `claudecode/toolUseId` and `progressToken` |
| agy | the same one | `antigravity.google/conversation_id`, `root_conversation_id`, and `parent_conversation_id` for the subagent |
| codex | **a second one**, also a child of `codex` | `threadId` differs; `x-codex-turn-metadata` has `thread_source: "subagent"`, `parent_thread_id`, `subagent_kind: "thread_spawn"` |

For claude, the `PreToolUse` hook of a subagent's call carried `agent_id` and the same tool use id as the call's `_meta`, so
the two can be matched. `ono` has no `PreToolUse` hook installed. pi: not probed.

## 6. Per-launch configuration (measured)

- **claude:** `--mcp-config` adds. `/mcp` listed the user's `ono` server and the rest beside `probe`.
- **agy:** no flag. A plugin in the workspace's `.agents/plugins/` was loaded beside the global `ono` server. That is per folder,
  not per launch.
- **codex:** `-c mcp_servers.…` still works in 0.180.0 and adds: `/mcp` listed `ono` and the others beside `probe`. It warned
  that `-c` is deprecated for `model_reasoning_effort`, which `ono` also passes this way.
- **pi:** `.pi/mcp.json` in the folder, with `--approve` for that run, adds to the global servers. `--no-extensions` also turns
  MCP off (`-e builtin:mcp` brings it back). With the default `exposure` (`codemode`) the model did not find the tool;
  `"exposure": "direct"` made it an ordinary tool.

## Also seen, relevant to "nothing makes a worker call the tool"

- agy told to make this its first action guessed the server name `probe`, got `tool report_status is not enabled for server
  probe`, and gave up (one run). With the full name `ono-probe_probe/report_status` it worked. An assignment line should
  give the exact name.
- agy read the tool's schema from `~/.gemini/antigravity-cli/mcp/<server>/` before calling. claude fetched the tool with its
  tool search first.

## Not measured

- `onod`'s own `agent_of` against any of these processes, and a nested agent of another harness calling the tool.
- agy attached to a shared server (`agy server`), where the MCP server may not be the tab's child. Not run, because other
  agy launches on this machine could have attached to a server started for the probe.
- Codex's daemon, adopted agents, codex reconnect, other permission modes and models, remote hosts, other Rex versions.
- Submitting a hostile paste, so what the model receives of it.
- The order for later turns, and for turns that nobody typed (except the one claude case above).

## Side effects

The harnesses wrote their usual transcripts and history for these runs. The user's global agy hooks ran in the agy tabs and
`onod` refused them ("runs in no tab of a session"). claude's, codex's and pi's `ono` hooks were off. agy's tool-schema folder
for the test server was removed. The three Rex sessions, the folders and the stand-in socket's process are gone. `onod`, Rex
and other agents were not touched.

No harness configuration file was edited by hand, but **one answer to a dialog stayed**. The run with
`--setting-sources project,local` asked whether to allow external `CLAUDE.md` imports, and the probe answered No. claude
saved that for the whole repository: the `ono-sendai` entry in `~/.claude.json` now has
`hasClaudeMdExternalIncludesApproved: false` and `hasClaudeMdExternalIncludesWarningShown: true`. The repository has no
`CLAUDE.md` or `.claude/rules` of its own, so nothing should load differently today (inferred). A later `CLAUDE.md` there with
an import from outside would be left out without a question until those two keys are removed.

## Lane 0 of RFD 0013

2026-12-30, claude 2.1.358, agy 1.6.6, Rex 1.1.0-preview.4, the installed `ono` 0.1.0 (built 2026-12-29 08:54). The four
questions are those of [RFD 0013](../rfds/RFD0013-report-status.md), section 8. No product code was written.

**One result contradicts the RFD.** Section 5 says that `agy` takes the permission with `--settings`, the same way as
Claude Code. It does take it, but `permissions` there **replaces** the user's rules. The RFD is not changed, since what to do
instead is a design choice (see 3).

| | Question | claude | agy |
|---|---|---|---|
| 1 | What a call that is abandoned gets | `notifications/cancelled` | `notifications/cancelled` |
| 2 | Both flags, at start and with `--resume` | work, and the user's servers and rules stay | |
| 3a | `permissions.allow` in `--settings` | adds | **replaces** |
| 3b | `mcp(onoreport/report_status)` for a server outside a plugin | | works, except in `strict` |
| 3c | `mcpServers` in `--settings` | | **no: `agy` does not start** |
| 4 | `onod` has the right turn open at the call | in every case run | in every case run |

### Rig

- A Rex server of its own (`rex server run`, started with an empty environment) and an `onod` of its own
  (`ono daemon run --rex SOCK --state DIR`), linked to no worker. Each tab got `ONO_SOCKET` for that `onod`, so the harness's
  `ono` hooks went to it and not to the one in use. The tabs ran the harness directly (`--shell=none`). `onod` took each for an
  agent that a person started.
- A throwaway stdio server `onoreport` with the one tool. It logged every message and signal, held its answer when the summary
  said `sleep=N`, and at each call read `onod`'s session file for its tab, seven times over 2.5 s.

```sh
claude --model claude-sonnet-5-6 --effort low --permission-mode default [--resume ID] \
  --mcp-config '{"mcpServers":{"onoreport":{"command":"PYTHON","args":["server.py","LOG","ONOD_STATE"]}}}' \
  --settings '{"permissions":{"allow":["mcp__onoreport__report_status"]}}' [-- PROMPT]

# agy: the server is in DIR/.agents/mcp_config.json, and DIR is its own git repository
agy --model gemini-helium-medium [--mode accept-edits] [--prompt-interactive PROMPT] \
  --settings '{"trustedWorkspaces":["DIR"],"permissions":{"allow":["mcp(onoreport/report_status)"]}}'
```

### 1. An abandoned call (measured)

A call was held open and the key was sent into the tab.

| | Esc | Ctrl+C |
|---|---|---|
| claude | `notifications/cancelled`, `AbortError: user-cancel`, 36 ms | the same, 46 ms |
| agy | `notifications/cancelled`, `context canceled`, 44 ms | the same, 89 ms |

The server's input stayed open, and in Claude Code the next call worked on the same process. So what RFD 0013 assumes under
"One connection for each call" holds for these two keys. `onod` stops a turn with Esc (`Driver::escape`).

### 2. Claude Code's two flags (measured)

At the start and with `--resume`, in `--permission-mode default`:

- `report_status` ran without a question.
- `/mcp` listed 22 servers: `onoreport` and the user's 21. After the resume the list could not be scrolled to its end. It had
  the same count and first entries, and the call reached `onoreport`.
- `/permissions` showed all 27 allow rules and 3 deny rules of the user's `settings.json`, and ours.
- A command that the user's rules allow (`uv --version`) ran without a question. One that they do not (`touch`) asked, at the
  start. It was not repeated after the resume.

### 3. agy's `--settings` (measured)

**`permissions` replaces.** `/permissions`, Global, showed 98 allow rules without the flag and 1 with it (ours). The same
command, which the user's rules allow (`command(python3)`), in `--mode accept-edits`:

| Started with | the allowed command | `touch`, which no rule allows |
|---|---|---|
| no `permissions` in `--settings` | ran | asked |
| `permissions.allow` with our rule only | **asked** | not run |

So a worker started that way would ask for everything its user has allowed. The user has no deny rules in `agy`, so whether
those are dropped too was not measured. It should be expected.

**The rule's name is `mcp(onoreport/report_status)`** for a server outside a plugin. It was in the workspace's
`.agents/mcp_config.json`. A server in the global file was not tried, since that is the user's file; the user's own rules for
the global server `ono` have the same form (`mcp(ono/agents_get)`). In the default mode the call ran without a question with
the rule, and asked without it. **With `"toolPermission":"strict"` it asked in spite of the rule**, and so did the user's
allowed command without any flag rule.

**`mcpServers` is refused:** `Error: --settings: unknown setting "mcpServers"`, and `agy` does not start. So the server needs
the entry that section 5 names as the other way.

**What this leaves open for section 5.** The permission needs another way too:

| Way | For | Against |
|---|---|---|
| `ono hooks install` adds the one rule to `permissions.allow` in `agy`'s `settings.json`, beside the server entry | no rule of the user's is replaced; `onod` passes no `--settings` | every `agy` of the user gets the rule; `onod` and `doctor` have to check it |
| `onod` reads the user's rules at each start and passes them all, and ours | nothing more is written | a running session does not get the user's later rules; if `agy` saves a "Persist to settings.json" answer from its own list, it may write ours into the user's file (not measured) |

The first is the smaller risk. It is not measured: it needs a change to the user's file.

### 4. `onod`'s view at the call (measured)

| The call | claude | agy |
|---|---|---|
| first turn, typed | open | open |
| first turn, from a launch prompt | open (with `--resume`) | open |
| a later turn | a new turn, open | a new turn, open |
| after a rest, when the job ends | the turn that rested | the turn that rested |
| a prompt typed during a rest | a new turn | **the turn that rested** |
| after that prompt, when the job ends | a new turn | not run |

At the first read after each call of the table, within 0.1 s of it, the turn was open and published, Rex's record said `Working`, and
there was no `doubt` and no `went_on`. So none of these calls would have been refused by steps 2 or 3 of section 2. The shared
turn of `agy` is the limit that section 2 already states.

**What this is not.** The sessions were ones that `onod` found, not ones that it opened, and no worker had them. The stub read
what `onod` had saved; it did not run the `catch_up` and `checked_read` of step 1. `onod` refused one `SessionStart` hook of
Claude Code, sent 250 ms before it had found the tab, which an opened tab does not risk in this way.

### Also seen, for lane 3

- The server was a direct child of `claude` and of `agy`, also after the resume, as the rule of section 1 needs.
- Claude Code and `agy` both send `server/discover` (protocol `2026-07-28`) before `initialize`. Both went on to `initialize`
  after the answer "method not found".
- When Claude Code quits, the server gets SIGINT and 0.1 s later SIGTERM. When `agy` quits, its input ends.
- `agy` loads a server from the workspace's `.agents/mcp_config.json`, which the earlier probe did with a plugin.
- `agy`'s default mode ran `touch` with no rule for it, also with `"toolPermission":"request-review"` in `--settings`.

### Not measured

- Other ways to abandon a call than Esc and Ctrl+C: a time limit of the harness, `/clear`, a rewind.
- Claude Code's other permission modes with the rule, and a policy that forbids servers from the command line.
- `agy` with a server in the global file, with `--conversation`, or on a shared server (`agy server status` said inactive).
- Step 1 of section 2 itself, and a tab that `onod` opened.

### Side effects

- `agy` kept the stub's tool schema in `~/.gemini/antigravity-cli/mcp/onoreport/`. It is still there, since no file under
  `~/.gemini` was to be changed by hand.
- Two `agy` sessions called `hosts_list` of the user's `ono` server, which only reads.
- No dialog was answered with anything but Esc. The `ono-sendai` entries in `~/.claude.json` and the harnesses' settings files
  are as before, except `agy`'s `settings.json`, which was written at 06:16:45, two minutes before the first `agy` of these
  probes. It has no probe folder or rule.
- The harnesses wrote their usual transcripts. The Rex server, `onod`, the tabs and the probe folders are gone.
