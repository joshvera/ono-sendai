# Can Git keep handoffs?

Each task has a chain of records. Several processes may add to it, any of them can be killed, and a new holder has to find the latest record or be told that it cannot be trusted. Which part of that does Git do, and what is left for `crates/ono-handoff`?

- Date: 2026-12-30, with git 2.54.0 on macOS, default formats (refs in files, SHA-1)
- It takes Git 2.47 or later. `git refs verify` is not in the manual of 2.46, and nothing older was tried
- How: [`git-probe.sh`](../../crates/ono-handoff/fixtures/git-probe.sh), in a temporary repository
- The rules that follow are `specs/handoff-store.spock`, and [the models](2026-12-30-handoff-models.md) say what those leave out. The store is `crates/ono-handoff/src/git.rs`

## Findings

1. **A ref can be created or moved only from the value that is expected.** `git update-ref --no-deref <ref> <new> <old>` did it once. A second create failed, and so did a move from an older tip, also to the value that the ref already had. Of eight processes that created the same ref at once, one won.
2. **A failure does not say why.** The exit code is 128 for a stale writer, a lock and a broken ref alike, and only the text differs. A git that was killed says nothing. So after every failure the history is read again, and the operation is looked for in it.
3. **A git that is killed can leave a lock.** Killed just before the ref moved, it left `<ref>.lock` and the old value. Every later write to that task fails until the lock is removed. Other tasks are not affected. Killed just after, the ref had moved and there was no lock.
4. **`git for-each-ref` leaves out a ref that it cannot read**, with a warning and exit code 0. `git rev-parse --verify` calls it absent. `git refs verify` reports it. A create over it fails, so it is not overwritten. **Some it leaves out without a word**: all refs in a directory that cannot be read, a symbolic ref that leads nowhere, and a link to a file that is gone. `git refs verify` names the directory. But it also complains of locks, and repeats what is in a damaged ref, so its output cannot be read safely.
5. **`git cat-file` does not notice that an object was swapped.** It printed the other content. `git rev-list --objects --verify-objects <tip>` notices a swapped file only on stderr, and still exits with 0. **A swapped tree, or a swapped earlier commit, it does not notice at all.** When it is given every object by its name (`--no-walk --stdin`), it exits with 128 for each kind and names the object. With a missing object it always exits with 128.
6. **The same request gives the same commit**, if the author, the date and the message are fixed.
7. **Two refs that differ only in case are one** on this disk. Git refuses `:`, `..`, `.lock` at the end and a `.` at the start of a part.
8. **`--no-deref` replaces a symbolic ref** and leaves the one that it points to. `for-each-ref` can show which refs are symbolic.
9. **By default Git syncs nothing here, and `core.fsync=all` alone is not enough on macOS.** Git counts its own syncs. For one object and one ref it did none by default. With `core.fsync=all` it did two of the kind `writeout-only`, which on macOS is the default of `core.fsyncMethod`, and by Git's manual may not last when the system crashes. With `core.fsyncMethod=fsync` as well, it did two of the kind `hardware-flush`.
10. **What is given with `-c` wins** over the repository's own configuration and over `GIT_CONFIG_COUNT` in the environment.
11. **The environment can lead Git elsewhere.** With `GIT_OBJECT_DIRECTORY` set, an object was written and the store did not have it. A hook that the environment named refused a move, and with `-c core.hooksPath=/dev/null` it did not run.
12. **`git show-ref --exists` tells "absent" from "cannot be read"**: 2 is absent, 1 is a ref that cannot be read, and 128 is a list of packed refs that cannot be read. A link to a file that is gone counts as absent, and a symbolic ref that leads nowhere as there.
13. **The files `shallow` and `info/grafts` shorten a history** for `git rev-list`. `git cat-file` still shows the parents that a commit names.
14. **`git cat-file --batch` calls an empty or damaged object "missing"**, with the reason on stderr and exit code 0.
15. **An older value that is packed stands in for a later one whose file cannot be reached.** `git for-each-ref` gives it without a word and with exit code 0, if the file is now a link to nowhere or a pipe, or if its directory is a link to nowhere, a file, or one that cannot be read or listed. On a pipe `git show-ref --exists` waits for ever.
16. **Git follows a link to a directory of refs**, also out of the repository, or back into it. With one link to the directory above, `git for-each-ref` listed every ref again and again, until the system had enough of it.
17. **A list of packed refs that is a link to nowhere, or has nothing in it, counts as a list of no refs.** `git for-each-ref` leaves out what was packed, and `git show-ref --exists` calls it absent, both without a word. On a pipe they wait for ever. For a directory, or a list that cannot be read, they exit with 128. Git itself never leaves the list empty: with no ref to pack, it still writes the first line.

