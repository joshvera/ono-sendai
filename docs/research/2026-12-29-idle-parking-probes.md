# What a close and a resume keep, for idle parking

Measured on 2026-12-29 on macOS with Claude Code 2.1.358 (and 2.1.357 for the version change), Rex 1.1.0-preview.4 (API
revision 69) and Codex 0.180.0. It covers the unmeasured assumptions in findings H3, H4 and M1 of the review of
the first version of `specs/idle-parking.spock`. Times are UTC. One run of each case, unless it says otherwise. **Section 6 and the part on
transcripts in section 2 were added on 2026-12-30**, with a setup of their own. Section 7 is of the same day, from real transcripts. So is section 8, with
the rig of the end-to-end tests.

**Everything ran apart from the user's setup:** a private Rex server, a private `HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, and a
stand-in model service on `127.0.0.1` that recorded each request. No real model answered, and `onod` and the ono daemon were not
involved. The user's Rex server was only read, for section 5: its API description, its client list, and the view and size of the
probing session's own pane. Claude Code used a dummy API key with `DISABLE_TELEMETRY=1`, so subscription behaviour and feature
flags are not covered by sections 1 to 5. Section 6 is about them.

## Results

| Question | Answer |
|---|---|
| Are Claude's crons and wakeups in the `Stop` hook's `session_crons`? | Yes, both, if the cron is not `durable` |
| A `durable` cron? | **Never listed**, although it fires |
| Cron after close and `--resume` | Restored and fires without a prompt. Missed runs are not made up |
| One-shot cron whose time passed while closed | Dropped, if not `durable`. A `durable` one **starts a turn at resume** |
| Wakeup (`ScheduleWakeup`, in `/loop` or not) after close and `--resume` | **Lost** |
| Model and effort changed in the tab, resumed with ono's flags | **Reverted** to the flags |
| Permission mode (`acceptEdits`) | Kept |
| Directory added with `/add-dir` | **Lost** |
| Permission granted "during this session" | **Lost** |
| Do `/model`, `/effort`, `/add-dir` and such a permission show in the transcript? | Yes, each has an entry |
| MCP server from the configuration, on or turned off with `/mcp` | Kept that way |
| Mods: from `CLAUDE_CODE_PLUGIN_DIRS`, or written in the session | Load again. Timers and plain `$.state` are lost |
| Resume stops on a question | Folder trust removed: yes. Version or API key change: no. **A large, old conversation on a subscription: yes, in two cases** (section 6) |
| An idle tab that stays open for an hour | **From 200,000 tokens Claude Code compacts it at minute 54.** Rex keeps saying `done`, and a later resume asks nothing (section 6) |
| `block.close` on a tab that was moved, hidden by ⌘W or already closed | `not_found`, the same in all three |
| Closing one pane of a split | The neighbour's program goes on |
| Codex effort on a plain resume | Kept, also one changed in the tab |
| Can Rex guarantee that parking never closes a focused or typed-into tab? | **No** |

## Method

Scripts and raw captures are in the scratchpad of the session that ran this, which a reboot can clear:
`/private/tmp/claude-501/s/206507877490/scratchpad/rig`. What matters of them is here.

```sh
# The private Rex server. RIG is the rig's folder.
env -i HOME=$RIG/home PATH=/usr/bin:/bin:/usr/sbin:/sbin SHELL=/bin/zsh TERM=xterm-256color LANG=en_US.UTF-8 \
  rex server run --listen unix://$RIG/rx.sock --state-dir $RIG/rexstate --config $RIG/empty.lua --restore=false
R="rex -S unix://$RIG/rx.sock --autostart=false"   # with REX_SERVER, REX_BLOCK and ONO_SOCKET unset
$R new probe --json

# A Claude tab. LAUNCH is `--session-id ID` at first and `--resume ID` later.
$R window new NAME -s SESSION --focus=false --shell=none --keep-open -c $RIG/work/X --json \
  --env HOME=$RIG/home --env CLAUDE_CONFIG_DIR=$RIG/cfg --env ANTHROPIC_API_KEY=DUMMY \
  --env DISABLE_AUTOUPDATER=1 --env DISABLE_TELEMETRY=1 --env DISABLE_ERROR_REPORTING=1 \
  -- ~/.local/share/claude/versions/2.1.358 LAUNCH --model haiku [--effort low] [-- PROMPT]

$R send -b BLOCK -- TEXT; $R send-key -b BLOCK enter      # typing
$R block close BLOCK                                      # the close; it calls block.close, as onod does
```

`cfg/settings.json` had `env.ANTHROPIC_BASE_URL`, a command hook that appended its payload to a file for `SessionStart`,
`UserPromptSubmit`, `Stop`, `StopFailure`, `SessionEnd`, `PermissionRequest` and `Notification`, and
`permissions: {defaultMode: "default", allow: ["CronCreate","CronList","CronDelete","ScheduleWakeup","ToolSearch", …]}`.
`cfg/.claude.json` marked onboarding done and each work folder trusted. Auto mode cannot be used with a stand-in: its safety check
needs the real service. `Read` was taken off the allow list for the added-directory check.

