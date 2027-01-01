# Rewound sessions in agents_history

The recordings under `crates/ono-harnesses/tests/fixtures/history` are the
[history probe](2026-12-23-agents-history.md) with the harnesses' own files
and a fake model. No new live sessions were needed. In each rewound case
the same second prompt was sent again. Comparing just the words cannot
show which copy survived. The original has a turn link and different item
IDs from the replacement.

| Harness | Evidence in the recordings | Limits |
| --- | --- | --- |
| Pi 1.10.0 | In `pi-rewound-0`, lines 7 and 9 have the answer on line 6 as their parent. The last entry selects the chain through 9. Follow `parentId` through non-message entries too. | Navigation without a new entry leaves no evidence of the selected leaf. |
| Claude Code 2.1.357 | In `claude-rewound-0`, the human prompts on lines 9 and 13 both name the system entry on line 8 as `parentUuid`. The two prompts after interruption in `claude-interrupted-0` also share a parent. | A null parent on the compact boundary in `claude-rapid-0` does not describe a user rewind. Some parent targets are absent in these shortened recordings. Parallel tool results can be siblings. Their shape is covered by synthetic cases in `tests/transcripts.rs` and `tests/history.rs`, not a live parallel run. |
| agy 1.6.3 | `agy-rewound-0` has step indices 0, 1, 2, 3, 2, 3. Restarting at 2 replaces the suffix starting there. | The fixtures do not establish a signal for navigation without a subsequent step. |
| Codex 0.180.0 | `codex-rewound-0` and `-1` have the same conversation ID. The new file starts at ordinal 15, where the old second turn began. It has only the replacement. The trimmed header lacks the original probe's `history_base`. | The shared prefix is in the earlier file. As before, a new read uses the latest part and a turn uses its own part. No same-file rewind was observed. A zero ordinal alone cannot distinguish a fresh start. |

The public reader needs a snapshot's final branch. The full transcript
reader for indexing instead reports rewinds as they happen. Replaying
its removal events alone would lose an earlier branch if Pi returned to
it. The two readers share neither an index nor a cursor.

See `specs/history-branch.spock` for the page and turn rules within one
part and `specs/history.spock` for the part and cursor boundaries.

On whole-session reads, `rewound` warns that an older branch was left
out. Tool calls on that branch may have changed files. A turn read
continues to use the hook and the original file, even for a replaced
turn. A cursor still names offsets in the original snapshot. Later
appends cannot change its choice of branch.

For in-file branches, each request examines at most 16 MiB and 65,536
complete lines of the session part to decide which entries to keep.
A larger part, an unreadable line, a duplicate ID or missing branch
evidence leaves the readable entries in file order and sets `partial`
on every page. The first parent after adoption can name a node outside
the part. Only that same ID can stand for the boundary again. The
existing page and line limits still apply. A Codex continuation can be
both `rewound` and `partial` because its prefix is in another file.
