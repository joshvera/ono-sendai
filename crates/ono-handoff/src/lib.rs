//! Lets a new holder of a role recover an active handoff without the transcript of the holder before it.
//!
//! The product publishes a [`record::Record`] for each task: which decision and acceptance count, and what was
//! started. Whoever holds the role next reads the latest one, asks ono and the product what is the case now, and is told what
//! is known, what is not, and which task that holds. Nothing here starts, repeats, cancels or permits anything.
//!
//! What ono answers was probed in `docs/research/2026-12-30-what-ono-answers-a-new-holder.md`, and what Git does in
//! `docs/research/2026-12-30-git-as-a-store.md`. The rules are `specs/handoff-recovery.spock`, `specs/handoff-answers.spock`,
//! `specs/handoff-unconfirmed-start.spock` and `specs/handoff-store.spock`. What those leave out is in `docs/research/2026-12-30-handoff-models.md`.
//!
//! A caller needs three things: a [`store::Store`], which is [`git::GitStore`], then [`facts::assess`] for one task, and
//! [`pending::rebuild`] for the list of all.
//!
//! - A store numbers each revision and names the digest of the one before it. The writer chooses neither.
//! - `GitStore::open` refuses a repository that has a worktree, a remote, or its objects elsewhere, and never makes one.
//! - `assess` counts only a reply that was asked for in a later millisecond than the one in which `latest` was read, and that is
//!   about this project, this session and this request. The same goes for what the product saw. It takes the role from the record,
//!   and never from its caller.
//! - For each start `assess` answers two questions apart: whether an agent got the prompt, by ono, and whether what it asks for
//!   was begun, by the product. "Cancelled" answers neither, whoever the prompt was for, and neither does "failed" with
//!   "unknown".
//! - No start is cleared before the product has answered about it, by a look that counts. **A product that has looked and found nothing
//!   says so**, with one [`facts::Why::NoEvidence`]. An empty list says that nobody has looked, and holds the start.
//! - Each fact keeps the span in which it was seen. [`facts::Observed::as_of`] answers for a given moment, or says that this is
//!   unknown.
//! - `rebuild` lists every task of the store and of the wakes, and heeds every wake of a task. It keeps nothing, and fails if a
//!   task could be missing.
//! - Some starts are held for good: see [`facts::Hold::Start`]. A task leaves the list all the same once the product says that its
//!   work is over. That is a decision of a person or of the owner, and proves nothing of the start.
//! - [`store::Whole::offer_behind`] looks up the offer in the revision that brought an ordinary start. The offer of a
//!   late start is unknown, whatever the writer claims or the revision names.
//! - ono asks a project through a program of its own, for which [`adapter`] has the lines, the trait and the function.
//! - How far the work has come is not judged here. That is the product's own matter, by what it retains now.
//!
//! RFD 0017 adds [`inbox::Entry`] and [`git::inbox`] beside those records. Local presence gives no receipt from
//! the project. The entry rules and the drive against a real repository are in `specs/handoff-entries.spock`.
//! `specs/handoff-record-link.spock` drives the host and account commitment protocol of RFD 0016 section 9.

pub mod adapter;
pub mod facts;
pub mod git;
pub mod history;
pub mod inbox;
pub mod names;
pub mod offer;
pub mod pending;
pub mod record;
mod replies;
pub mod store;