The stand-in answers a prompt that holds `PROBE[[{"name": TOOL, "input": {…}}, …]]PROBE` with those tool calls, one after the other,
and then `ok`. Any other prompt gets `ok`.

ono passes Claude Code `--session-id` or `--resume`, `--model`, `--effort`, `--autocompact` (orchestrators) and the prompt
(`crates/ono-harnesses/src/claude.rs`). It passes no `--permission-mode`, `--add-dir`, `--mcp-config` or `--plugin-dir`.

## 1. Crons and wakeups

```text
PROBE[[{"name":"ToolSearch","input":{"query":"select:CronCreate,CronList"}},
       {"name":"CronCreate","input":{"cron":"*/1 * * * *","prompt":"CRONFIRE-A","recurring":true}}]]PROBE
PROBE[[{"name":"ScheduleWakeup","input":{"delaySeconds":240,"reason":"probe wakeup","prompt":"WAKEFIRE-B","noop":false}}]]PROBE
/loop PROBE[[{"name":"ScheduleWakeup","input":{"delaySeconds":150,"reason":"probe loop","prompt":"/loop WAKEFIRE-H","noop":false}}]]PROBE
```

The `session_crons` of the `Stop` payload, for the first two (the rest of the payload left out):

```json
"session_crons": [{"id":"5a5af21e","schedule":"*/1 * * * *","recurring":true,"prompt":"CRONFIRE-A","next_fire_at":1798558450588.5066}]
"session_crons": [{"id":"8d371c1b","schedule":"38 9 * * *","recurring":false,"prompt":"WAKEFIRE-B","loop":true,"next_fire_at":1798558680000}]
```

A wakeup is a one-shot entry with `loop: true`, also outside `/loop`. A fire sends an ordinary `UserPromptSubmit` with the
prompt. The `SessionStart` of a resume has no `session_crons`; its keys are `session_id`, `transcript_path`, `cwd`,
`hook_event_name`, `source`, `seconds_since_last_response`, `context_tokens`, `prompt_cache_likely_expired` and
`estimated_cache_write_usd`. So nothing reports a restored cron until the next `Stop`.

### Crons

Resumes had no prompt.

| Case | Closed, resumed | What happened |
|---|---|---|
| Every minute | 15:35:11, 15:37:32 | fired at 15:38:11 and 15:39:10, listed with the same id. No run at the resume for 15:36 and 15:37 |
| The same, closed again | 15:39:27, 15:47:11 | fired at 15:48:10 and 15:49:10, no burst |
| One-shot, due 15:45 | 15:39:35, 15:42:05 | fired at 15:45:00 |
| One-shot, due 15:41 | 15:39:35, 15:42:05 | never fired; the next `Stop` had `[]` |
| Yearly, started on 2.1.357, resumed on 2.1.358 | | listed again |

### Wakeups

| Call | The tab | Due | What happened |
|---|---|---|---|
| outside `/loop` | open, untouched | 15:49:00 | fired at 15:49:00 |
| in `/loop` | open, untouched | 15:44:00 | fired at 15:44:00 |
| outside `/loop`, two runs | open, Esc pressed while idle | 15:41, 16:13 | did not fire. In the second run the next `Stop` had `[]` |
| outside `/loop` | closed 16:10:07, resumed 16:10:08 | 16:14:00 | did not fire; `[]` at 16:10:16 |
| outside `/loop` | closed 16:10:07, resumed 16:12:00 | 16:12:00 | did not fire; `[]` |
| in `/loop` | closed 15:42:45, resumed at once | 15:46:00 | did not fire; `[]` |

**Esc in an idle tab cancels the wakeup and runs no hook**, so the last `Stop` still lists it. It did not cancel a cron.
(Two earlier close runs are left out because Esc had been pressed in them.)

### Durable crons

With `"durable": true` the result says `Persisted to .claude/scheduled_tasks.json`, in the working folder:

```json
{"tasks":[{"id":"177c6af7","cron":"49 09 29 12 *","prompt":"DURABLE-MISSED","createdAt":1798559248627,
  "createdBySessionId":"dddddddd-…","createdByPid":16937,"createdByProcStart":"…",
  "createdInProject":"<rig>/work/b","createdUnderSignIn":"none"}]}
```

- **`Stop` said `session_crons: []`** after creating one, and after each time it fired (two tabs, one of them across a resume).
  `CronList` did list it.
- A recurring one fired in the open tab (16:02:24) and after a resume (16:03:24).
- A one-shot, due at 15:49 while closed, resumed at 15:57:58: a turn started at once, with this as its `UserPromptSubmit`.
  It was gone from the file.

```text
The following one-shot scheduled task was missed while Claude was not running. It has already been removed from .claude/scheduled_tasks.json.

Do NOT execute this prompt yet. First use the AskUserQuestion tool to ask whether to run it now. Only execute if the user confirms.
```