## What the crate has to do

| | Because of |
|---|---|
| Look for the operation before it writes, and always again after that, however its git ended | 1, 2 |
| Report a lock, and never remove it. Only a person can know that its owner is dead | 3 |
| Count what Git warns of as a task that is held. Take "absent" only from `show-ref --exists` | 4, 12 |
| Before it asks Git for a ref, look at the way to its file: real directories that can be read, and then a real file. It may end early, since a packed ref needs none of them. Hold the task if anything else is there, also a link that leads to the right place | 12, 15 |
| Go through the files of the refs itself, beside `for-each-ref`, and fail if a directory cannot be read or Git says anything unknown | 4 |
| Before each read and each list, look at `packed-refs`: none, or a real file that can be read and has something in it. With anything else the store does not answer, for any task, also if the list is a link that leads to the right place | 17 |
| List a link by its own name and follow none. Leave out what Git lists behind one, unless it has the name of a task | 16 |
| Follow the parents by `cat-file`, then have every object checked by its name, and count what is on stderr as a failure | 5, 13, 14 |
| Fix the author, the date and the message. This also keeps the user's name out | 6 |
| Write each byte of a project ID but `a-z`, `0-9`, `_` and `-` as `%` and two digits | 7 |
| Hold a task whose ref is symbolic | 8 |
| Give every git `-c core.fsync=all -c core.fsyncMethod=fsync -c core.hooksPath=/dev/null` | 9, 10, 11 |
| Start git with no `GIT_*` variable of the caller, and then set only its own: no configuration of the user or the system, no replaced objects, and the names and dates of 6. This goes for all of them, since a list of the bad ones would miss some (`GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`, `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT` and more) | 11 |
| Wait for its own git, and only for that one. Another try of the same request can have a git at work as well | 3, and `what_was_not_published_can_still_come` |
| Refuse a Git before 2.47 | Nothing older was tried |
| Refuse a repository with a worktree, a remote, objects elsewhere, or refs in another format than files | The product's store is private, and only files give each ref its own lock |

## Limits

- **A loss that nobody knows of cannot be seen.** If a ref goes back to an older commit, or is gone, the rest is a sound history. The same goes for a list of packed refs that is gone or has lost whole lines, since Git also makes stores without one and lists that short. Only a wake, a receipt or an expected tip that names a later revision shows it. Then the task is held.
- **A power failure can cause such a loss**, also after a receipt. With the settings above Git syncs the files. It does not sync the directories, and both a ref and an object get their name by a rename. So a power failure can take back moves of a ref, and can also lose an object that a ref leads to. The second is noticed, and holds the task as broken. The first is noticed only by whoever knows of a later revision. No power failure was tried.
- **A commit that no ref leads to is not published**, even if it is whole. Nothing looks for one. After a loss, a person may find it with `git fsck --lost-found`.
- **Who can write to the directory can change everything**, with valid hashes. The store finds damage, and not an attacker.
- **A locked task cannot go on without a person.** It can still be read.
- **Every read checks the whole history of its task**, with four processes of Git. A long history takes longer.
- Not probed: Linux, a full disk, and a network file system. For a SHA-256 repository there is one test, and nothing more.
