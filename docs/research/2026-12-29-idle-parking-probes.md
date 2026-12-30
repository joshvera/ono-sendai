# What a close and a resume keep, for idle parking

Measured on 2026-12-29 on macOS with Claude Code 2.1.358 (and 2.1.357 for the version change), Rex 1.1.0-preview.4 (API
revision 69) and Codex 0.180.0. It covers the unmeasured assumptions in findings H3, H4 and M1 of the review of
`specs/idle-parking.spock` at `8e1e542`. Times are UTC. One run of each case, unless it says otherwise.

**Everything ran apart from the user's setup:** a private Rex server, a private `HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, and a
stand-in model service on `127.0.0.1` that recorded each request. No real model answered, and `onod` and the ono daemon were not
involved. The user's Rex server was only read, for section 5: its API description, its client list, and the view and size of the
probing session's own pane. Claude Code used a dummy API key with `DISABLE_TELEMETRY=1`, so **subscription behaviour and feature
flags that come from a real account are not covered.**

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
| MCP server from the configuration, on or turned off with `/mcp` | Kept that way |
| Mods: from `CLAUDE_CODE_PLUGIN_DIRS`, or written in the session | Load again. Timers and plain `$.state` are lost |
| Resume stops on a question | Folder trust removed: yes. Version or API key change: no. Old and large session: not with an API key; documented for subscriptions |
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

**From the documentation, not measured** ([sessions](https://code.claude.com/docs/en/sessions)): "On Pro, Max, and Ultra plans, the
dialog can appear when you resume a long conversation after a long break or on a different model." It is "Resume this
conversation?", and another one offers **Resume from summary**, with **Don't ask again**. The page gives no thresholds. The user's
`~/.claude.json` had no key that starts with `resume`; whether that means neither was ever dismissed is an inference.
The same pages say that directories and `--mcp-config` are not restored, and that a `/loop` must be run again after a resume
([scheduled tasks](https://code.claude.com/docs/en/scheduled-tasks)).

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

## What follows (inference, not measured)

- **A park stops every schedule.** No process means nothing fires. A resume brings crons back, but only something else can cause
  that resume. Wakeups do not come back at all.
- **`session_crons` is needed and is not enough.** It misses durable crons and mod timers. The hooks for a failed or interrupted
  turn carry no list in the existing fixtures (`hooks-claude.jsonl`, lines 12 and 13). After Esc it can list a wakeup that is
  gone. `onod` could read `.claude/scheduled_tasks.json` for the durable ones.
- **A resume is not transparent**: a model or effort chosen in the tab is reverted, and an added directory is gone.
- **A resume need not end at an empty prompt**: folder trust, a missed durable one-shot and, on a subscription, the resume dialog.
- **`not_found` does not say that the tab is gone.** `onod` has to look for it, as `close_wherever` does, and can lose that race.
- **The spec cannot promise to spare a focused or typed-into tab.**

## Not measured

- A real subscription account: both resume dialogs, their thresholds, and whether feature flags change any result here. It needs
  the user's own configuration, which this run was not to change, and a long real conversation.
- Real elapsed time of an hour or a day, a login change, and real models.
- A real ⌘W in the app, and the size change of a split's neighbour there.
- What the real app does about focus and input (section 5), and whether a close loses a draft left in the composer.
- Crons past their expiry, crons of subagents or teammates, a durable cron taken up by another session in the same folder.
- Permission modes other than `acceptEdits`, and a directory added with "remember".
- `agy` daemon jobs and Pi background processes: not run. Each needs a stand-in of its own, and the first version is to cover
  Claude Code only.