## 2. What a resume keeps

### Model and effort

A tab was started with `--model haiku --effort low`, changed with `/model sonnet` and `/effort high`, closed and resumed. The
model and effort below are those of the recorded request.

| Resume | Model, effort |
|---|---|
| with `--model haiku --effort low` | haiku, low: **the flags win** |
| with no flags, after `/model sonnet` and `/effort xhigh` in the tab | sonnet, xhigh |

`/model` and `/effort` save to the user's `settings.json` (`model`, and `modelSettings.<model>.effortLevel`), "as your default for new
sessions". `/model` in a conversation that has turns asks for confirmation first.

Without flags the effort did not come from the conversation: a conversation that ran at `low` by flag resumed at `medium`. The
model usually did come from the conversation (opus and haiku stayed, whatever was saved). But a sonnet conversation **resumed
as haiku when the saved default was haiku**, four times of four, and stayed sonnet with `opus` or nothing saved.

### Mode, directory, MCP, mods

Set in the tab, then closed and resumed with `--model haiku --effort low`:

| Set by | Check after the resume | Result |
|---|---|---|
| Shift+Tab to accept edits | `permission_mode` in the hooks | `acceptEdits`. Also with no flags |
| `/add-dir <rig>/extra`, "Yes, for this session" | a `Read` of a file in it | **`PermissionRequest`**. Before the close the same `Read` ran without one |
| a user-scope stdio server in `.claude.json` | `ToolSearch` for its tool, then a call | offered and callable, before and after |
| `/mcp disable useruser` | the same | `No such tool available`. Stored as `projects.<folder>.disabledMcpServers` |

The test mod had a `session.start` hook, a `prompt.submit` hook that set two `$.state` values, one with `lasts: 'transcript'`,
and a `$.clock.after` of 45 s. It reported over HTTP to the stand-in.

| Mod | After the resume |
|---|---|
| named by `CLAUDE_CODE_PLUGIN_DIRS` in `settings.json` | `session.start` ran again |
| its plain `$.state` value | gone |
| its value with `lasts: 'transcript'` | there |
| its timer, due after the close | never ran. An earlier one, due while the tab was open, did |
| written by Claude in the session (`Skill plugin-authoring`, three `Write`s, "Turn them on") | loaded again, without a question |

A pending mod timer was not in `session_crons`.

### What the transcript says of a choice in the tab

Each command writes two entries of type `user`, the command and its answer:

```json
{"type":"user","message":{"role":"user","content":"<command-name>/model</command-name>\n            <command-message>model</command-message>\n            <command-args>sonnet</command-args>"},"rowSource":"local","promptId":"…"}
{"type":"user","message":{"role":"user","content":"<local-command-stdout>Set model to `Sonnet 5.6` and saved as your default for new sessions</local-command-stdout>"}}
```

| Command | Its answer |
|---|---|
| `/effort high` | `Set effort level to high (saved as your default for new sessions): …` |
| `/add-dir PATH` | `Added \u001b[1mPATH\u001b[22m as a working directory for this session …` |
| `/mcp disable NAME` | `Turned off MCP server "NAME"` |

**A permission for the session.** A `Read` outside the folder asked "1. Yes / 2. Yes, allow reading from PATH during this session /
3. No". After 2 the next `Read` did not ask. After a close and `--resume` it asked again. The entry of the tool result says it:

```json
"permissionDecision": {"decision":"accept","source":"user_temporary","grantScope":"session","reasonCode":"workingDir"}
"permissionDecision": {"decision":"accept","source":"config","reasonType":"rule","ruleSource":"session"}
```

The first is the grant, the second a later use of it.

### Questions at a resume

| Change before the resume | What the tab showed |
|---|---|
| `hasTrustDialogAccepted` set to false | "Trust this folder?" with **"No, exit" selected**. No `SessionStart` hook ran |
| Started on 2.1.357, resumed on 2.1.358, `lastOnboardingVersion` set back | no question |
| Another API key, also approved in the configuration | no question |
| 260,001 context tokens (reported by the stand-in) and transcript timestamps set back 25 hours | no question. `seconds_since_last_response: 90029`, `prompt_cache_likely_expired: true` |
| the same with `CLAUDE_CODE_RESUME_THRESHOLD_MINUTES=1` and `CLAUDE_CODE_RESUME_TOKEN_THRESHOLD=1000` | no question |
| a missed durable one-shot | a turn that is told to ask (above) |

The age was **simulated** by editing the throwaway transcript. In a new configuration a one-time "Make auto mode your default
permission mode?" dialog also appeared, after a first turn, and it takes the keyboard.

**The two rows about size and age do not hold for a subscription.** `DISABLE_TELEMETRY=1` turns off the feature flags that bring those
questions. Section 6 has the runs with the flags.

