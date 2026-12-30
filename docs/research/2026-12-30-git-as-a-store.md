# Can Git keep handoffs?

Each item of work has a chain of records. Several processes may add to it, any of them can be killed, and a new holder has to find the latest record or be told that it cannot be trusted. Which part of that does Git do, and what is left for `crates/ono-handoff`?

- Date: 2026-12-30, with git 2.54.0 on macOS, default formats (refs in files, SHA-1)
- It takes Git 2.47 or later, since `git refs verify` is not in the manual of 2.46
- How: [`git-probe.sh`](../../crates/ono-handoff/fixtures/git-probe.sh), in a temporary repository
- The rules that follow are `specs/handoff-store.spock`, and [the models](2026-12-30-handoff-models.md) say what those leave out. The layout is in `crates/ono-handoff/src/git.rs`

## Findings

1. **A ref can be created or moved only from the value that is expected.** `git update-ref --no-deref <ref> <new> <old>` did it once. A second create failed, and so did a move from an older tip, also to the value that the ref already had. Of eight processes that created the same ref at once, one won.
2. **A failure does not say why.** The exit code is 128 for a stale writer, a lock and a broken ref alike, and only the text differs. A git that was killed says nothing. So after every failure the history is read again, and the operation is looked for in it.
3. **A git that is killed can leave a lock.** Killed just before the ref moved, it left `<ref>.lock` and the old value. Every later write to that item fails until the lock is removed. Other items are not affected. Killed just after, the ref had moved and there was no lock.
4. **`git for-each-ref` leaves out a ref that it cannot read**, with a warning and exit code 0. `git rev-parse --verify` calls it absent. `git refs verify` reports it. A create over it fails, so it is not overwritten.
5. **`git cat-file` does not notice that an object was swapped.** It printed the other content. `git rev-list --objects --verify-objects` prints `hash mismatch`, and still exits with 0. With a missing object it exits with 128.
6. **The same request gives the same commit**, if the author, the date and the message are fixed.
7. **Two refs that differ only in case are one** on this disk. Git refuses `:`, `..`, `.lock` at the end and a `.` at the start of a part.
8. **`--no-deref` replaces a symbolic ref** and leaves the one that it points to. `for-each-ref` can show which refs are symbolic.
9. **By default Git syncs nothing here, and `core.fsync=all` alone is not enough on macOS.** Git counts its own syncs. For one object and one ref it did none by default. With `core.fsync=all` it did two of the kind `writeout-only`, which on macOS is the default of `core.fsyncMethod`, and by Git's manual may not last when the system crashes. With `core.fsyncMethod=fsync` as well, it did two of the kind `hardware-flush`.
10. **What is given with `-c` wins** over the repository's own configuration and over `GIT_CONFIG_COUNT` in the environment.
11. **The environment can lead Git elsewhere.** With `GIT_OBJECT_DIRECTORY` set, an object was written and the store did not have it. A hook that the environment named refused a move, and with `-c core.hooksPath=/dev/null` it did not run.

## What the crate has to do

| | Because of |
|---|---|
| Look for the operation before it writes, and again after any failure | 1, 2 |
| Report a lock, and never remove it. Only a person can know that its owner is dead | 3 |
| Count what Git warns of as an item that is held. Never take "absent" from `rev-parse` alone | 4 |
| Check the bytes of each object, and count what is on stderr as a failure | 5 |
| Fix the author, the date and the message. This also keeps the user's name out | 6 |
| Write each byte of a project ID but `a-z`, `0-9`, `_` and `-` as `%` and two digits | 7 |
| Hold an item whose ref is symbolic | 8 |
| Give every git `-c core.fsync=all -c core.fsyncMethod=fsync -c core.hooksPath=/dev/null` | 9, 10, 11 |
| Start git with no `GIT_*` variable of the caller, and then set only its own: no configuration of the user or the system, no replaced objects, and the names and dates of 6. This goes for all of them, since a list of the bad ones would miss some (`GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`, `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT` and more) | 11 |
| Wait for its own git, and only for that one. Another try of the same request can have a git at work as well | 3, and `what_was_not_published_can_still_come` |
| Refuse a Git before 2.47 | 4 |
| Refuse a repository with a worktree, a remote, objects elsewhere, or refs in another format than files | The product's store is private, and only files give each ref its own lock |

## Limits

- **A loss that nobody knows of cannot be seen.** If a ref goes back to an older commit, or is gone, the rest is a sound history. Only a wake, a receipt or an expected tip that names a later revision shows it. Then the item is held.
- **A power failure can cause such a loss**, also after a receipt. With the settings above Git syncs the files. It does not sync the directories, and both a ref and an object get their name by a rename. So a power failure can take back moves of a ref, and can also lose an object that a ref leads to. The second is noticed, and holds the item as broken. The first is noticed only by whoever knows of a later revision. No power failure was tried.
- **A commit that no ref leads to is not published**, even if it is whole. Nothing looks for one. After a loss, a person may find it with `git fsck --lost-found`.
- **Who can write to the directory can change everything**, with valid hashes. The store finds damage, and not an attacker.
- **A locked item cannot go on without a person.** It can still be read.
- Not probed: Linux, SHA-256 repositories, a full disk, and a network file system.
