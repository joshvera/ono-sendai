//! For which offer of a role's inbox a start was made (RFD 0016, section 6).
//!
//! A revision that brings new starts names that offer in its evidence, once, as `ono-offer:<digest of the entry>` with the same
//! digest as its `sha256`. That says something of the starts that this very revision brings, and of no other start.

use crate::names::Digest;
use crate::record::{ContentRef, Record};

const SCHEME: &str = "ono-offer:";

/// Why nobody can say for which offer a start was made. It neither permits nor forbids anything, and holds no task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoOffer {
    Late,
    /// The revision that brought the start names none.
    None,
    /// It names several.
    Several,
    /// It names one in another way than the only right one: with two digests, with none, or as the decision or the acceptance.
    Misnamed,
    /// The history does not have that revision. A sound one always does.
    NoRevision,
}

/// Whether this is meant as a reference to an offer, also if its form is wrong. A project knows nothing of such a one.
pub fn is_offer(content: &ContentRef) -> bool {
    content.locator.as_str().starts_with(SCHEME)
}

/// The offer that this revision names.
pub fn named_by(record: &Record) -> Result<Digest, NoOffer> {
    let contents = record.contents();
    if is_offer(&contents.decision) || is_offer(&contents.acceptance) {
        return Err(NoOffer::Misnamed);
    }
    let mut offers = contents.evidence.iter().filter(|content| is_offer(content));
    let offer = offers.next().ok_or(NoOffer::None)?;
    if offers.next().is_some() {
        return Err(NoOffer::Several);
    }
    let named = offer.locator.as_str().strip_prefix(SCHEME);
    if named != Some(offer.sha256.as_str()) {
        return Err(NoOffer::Misnamed);
    }
    Ok(offer.sha256.clone())
}