From the documentation: directories and `--mcp-config` are not restored ([sessions](https://code.claude.com/docs/en/sessions)), and a
`/loop` must be run again after a resume ([scheduled tasks](https://code.claude.com/docs/en/scheduled-tasks)).

## 3. `block.close` in real Rex

A Node client spoke `rex.control.v1` to the private server: one connection for `onod`'s part, one attached to the session for the
app's. ⌘W was **emulated** with `session.close_window` and `undoable_for_secs`, which is what
[⌘W did](2026-12-22-closing-a-tab-in-rex.md). Each pane ran a program that logged its signals.

| Case | Answer to `block.close` |
|---|---|
| closed twice | the second: `not_found: block not found: block:…` |
| moved with `session.transfer_window`, closed with the old session | `not_found`; the tab stayed. With the new session: ok |
| hidden with undo, another client closes it | `not_found`. After `client.undo_close` it was back, and a close was ok |
| hidden, then freed after 3 s | `not_found` before and after |
| program already exited, tab kept | ok |
| last tab of a session | ok, then `not_found` (not `session_not_found`) |
| a connection that had not attached the session | `conflict: stream is not attached to session …` |
| another client moving the tab in a loop, 200 closes with the old session | 76 ok and gone. **124 `not_found` with the tab still open** |

**A close whose answer is lost.** An attached client sent `block.close` and dropped the connection, 25 times for each delay:

| Dropped | Closed |
|---|---|
| as soon as the write had flushed | 6 of 25 |
| 0 ms later (next timer tick) | 24 of 25 |
| 2 ms, 20 ms later | 25 of 25, 25 of 25 |

**A split.** `session.new_split`, horizontal, then `block.close` on the first pane, and in another tab on the second. Both times:
ok; events `session_view_changed` and `block_closed`, no `window_closed`; the window stayed and its layout became the other pane,
full size; the focus moved there if the closed pane had it. Only the closed pane's program got `SIGHUP`. No app displayed the
session, so no `SIGWINCH` was seen and **what the neighbour sees of its new size is not measured**.

## 4. Codex effort on resume

Codex ran with a `config.toml` that named a stand-in provider and `model = "gpt-6.2-sol"` (default effort `low`), and no effort.

```sh
codex --no-daemon --model gpt-6.2-sol -c 'model_reasoning_effort="high"' -- codex-first
codex --no-daemon resume ID
codex --no-daemon resume --model gpt-6.2-sol -c 'model_reasoning_effort="high"' ID
```

| In this order | `reasoning.effort` |
|---|---|
| first start with `high` | high |
| plain resume | high |
| `/model`, "Extra high" for the session | xhigh |
| plain resume | xhigh |
| resume with `high` | high |
| plain resume | high |

So the case that [the earlier note](2026-12-23-model-effort-and-read-receipts.md) left open is settled: a plain resume keeps the
conversation's effort.

## 5. Focus and input in Rex

The question: can parking be sure never to close a tab that has focus, or that a person typed into? **No.** Rex reports neither a
person's focus nor any input, and `block.close` takes no condition.

### What Rex reports

From the API description (`rex api call help.all`, `session.describe_block`):

- **A focus, per session, not per person.** `session.view` has `active_window_id` and each window's `focused_block_id`. It is one
  value that every client shares and writes.
- **Nothing about a client's screen.** A client has `client_id`, `connected_at`, `connection_state`, `info` (kind, platform, name,
  version, label), `principal` and `session_ids`. No field or method says whether its app is in front, or which session or tab it
  shows.
- **No input time.** No method returns one. A terminal block has 15 events, none for input or focus: `bell`, `child_exited`,
  `clipboard_written`, `desktop_notification`, `ports_changed`, `process_changed`, `program_resume_changed`,
  `program_status_changed`, `program_status_removed`, `progress_report`, `pwd_changed`, `selection_copied`, `size_changed`,
  `title_changed` and `url_clicked`.
- **`com.superlogical.terminal.size`** has an `owner` and, per client, the `updated_at` of a size request. Neither is focus or input.
- **`block.close`** takes `session_id`, `block_id` or `window_id`, `keep_last` and `undoable_for_secs`. It has no "only if
  unfocused" and no expected revision, so any check before it can be out of date when it runs.

The real app (Rex 1.0.3-snapshot.2532), read only: it was listed with those fields alone, and it was attached to all six sessions of
the server at once. So "attached" does not say which session a person sees. The probing pane's `owner` was an `ono` client, not the
app.

### What changes it

In the private server, with a client that called itself the app, another for `onod`, one that only listened, and a program in each
pane that turned on focus reporting and logged its input. The view was read 0.7 s after each step. `ESC[I` and `ESC[O` are the
terminal's focus-in and focus-out.

| Step | What the server said | What the program got |
|---|---|---|
| "app" switches window (`session.focus_window`) | `active_window_changed`, `session_view_changed` | `ESC[O` the old pane, `ESC[I` the new |
| "app" focuses a split pane (`session.focus_block`) | `session_view_changed` | the same |
| **the other client** switches window, the "app" does nothing | the same as for the app | the same |
| "app" sends `block.event` focus-in to a pane that is not the focused one | nothing; view unchanged | `ESC[I` |
| "app" types or pastes with `block.event` | **nothing** | the key; the bracketed paste |
| "onod" types with `terminal.input` (paste, enter) | **nothing** | **the same bytes a person's paste and return would give** |
| `rex send` | only that client joining and leaving | the text |
| "app" claims the pane (`session.own_block`) | `block_owner_changed`; `size.owner` is the app | |
| input while claimed, and after `disown_block` | nothing; the owner does not change | the input |
| "app" drops its connection | `client_connection_changed`; client listed as `lost` | nothing |
| after that | the view still shows the same focused blocks, with no time on them | |
| `block.close` on the focused block of the active window | ok | |

So:

- **Focus is fresh but means something else.** It says where typing would go in that session, also when no app is open, and another
  program can move it. A program's focus events follow it, so they do not show a person either.
- **Person input cannot be told from typed delivery.** Neither raises an event or changes any state, and the program reads the same
  bytes. The focus-in that a client sends is delivered and not recorded.

### What could be done in part (inference)

- Skip the focused block of each session's active window. That spares one tab per session whether or not anyone looks at it, misses a
  tab a person reads in another split, and still races with the close.
- ono can know of a prompt that a person **submitted**, from a `UserPromptSubmit` that ono did not send. The strict "finished" rule
  already refuses a tab whose last prompt was not ono's. It cannot see a draft, a key press or a `/model` this way.

The user's rule is that closing is acceptable where Rex cannot guarantee the protection. That is the case here.

### Not measured here

What the real app calls when a person switches tabs, windows or apps, and how it sends their typing. It was not driven, because
that would have taken over the user's screen. The "app" above is a stand-in. None of this can give the guarantee, but it decides how
good "skip the focused tab" would be. To measure it, run this in two tabs of a throwaway session (`node focuslog.mjs /tmp/a.log`),
switch between them and to another app and back, and read the logs beside `rex api call -s SESSION session.view`:

```js
import fs from 'node:fs';
process.stdin.setRawMode(true);
process.stdin.on('data', d => fs.appendFileSync(process.argv[2], `${new Date().toISOString()} ${JSON.stringify(d.toString())}\n`));
process.stdout.write('\x1b[?1004h\x1b[?2004h ready\r\n');
```

Also not found: the `block.event` payload for a focus-out (four guesses delivered nothing).

## 6. Does a resume ask a question first?

**On a subscription, yes, in two cases.** Both depend on how large the conversation is and how long ago its last reply came.

### Method

Claude Code 2.1.358 in another private setup: a made-up login that says "Claude Max" (invalid tokens), **no `DISABLE_TELEMETRY`**, and
a copy of the feature flags that Claude Code had cached on this machine.

- Every Claude Code ran in `sandbox-exec`: network only to this machine, no writes to the user's `~/.claude`, `~/.claude.json`,
  `~/.config`, `~/.local` or `~/Library`, no reads of their transcripts, login or keychain. Its tabs were in a private Rex server.
- One stand-in was behind `ANTHROPIC_BASE_URL`. A second one answered as `api.anthropic.com`, through a proxy with a throwaway
  certificate, since the default window of 400,000 tokens and the background summary do not come with another base URL.
- **Sizes are what the stand-in reported as usage. Ages were made by setting back the times in throwaway transcripts.** No real model,
  account or hour was involved, except that the idle tabs at the end did wait. One run of each case.
- The conversations of the first two tables had only a few lines of real text. That turned out to hide idle compaction, so the
  decisive cases were repeated with as much text as the usage says ("With real text" below).
- Scripts and captures are in `/private/tmp/claude-501/s/773209872563/scratchpad/rig`, which a reboot can clear.

### "Resume this conversation?"

```text
This conversation has been inactive for 1h 10m and is 400k tokens long. Resuming it will use about 3% of your 5-hour usage limit.
❯ 1. Resume
  2. Start a new conversation (Claude can look this one up if you refer to it later)
enter to confirm · esc to resume
```

| Resumed | Question |
|---|---|
| Fable 5.2 after 90 min, 374,000 and 376,000 tokens | no, **yes** |
| Fable 5.1 after 90 min, 299,000 and 301,000 | no, **yes** |
| Fable 5.2, 400,000, after 5, 30, 50, 54, 56, 59 min | no |
| Fable 5.2, 400,000, after 61 min | **yes** |
| Last turn on Opus 4.8, resumed with Fable 5.2 after 5 min, 330,000 and 400,000 | no, **yes** |
| After 90 min: Opus 5.6 with 980,000, 1,300,000 and 1,350,000, Sonnet 5.6, Opus 4.6 and Haiku 5.5 with 980,000 | no |

So it needs a size, and either an hour or another model. The size is a share of the plan's five-hour limit, from the flag
`tengu_amber_tally`: tokens times the model's credits per million, at least 2.5% of the plan's credits. The flag names two plans, Max 5x
with 100,000 and Max 20x with 400,000 credits. The measured sizes are those of the made-up login, Max 5x.

| Credits per million | Asks from, Max 5x | Max 20x |
|---|---|---|
| Fable 5.1 and 5: 8,333 | 300,000 | 1,200,000 |
| Fable 5.2: 6,667 | 375,000 | 1,500,000 |
| Opus 4.6: 5,000. Opus 4.7: 3,338. Opus 4.8: 2,750 | 500,000. 749,000. 909,000 | above 1,900,000 |
| Opus 5: 2,333. Opus 5.6 and 5.5: 1,867. Sonnet 5 to 5.6: 1,283 | above 1,000,000 | above 4,000,000 |

Opus 4.6 did not ask at 980,000, where this says that it would. Its window is 200,000 without `[1m]`, so the size may be capped by the
window (inference). Two variables that the program has for this, `CLAUDE_CODE_RESUME_THRESHOLD_MINUTES` and
`CLAUDE_CODE_RESUME_TOKEN_THRESHOLD`, did not stop this question, nor did `idleCompaction`, `precomputeCompactionEnabled` or
`autoCompactEnabled` set to false. `CLAUDE_CODE_DISABLE_FEATURE_FLAGS=1` and `DISABLE_TELEMETRY=1` did.

### "Resume from summary"

```text
This session is 1h 30m old and 330k tokens. Resuming the full session uses a lot of your usage limits. Resuming from a summary uses less.
❯ 1. Resume from summary (instant, recommended)
  2. Resume full session as-is
  3. Don't ask again
enter to confirm · esc to cancel
```

**It needs a summary that Claude Code has made in advance**, in `<session id>/precompact.json` beside `<session id>.jsonl`. Claude Code
writes it after a turn, once the context has passed about 320,000 tokens of the default 400,000: 320,000 no, 325,000 yes on Opus 5.6,
330,000 yes on Fable 5.2. The first turn of a conversation did not write one. A `PreCompact` hook with the trigger `auto` runs then.

| Resumed, Opus 5.6 unless named | Question |
|---|---|
| with the file, 330,000 tokens, after 30, 56, 61, 65, 69 min | no |
| with the file, 330,000, after 71 and 90 min | **yes** |
| with the file, after 90 min, 60,000 and 99,000 | no |
| with the file, after 90 min, 101,000, 150,000 and 250,000 | **yes** |
| with the file, Fable 5.2, after 90 min, 330,000 and 400,000 | **yes** |
| with the file, last turn on another model, after 5 min | no |
| without the file, 200,000 and 330,000 after 90 min, 400,000 after 25 hours | no |

So it needs the file, 70 minutes and 100,000 tokens. With both, this question comes and not the other.

Either of the two variables above, set very high, stops this one, and so does `precomputeCompactionEnabled: false`.
**Enter compacts the conversation** with the summary, so the agent loses the detail (hooks: `PreCompact` with `manual`, `SessionStart`
with `compact`, `PostCompact`). 2 and Esc keep all of it. "Don't ask again" was not tried, since it is stored.

### With real text

A third stand-in answered with 100,000 characters at a time, so that 250,000 tokens were a million characters.

| Resumed | What came |
|---|---|
| Opus 5.6, 250,000 tokens after 30 and 90 min, 150,000 and 325,000 after 90 min; Fable 5.2, 250,000 after 90 min; all without the file | No question. **The next prompt sent the whole conversation** |
| Opus 5.6, 325,000 with the file, after 90 min | "Resume from summary" |
| Fable 5.2, usage of 380,000, after 90 min | "Resume this conversation?" |
| Opus 5.6 with 250,000 and Fable 5.2 with 390,000, after `/compact`, then closed, after 90 min | No question |

After a compaction the size that counts is `compactMetadata.postTokens` of the `compact_boundary` entry (29,912 here), and no longer the
`usage` of the last reply, which stays in the transcript above it.

### Both

- `SessionStart` with the source `resume` runs **before** the answer. Its `context_tokens` and `seconds_since_last_response` would let
  a hook foresee the first question, but not hold it back.
- Rex reports `state: blocked, msg: "dialog open"`, without a kind. So `onod` would say `blocked` and not `ready`.
- Esc resumes with the full conversation in both, and stores nothing.
- **A prompt as an argument, `claude --resume ID … -- PROMPT`, suppresses both**, and the turn has the full conversation (three cases).
- The `context_window` of the `Stop` hook has only `context_window_size`. The size in use has to come from the transcript: the `usage` of
  the last assistant entry, or `postTokens` of a compaction after it.

### A tab that stays open for an hour

**At minute 54 Claude Code compacts an idle conversation from 200,000 tokens by itself**, before the one-hour prompt cache runs out. That
is documented (`idleCompaction`, on by default) for a computer that stays awake. Measured with real text and a real hour, and with a
summary that takes 20 s:

| Tab, idle since its last turn | At 54 min 0 s |
|---|---|
| 250,000 tokens, Opus 5.6 (twice) and Sonnet 5.6 | Compacts for 20 s, then shows `Compacted while idle, before the prompt cache expired` |
| 325,000 with a summary made in advance, Opus 5.6 (twice) | The same within a second, with that summary. **`precompact.json` is gone** |
| 250,000, Fable 5.2, **closed 7 s into it** | No `compact_boundary` in the transcript. A resume has the whole conversation |
| 150,000; 250,000 with `idleCompaction: false` | Nothing |
| 150,000 and 250,000, resumed at minute 52, without a turn since | Nothing |

- **Rex keeps `done` with its old time**, during the compaction and after it. The hooks are `PreCompact` (`auto`), `SessionStart`
  (`compact`) and `PostCompact` (`auto`). So `onod` hears of no turn, and adds the assignment again.
- After that and a close, a resume after 90 min asked nothing, with and without the earlier summary. The next prompt sent the compacted
  conversation.
- In the tabs that stayed open, a prompt after 61 min met no question either. It sent the compacted conversation, and the whole one at
  150,000 tokens or with `idleCompaction: false`.
- **Real text matters.** Seven tabs whose stand-in only reported 150,000 to 900,000 tokens were not compacted. The timer had fired after
  54 min with the outcome `small`, as Claude Code's own telemetry on disk says.

**The same in real transcripts of ono's workers** (read only, totals only, seven days, a real account): 66 compactions between 53.8 and
57.9 min after the last reply, from 202,000 to 370,000 tokens (median 288,000) down to 18,000 to 54,000 (median 21,000). 40 of the 240
workers ended with one, and none of those has a `precompact.json`. Of 30 pauses at rest of more than an hour from 200,000 tokens, 23 were
compacted and 7 were not. Why not was not looked into.

**What a compaction writes** (2026-12-30, read only, types and totals only: the 119 transcripts under `~/.claude/projects` whose folder
is an ono-sendai checkout). They have 150 `compact_boundary` entries. After each, the first entry of type `user` or `assistant` is the
summary, of type `user` with `isCompactSummary`. 125 came while the agent worked, and its next reply follows. 25 came at rest, after a
reply without a tool call: 11 are followed by a prompt and 14 by nothing, and none by a reply. Between a boundary and the next reply
there are entries of other types, such as `attachment`, `last-prompt`, `ai-title` and `mode`. So an idle tab's transcript grows, but
not by an entry of type `assistant`.

**Is the reply in the transcript when `Stop` runs?** (2026-12-30) Yes, 14 of 14. Claude Code 2.1.358 with a stand-in, a dummy API key and
the limits of the method above, in a terminal without Rex: 12 short prompts, and a `Stop` hook that first copied the transcript. Each
copy ended with a whole line and had the reply of that turn. Twice the hook answered `decision: block`. The agent went on, and its next
reply came after the place of the first `Stop`, whose `session_crons` and `background_tasks` had both been `[]`.

Real workers fit that: of 1,234 finished turns that `onod` had linked (read only, totals only), none has an entry of type `assistant`
between the length that `onod` noted at the turn's end and the next entry of type `user`. That end comes 20 to 60 ms after the `Stop`, so
this alone does not show it. Not measured: long replies from the real service at the moment of the `Stop`.

### How often it matters for ono

Read only, and totals only: the 240 transcripts of ono's workers of the last seven days (165 on Opus 5.6, 72 on Sonnet 5.6, 3 on Fable
5.2).

| Context at the last reply | below 100,000 | 150,000 | 200,000 | 250,000 | 300,000 | 320,000 | 375,000 |
|---|---|---|---|---|---|---|---|
| Share of the workers | 6% | 23% | 43% | 60% | 79% | 86% | 100% |

- 21 (9%) have a summary beside the transcript, all of them with 300,000 tokens or more.
- The last turn began with the opening prompt in 112 (47%), with a later ono prompt in 79, with a task notification in 9, and with
  something else in 40.
- `/effort` was used in 1, `/model` and `/add-dir` in none, and `CronCreate` in 2.
- **166 (69%) pass all of it:** an ono prompt, no such command, no schedule, no summary, and a context below 300,000 tokens, counted after
  the last compaction. Without the rules on size and summary it would be 189 (79%). A result that nobody read, a job in the background or
  a tab that somebody has closed does not show there, so these are upper bounds.
- The 17 Claude Code processes that were running then used 249 MB each on average.

## 7. How soon does a worker get its next prompt, and what does a resume read from the cache?

Read only, totals only, on 2026-12-30: the transcripts of the last seven days under `~/.claude/projects` whose `<ono-assignment>` blocks all
said `Role: worker`. That is 250 workers, 670 pauses between the last reply of a turn and the next typed prompt, and 219 workers that were
at rest at the end of their transcript. A pause that a task notification ended does not count. Who typed a prompt, ono or a person, does not
show. Nor does whether the worker was done, or whether somebody had closed the tab meanwhile.

| Longer than | 1 min | 3 min | 5 min | 10 min | 15 min | 30 min | 60 min |
|---|---|---|---|---|---|---|---|
| Pauses, of 670 | 318 | 275 | 241 | 187 | 154 | 113 | 70 |

There is no step in it: each longer delay saves some reopenings, and none stands out. The time is from the end of the turn. A worker's
result is read later than that, by up to a minute while completions gather, and by more if its orchestrator is in a turn.

| Context at the last reply | below 200,000 | to 300,000 | 300,000 or more |
|---|---|---|---|
| Pauses of 5 to 60 min (170) | 66 | 63 | 41 |
| Pauses of more than 60 min (70) | 44 | 16 | 10 |
| At rest at the end (219) | 89 | 82 | 48 (22%) |

**The prompt cache outlives a resume.** Of all ono sessions of these days, orchestrators and quoted roles included, 15 had a `SessionStart` with
the source `resume` in a pause, and the first reply after it shows what was read from the cache:

| Resumed after | Share of the context that came from the cache |
|---|---|
| 1 to 59 min (9 sessions) | 95% to 99% in 8, 20% in one (37 min) |
| 65 to 348 min (6 sessions) | 6% to 19% |
| For comparison, an open tab after 5 to 60 min (623) | median 100%, below half in 3 |

So these resumes sent the same beginning as before, and the hour of the cache went on. Few cases, and why one missed was not looked into.

## 8. Crons of helpers, worktrees and the record of a process

Measured on 2026-12-30 with Claude Code 2.1.358 and the rig of `crates/ono/tests/support`: a private Rex, a private onod, a dummy API
key and a stand-in model that made the calls. One run of each case.

**A cron that a helper made, in the main agent's `Stop`:**

| Helper | What it can set | What the tab's own `Stop` lists, then and two turns later |
|---|---|---|
| `general-purpose` subagent | nothing: "No such tool available" | |
| Agent of the user's own whose `tools` name `CronCreate` and `ScheduleWakeup` | nothing, the same | |
| **`fork`** | a cron, a wakeup and a durable cron | the cron and the wakeup. The durable one is only in the file |
| Teammate in the same process | a cron. Not a durable one, and it has no `ScheduleWakeup` | the cron. The teammate also stays in `background_tasks` for good |

So the session's own `Stop` lists what a helper set, whichever turn it was in. `a_cron_that_a_subagent_made_in_an_earlier_turn_keeps_the_tab_open`
in `crates/ono/tests/parking.rs` keeps watch over that.

**After `EnterWorktree`** a durable cron still goes to `.claude/scheduled_tasks.json` of the folder that the tab was opened in. The transcript
is renamed into another project's folder and is the same file (same inode). A resume finds it.

**`sessions/<pid>.json`** has `pid`, `sessionId` and `startedAt` (ms), among others. `sessionId` follows `/clear`. After `block.close` the file was gone
at once, 10.5 s before onod said `ended`. **After SIGKILL it stays**, so it counts only for a process that is no younger than the record.

**A command such as `/effort low` shows in Rex as work**, for a moment and without a `Stop`. For onod that is a turn that left no word about
schedules.

## What follows (inference, not measured)

- **A park stops every schedule.** No process means nothing fires. A resume brings crons back, but only something else can cause
  that resume. Wakeups do not come back at all.
- **`session_crons` is needed and is not enough.** It misses durable crons and mod timers. The hooks for a failed or interrupted
  turn carry no list in the existing fixtures (`hooks-claude.jsonl`, lines 12 and 13). After Esc it can list a wakeup that is
  gone. `onod` could read `.claude/scheduled_tasks.json` for the durable ones.
- **A resume is not transparent**: a model or effort chosen in the tab is reverted, and an added directory or a permission for the session
  is gone. The transcript shows that there was one.
- **A resume need not end at an empty prompt**: folder trust, a missed durable one-shot and, on a subscription, the two questions of
  section 6. Both can be foreseen before a close, from the size of the context and from `precompact.json`.
- **A close after an hour loses nothing of the conversation that an open tab would have kept**, since a large one has been compacted by
  then. A close before minute 54 keeps more of it than an open tab does.
- **`not_found` does not say that the tab is gone.** `onod` has to look for it, as `close_wherever` does, and can lose that race.
- **The spec cannot promise to spare a focused or typed-into tab.**

## Not measured

- The two questions of section 6 with a real subscription account and a real conversation of that size. Pro, Team and Enterprise plans:
  the flag does not name them. What decides both questions is sent by the server and is not documented, so it can change on any day.
- What Claude Code does with an idle conversation after the computer has slept.
- Resuming after a real hour or day, a login change, and real models.
- A real ⌘W in the app, and the size change of a split's neighbour there.
- What the real app does about focus and input (section 5), and whether a close loses a draft left in the composer.
- Crons past their expiry, a durable cron taken up by another session in the same folder.
- Permission modes other than `acceptEdits`, and a directory added with "remember".
- `agy` daemon jobs and Pi background processes: not run. Each needs a stand-in of its own, and the first version is to cover
  Claude Code only.
