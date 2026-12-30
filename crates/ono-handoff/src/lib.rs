//! Lets a new holder of a role recover an active handoff without the transcript of the holder before it.
//!
//! The product publishes a [`record::Record`] for each item of work: which decision and acceptance count, and what was
//! started. Whoever holds the role next reads the latest one, asks ono and the product what is the case now, and is told what
//! is known, what is not, and which item that holds. Nothing here starts, repeats, cancels or permits anything.
//!
//! What ono answers was probed in `docs/research/2026-12-30-what-ono-answers-a-new-holder.md`, and what Git does in
//! `docs/research/2026-12-30-git-as-a-store.md`. The rules are `specs/handoff-recovery.spock`, `specs/handoff-answers.spock` and
//! `specs/handoff-store.spock`. What those leave out is in `docs/research/2026-12-30-handoff-models.md`.
//!
//! So far this crate has only the types and the names of refs. These follow once the types and the specs are reviewed:
//!
//! ```text
//! git::GitStore::open(path: &Path) -> Result<GitStore, Trouble>     and it is a store::Store
//! facts::assess(latest: &Latest, ono: &OnoFacts, product: &impl ProductFacts) -> Assessment
//! pending::rebuild(store: &impl Store, wakes: &[Wake], product: &impl ProductFacts, now: Timestamp)
//!     -> Result<Pending, Trouble>
//! ```
//!
//! - A store numbers each revision and names the digest of the one before it. The writer chooses neither.
//! - `open` refuses a repository that has a worktree, a remote, or its objects elsewhere, and never makes one.
//! - `assess` counts only a reply that was asked for in a later millisecond than the one in which `latest` was read, and that is
//!   about this project, this session and this request. The same goes for what the product saw. It takes the role from the record,
//!   and never from its caller.
//! - For each start `assess` answers two questions apart: whether an agent got the prompt, by ono, and whether what it asks for
//!   was begun, by the product. "Cancelled" answers neither, whoever the prompt was for, and neither does "failed" with
//!   "unknown".
//! - Each fact keeps the span in which it was seen. [`facts::Observed::as_of`] answers for a given moment, or says that this is
//!   unknown.
//! - `rebuild` lists every item of the store and of the wakes, and heeds every wake of an item. It keeps nothing, and fails if an
//!   item could be missing.
//! - How far the work has come is not judged here. That is the product's own matter, by what it retains now.

pub mod facts;
pub mod git;
pub mod names;
pub mod pending;
pub mod record;
pub mod store;
