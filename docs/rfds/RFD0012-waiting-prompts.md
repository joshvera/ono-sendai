# RFD 0012: the orchestrator hears of prompts that wait behind a long turn

- Status: Implemented. Checks with real agents are open (section 8)
- Date: 2026-12-25
- Models: [`specs/waiting-prompts.spock`](../../specs/waiting-prompts.spock) and, for section 4, [`specs/queued-reason.spock`](../../specs/queued-reason.spock)
- Measurements: [2026-12-25-prompts-behind-long-turns.md](../research/2026-12-25-prompts-behind-long-turns.md)
- Builds on [RFD 0005](RFD0005-role-timer-and-silence.md) (silence) and [RFD 0007](RFD0007-stuck-prompts.md) (stuck prompts), which says that waiting for a turn is not reported

## Summary

A prompt to a busy worker waits until the turn ends. If the turn takes seven hours, so does the prompt, and nobody is told.

1. **A prompt that has waited behind a turn for 20 minutes is reported** to the project's orchestrator role, once: `[Supervision: waiting]`. The notice names every prompt that waits for this worker, also the younger ones.
2. **A notice that a worker is silent or still busy names them too.**
3. **`agents_prompt` says whether the prompt waits behind a turn**, and how many go in before it.
4. **A queued submission says what it waits for**, also if that is no turn, in `agents_prompt` and `agents_submission`.

No prompt's text is in any of this, only IDs. `onod` needs no change.

## 1. When a prompt waits behind a turn

All of these hold, from what `ono-worker` knows:

- It is in `mailbox`, for a session that has not ended or been archived.
- The session is in a turn or waits for a person, by the same rule as for a stuck prompt.
- Its host is online. Otherwise the prompt is `stuck`, and nobody knows whether the turn goes on.
- **No attempt is out that could have begun this very turn.** The `working` of a prompt's own turn can come before the answer that it was delivered. If `onod` has answered that it typed nothing, the prompt waits after all. `Pending` gets the field `refused` for that, which is gone as soon as `onod` is asked again or says that it is typing.

**So a prompt is never `stuck` and `waiting` at once.** They stay two kinds, since they ask for different things: a stuck prompt needs somebody at the tab, and a waiting one needs a decision about the turn, or none.

### The clock

It is the prompt's age, `createdAt`. Nothing is started or stopped, so a restart, a handover, a refusal or a chain of short turns cannot hide a prompt.

**The age is not how long this turn has held it up.** The prompt can have waited behind other turns before, or for its host. So the words are "has waited for 20 minutes, now behind turn 7".

**Why 20 minutes.** 95% of the turns on one machine were over by then. It is earlier than the 30 minutes of a silence, and much earlier than the 3 hours after which a worker that goes on writing is reported. It is no setting of a project until somebody needs one.

After a reconnect of the host nothing is said of its prompts for a minute, so that `onod` can say what has ended since.

## 2. The notice

```text
[Supervision: waiting] 🔥 builder (mac:4f1c…)
3 prompts wait, the oldest for 20 minutes, now behind turn 7: verdict-81, sign-off-81, rebase-2
```

```text
[Supervision: silent] 🔥 builder (mac:4f1c…)
still busy after 180 minutes in turn 7 (a long job or a loop). 2 prompts wait, the oldest for 45 minutes, now behind it: verdict-81, sign-off-81
```

- **Ten IDs at most**, each cut at 60 characters, and then "and 3 more".
- **One line for each worker in the wake.** If the same wake says that the worker is silent, that line has the prompts and there is no second one.
- **Its rank is after `stuck` and before `silent`.**
- **It goes to the role**, like `stuck`, and is no value of `on` in `agents_supervise`. A supervisor by name reads of the prompts with a silence.

### No notice is stored

Every other signal is mail that waits in `mailbox`. This one is not. **Whenever the tab of the role's holder is free, a wake is written from what is true then**: which prompts wait, for how long, behind which turn. At 20 minutes the alarm comes, and that is only one more occasion to look.

So there is nothing to take back. If the prompt is delivered, cancelled or undecided, if the worker ends, is archived or gets the role, or if the project is archived, the next wake does not speak of it. The orchestrator can be busy for hours itself, and then reads how it is and not how it was.

A wake that is out already has fixed words. If `onod` answers it with `Busy`, nothing was typed, and a wake that speaks of prompts is not kept for later: the next one is written anew. If the first was typed after all, its answer still counts.

### Once

**A prompt counts as told once the holder of the role has taken a wake that names it.** Only that is stored, in `toldWaits`: the message and the project. Until then every wake for the role names it again, and there is one wake at a time.

- As soon as one prompt is due, all that wait for the same worker are named, and so all of them count.
- A silence names them however young they are, and they count as well. If the silence is over before anybody reads of it, a young prompt is not told, since nothing is left that would name it.
- A later prompt has a notice of its own after 20 minutes, which says how many were reported before.
- A successor in the role is not told again of what its predecessor has read. What the predecessor had not taken goes to the successor.
- A prompt that a person decides about is not said to wait. If it is sent again, what was told of it still counts.

