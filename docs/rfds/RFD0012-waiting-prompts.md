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
- **No attempt is out that could have begun this very turn.** The `working` of a prompt's own turn can come before the answer that it was delivered. If `onod` has answered that it typed nothing, the prompt waits after all. `Pending` gets the field `refused` for that, which is gone as soon as `onod` is asked again or says that it is typing. An attempt in the tab of a former holder of the role is no such attempt: it cannot have begun a turn of the new holder, so a prompt to the role waits behind that turn.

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

It is `null` if the submission is not queued. It is read from the state when the answer is written, and stored nowhere. So there is nothing to upgrade or roll back. It works for a prompt to any session, also to the orchestrator and its role.

**Every reason is one fact that `ono-worker` knows about the tab that is to get the prompt now**, or about the attempt at the prompt in that tab. A prompt to a session is for the tab of that session. A prompt to the orchestrator is for the role, so after a handover it is for the tab of the new holder. An attempt at the prompt that is still out in the tab of the old holder, what a person has to decide there, and what `onod` reports of that tab say nothing about the prompt any more, unless the role comes back.

It names the first of these that holds:

| `reason` | What is so | What ends it |
|---|---|---|
| `vacant` | The prompt is for the role, and nobody has it | Somebody gets the role |
| `host_offline` | The host of that tab is offline. What was last heard of the tab proves nothing then, so nothing else is looked at | The host connects |
| `sending` | `onod` was given the prompt for that tab, and has not said that it typed nothing | `onod` answers |
| `turn` | The agent in that tab is in a turn or asks a person. With `turnId` and `ahead`, as in `waitsBehind` | The turn ends, or the person answers |
| `unconfirmed` | An earlier delivery into that tab is unconfirmed and a person has to decide, or `onod` has not answered what was decided | The person decides, and `onod` answers |
| `tab_held` | `onod` reports a hold of that tab. `hold` is `dirty`, `submitted` or `held` | `onod` reports that it is free. A person can have to clear it |
| `composer` | `onod` found text or a menu in the composer of that tab | A person empties it |
| `starting` | The agent in that tab has said nothing yet | It reports |
| `nothing_known` | None of these | |

**The prompt stays queued in every case, so do not send it again.** A `requestId` that is sent again changes nothing, and answers with what holds then.

**A reason is a fact, and no proof that nothing else holds the prompt.** Two of them need that said:

- **`unconfirmed` does not say that the tab is shut.** A tab whose delivery is unconfirmed frees itself after a turn, and the message stays for a person to decide. `ono-worker` hears no more of that than that the tab is ready, and gives it the next mail. For that mail the answer is then `sending`. For what is behind it the answer stays `unconfirmed` until a turn begins, which is true and not what holds it at that moment.
- **`nothing_known` says only that none of the facts above is known.** The tab is not ready as far as `ono-worker` knows, and nothing that it has heard says why. Other mail can be going into it first: another prompt, a timer's message or a wake. `onod` can have refused the prompt for a cause that it does not report: Rex does not answer, the tab is out of sight, or jobs or subagents run. Or the agent is idle and `onod` has yet to say so.

`waitsBehind` is as before, but for an attempt in the tab of a former holder of the role, which no longer hides the turn of the new one (section 1).

**What `ono-worker` cannot see:**

- **Why a tab is not ready**, if `onod` reports no hold. `onod` says that with a refusal, and it is not stored. The answer is `nothing_known`.
- **Whether an unconfirmed tab has freed itself**, as above.
- **Whether the agent in the tab of an old holder has taken the prompt.** `ono-worker` keeps that attempt in case the role comes back, and until then the new holder has not seen the prompt, so it waits on.
- **Text in a composer that `onod` has not looked at**, and anything that has happened and is still on its way, including a connection that has died without a word.

[`specs/queued-reason.spock`](../../specs/queued-reason.spock) has two tabs on hosts of their own, a role that is handed from one to the other and back or left with nobody, a prompt that is for the role or for one tab alone, and one that was sent to the role before it. What it checks: a reason that is given is so of the tab that is to get the prompt, and of no other. An offline host, a prompt on its way and a turn are named whenever they are there. The tab of the issue is named. And nothing is known only of a tab that is not ready. The model has 389,654 states. A second one leaves out the connections, the holds, the composer and the prompts for one tab alone, so that a random run gets to a handover more often. Sixteen models each drop one rule, and nine show that the cases are reached, among them a turn of the new holder that is named while the old tab still has an attempt at the prompt. The shipped code is driven through both, for 512 random runs each, and sixteen more runs break one rule in it, each noticed. **Not modeled:** which hold it is, a timer's message, a wake, a prompt to be delivered at once, the prompt itself when `onod` gives up on it, and a session that ends. Tests cover these but a timer's message.

## 5. What the orchestrator is told to do

> "silent": long job, loop or hang. Look once. If you leave a silent job running, use projects_timer_set. […] "waiting": prompts wait on a long turn; agents_cancel stops the turn if urgent.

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
- **More reasons for a queued prompt:** `mail` for one behind other mail, `refused` for one that `onod` had refused, and `sending` for an attempt in a tab that had left the role. That was built first too. Each needed a guard to stay true, and a review found two cases without one. After a handover, the attempt in the old tab made a prompt `sending` that the new holder had never been given. And the role's mail that was still out in the old tab made a prompt for that tab alone wait for `mail`, although the tab was held. That other mail goes first changes nothing that anyone can do, and once the turn of that mail begins, the turn is named. So every reason that is left reads one fact of one tab.
- **A cause of `stuck`.** It has its own clock and a limit of 5 minutes, and its rule is that waiting for a turn is no cause. An orchestrator is told never to resend such a prompt and to tell the user, which is wrong here.
- **Only a line in the notices of a silence.** A worker that goes on writing is reported after 3 hours.
- **A notice again every 20 minutes.** The project has decided against repeated notices.
- **A wake to the sender.** `agents_prompt` does not say who sent it.
- **To let `agents_prompt` wait for the delivery.** An idle worker's tab takes some seconds, and a busy one's hours.
