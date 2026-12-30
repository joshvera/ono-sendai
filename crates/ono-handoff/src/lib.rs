//! Lets a new holder of a role recover an active handoff without the transcript of the holder before it.
//!
//! The product publishes a [`record::Record`] for each item of work: which decision and acceptance count, and what was
//! started. Whoever holds the role next reads the latest one, asks ono and the product what is the case now, and is told what
//! is known, what is not, and which item that holds. Nothing here starts, repeats, cancels or permits anything.
//!
//! What ono answers was probed in `docs/research/2026-12-30-what-ono-answers-a-new-holder.md`. The rules are
//! `specs/handoff-recovery.spock` and `specs/handoff-files.spock`.
//!
//! So far this crate has only the types. These functions follow once the types and the specs are reviewed:
//!
//! ```text
//! files::publish(root: &Path, expected_previous: Option<Revision>, item: Item, next: Contents)
//!     -> Result<Latest, PublishError>
//! files::read(root: &Path, item: &Item, wake: Option<&Wake>, now: Timestamp) -> Result<Latest, Trouble>
//! facts::assess(latest: &Latest, ono: &OnoFacts, product: &impl ProductFacts) -> Assessment
//! ```
//!
//! - `publish` numbers the revision and names the digest of the one before it. The caller chooses neither.
//! - `assess` counts only a reply that was asked for after `latest` was read, and that is about this project, this session and
//!   this request. It takes the role from the record, and never from its caller.
//! - Each fact keeps the time at which it was observed. [`facts::Observed::as_of`] answers for another moment, or says that
//!   this is unknown.
//! - How far the work has come is not judged here. That is the product's own matter, by what it retains now.

pub mod facts;
pub mod files;
pub mod names;
pub mod record;