## 3. The answer to `agents_prompt`

```json
{ "duplicate": false, "submission": { "state": "queued" }, "waitsBehind": { "turnId": "4f1c…:7", "ahead": 2 } }
```

`waitsBehind` is `null` if the prompt is on its way, or if something else than a turn holds it up. `turnId` is `null` if the worker asks something outside of a turn. `ahead` counts the prompts that go in first. It is what was true when the prompt was stored, and `agents_submission` does not have it.

## 4. What a queued submission waits for

A prompt can be held up by more than a turn. On 27 December 2026 one to an idle orchestrator stayed queued for more than ten minutes. `agents_prompt` said `waitsBehind: null`, `agents_submission` said `queued`, and nothing said why ([issue 90](https://github.com/joshvera/ono-sendai/issues/90)). The likely cause is an earlier prompt in that tab that `onod` gave up on when its turn was already over ([RFD 0001](RFD0001-ono-sendai-architecture.md), "A held tab frees itself"). The answers of that day cannot confirm it.

So the answers of `agents_prompt` and `agents_submission` have `waitsOn`:

```json
{ "submission": { "state": "queued" }, "waitsOn": { "reason": "unconfirmed" } }
```

It is `null` if the submission is not queued. It is read from the state when the answer is written, and stored nowhere. So there is nothing to upgrade or roll back. It works for a prompt to any session, also to the orchestrator and its role. `waitsBehind` is as before.

It names the first of these that `ono-worker` can show from its state:

| `reason` | What is so | Why it comes here |
|---|---|---|
| `vacant` | It is for the role, nobody has it, and no attempt at it is out | There is no tab yet to say anything about |
| `host_offline` | The recipient's host is offline. With nobody in the role, that of the tab that the attempt names | What was last heard of its tabs proves nothing |
| `sending` | An attempt at it is out, and `onod` has not said that it typed nothing, also if the role has been vacated meanwhile | It is on its way |
| `turn` | The recipient is in a turn or asks a person. With `turnId` and `ahead`, as in `waitsBehind` | It is normal. A turn ends by itself, and a question waits until the person answers it |
| `mail` | Another message has an attempt out to that tab that `onod` has not refused | It goes in first, and nobody has to act, although an older one can be unconfirmed or the tab held |
| `unconfirmed` | A delivery into that tab is unconfirmed, and a person has to decide, or `onod` has not answered what was decided | A person has to act |
| `tab_held` | `onod` reports that the tab is held. `hold` is `dirty`, `submitted` or `held` | A person can have to clear it |
| `composer` | `onod` found text or a menu in the composer | A person has to look |
| `starting` | The agent has not reported yet | It ends by itself |
| `mail` | Something else goes into the tab first: another prompt, a timer's message or a wake | It ends when that is in |
| `refused` | `onod` typed nothing when it was last asked, and will be asked again | The cause is not one of those above |
| `nothing_known` | None of these. It is what goes in when the tab is ready | |

**The prompt stays queued in every case, so do not send it again.** A `requestId` that is sent again changes nothing, and answers with what holds then.

**What `ono-worker` cannot see:**

- **Why a tab is not ready**, if `onod` reports no hold: Rex does not answer, the tab is out of sight, or jobs or subagents run. `onod` says that with a refusal, and it is not stored. The answer is `refused` or `nothing_known`.
- **Whether an unconfirmed tab has freed itself.** It can, after a turn, and the message stays for a person to decide. `ono-worker` then hears only that the tab is ready, and sends what is queued. So `unconfirmed` says that the question is open, not that `onod` was seen to hold the tab just now.
- **Whether an attempt that the role left behind has been answered.** `ono-worker` keeps it in case the role comes back. Once `onod` has linked a turn to it, the answer is `vacant` again. If `onod` only said that it was delivered, it looks like one that is out, and the answer is `sending` for as long as the message stays queued, also after another session has taken the role.
- **Text in a composer that `onod` has not looked at**, and anything that has happened and is still on its way, including a connection that has died without a word.

[`specs/queued-reason.spock`](../../specs/queued-reason.spock) has one tab, a prompt, one that came before it and a signal. What it checks: a reason that is given is so, an offline host is named, the tab of the issue is named, what is on its way or behind what is being typed is named, and with `nothing_known` the prompt is the next to go in. Fourteen models each drop one rule, and seven show that the cases are reached. The shipped code is driven through two of the models, and thirteen runs break one rule in it, each noticed. **Not modeled:** an agent that is starting, a `submitted` or `held` hold, a timer's message, a prompt to be delivered at once, a prompt to a worker, a wake that is refused or given up on, and an attempt of a role that was vacated that `onod` links to a turn or gives up on. Tests cover all of these but a timer's message, a refused wake and such an attempt that is given up on.

## 5. What the orchestrator is told to do

> "silent": long job, loop or hang. Look once. To look again later, use projects_timer_set. […] "waiting": prompts wait on a long turn; agents_cancel stops the turn if urgent.

Claude Code's limit of 10,000 characters left almost no room, so other sentences of the contract are shorter now. None of its instructions is gone.

## 6. Versions and rollback

| | |
|---|---|
| Old `onod`, new `ono-worker` | Works. The contract does not name `waiting`, so the notice says all by itself |
| New `onod`, old `ono-worker` | The contract names a kind that never comes |
| `ono-web` | Nothing changes. No mail has the kind `waiting`, and a wake that a person decides about comes with its text, as before |
| At the deploy | Prompts that have waited for longer are told a minute after their host is back, in one line for each worker |
| Rollback | `State` has two more fields, `toldWaits` and `catchingUp`, an attempt can have `refused`, and a wake `waits`. The older code reads none of them, and no stored mail has a kind that it does not know. A wake that is out at that moment is typed as it was written |
| Forward again | A prompt that still waits is told once, or not at all if the role had read of it before |

The last two were tried by giving the state from here to the code of `aa634e8` and back: with a notice unread, in flight, together with a completion, read, and refused, and with a prompt that a person decides about.

## 7. What the model checks

Two prompts, one worker, and a role that two others, the worker itself or nobody can hold. A wake can have a silence and a signal of another worker beside the prompts. It is refused, answered late, or still open when the role changes hands.

| Model | States | Adds |
|---|--:|---|
| `waiting_prompts` | 2,424,130 | A connection that breaks, a silence, and a wake that is asked about twice |
| `waiting_prompts_and_roles` | 910,036 | Handovers, a vacant role, and one that is the worker's |
| `late_answers_and_roles` | 227,690 | The same with a wake that is asked about twice, and no silence |
| `waiting_prompts_with_trouble_and_roles` | 508,520 | A connection that breaks during all that, for one tick |
| `waiting_prompts_in_doubt` | 425,890 | Attempts that are given up on, by `onod` or after a day, and news of another worker |
| `waiting_prompts_in_doubt_and_trouble` | 1,470,053 | The same and a connection that breaks |
| `a_long_wait_is_reported` | 549,441 | If an alarm that was asked for comes, whoever holds the role reads of a prompt that goes on waiting |
| `a_long_wait_is_reported_to_whoever_holds_the_role` | 106,532 | The same with handovers |

In all of them a wake is true when it is sent and leaves no prompt out, a prompt is told once, a young one never alone, no notice is lost, and an alarm is set for what is due later and for nothing else. Four more models take the same steps in an order that leads to a notice sooner, for the drive.

Sixteen models each drop one rule, and a property breaks. Ten show that the interesting cases happen, such as a prompt that expires while a wake is written.

**The shipped code** is driven through ten of these models, for 512 random runs each. Twenty more runs break one rule in it as it loads, and each is noticed. The driver keeps all mail, reads the text of every wake, and takes the alarm from what `ono-otp` asks for.

**Not modeled:** the exact words and their length, a worker that asks a person or rests beside its background jobs, wakes that are given up on, projects and workers that are archived or moved, and prompts for the orchestrator itself. Tests cover these. The drive turns stuck prompts off, which `stuck-prompt.spock` has, and when a worker counts as silent is in `role-timer.spock`.

## 8. What it does not do, and what is open

- **It does not end the turn**, and delivers nothing earlier.
- **The orchestrator's own queue is not reported.** Its reader would be the one who is busy.
- **What was sent into a connection that broke stays as it is.** After a long break it can be hours old.
- **The turn's number and the count are what `ono-worker` knows.** While events are on their way they can be a moment behind.

- [ ] A real worker with a long turn and two prompts behind it: one notice, and none after that.
- [ ] Whether 20 minutes is right, after some weeks of use.

## Alternatives

- **A stored notice for each prompt**, as for stuck ones. That was built first. It has to be taken back wherever a prompt, a turn, a silence or a role ends, and it marks prompts as told before anybody has read of them. A review found a notice about no prompt at all, one about a prompt that had not waited, and one that came twice, and the older code did not know the kind after a rollback.
- **A cause of `stuck`.** It has its own clock and a limit of 5 minutes, and its rule is that waiting for a turn is no cause. An orchestrator is told never to resend such a prompt and to tell the user, which is wrong here.
- **Only a line in the notices of a silence.** A worker that goes on writing is reported after 3 hours.
- **A notice again every 20 minutes.** The project has decided against repeated notices.
- **A wake to the sender.** `agents_prompt` does not say who sent it.
- **To let `agents_prompt` wait for the delivery.** An idle worker's tab takes some seconds, and a busy one's hours.
