//! How the revisions are kept in Git. No other module knows of it.
//!
//! The repository is the product's: bare, on one machine, apart from every source checkout, and never pushed. Only plumbing
//! touches it, so there is no index, no checkout, no branch that moves and no network.
//!
//! - Each item has the ref [`ref_of`]. It leads to the commit of the latest revision.
//! - The commit of revision 1 has no parent. Every other one has a single parent, the commit of the revision before.
//! - Its tree has two files: `record.json`, a [`crate::record::Record`], and `operation.json`, a [`Published`].
//! - Its author, its date and its message are always the same, so that one request always gives one commit. When it was made
//!   is not known, and nobody is named.
//!
//! What Git does and does not promise was probed in `docs/research/2026-12-30-git-as-a-store.md`.

use serde::{Deserialize, Serialize};

use crate::names::{Digest, OperationId, ProjectId, Scope};
use crate::record::Item;

/// Every ref of this crate is below it, and nothing else is.
pub const NAMESPACE: &str = "refs/ono-handoff/v1/";

/// `operation.json`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub operation: OperationId,
    /// SHA-256 of the bytes of `record.json`. Git's own ID of that file is something else.
    pub record: Digest,
}

/// `refs/ono-handoff/v1/<project>/<scope>`. In the project, each byte but `a-z`, `0-9`, `_` and `-` is `%` and two digits: Git
/// refuses some of them in a name, and a disk may not tell uppercase from lowercase.
pub fn ref_of(item: &Item) -> String {
    let mut name = String::from(NAMESPACE);
    for byte in item.project.as_str().bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-') {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("%{byte:02x}"));
        }
    }
    name.push('/');
    name.push_str(item.scope.as_str());
    name
}

/// None if [`ref_of`] never gives this name.
pub fn item_of(name: &str) -> Option<Item> {
    let (project, scope) = name.strip_prefix(NAMESPACE)?.split_once('/')?;
    let mut parts = project.split('%');
    let mut text = parts.next()?.to_owned();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        text.push(char::from(u8::from_str_radix(code, 16).ok()?));
        text.push_str(rest);
    }
    let item = Item {
        project: ProjectId::try_from(text).ok()?,
        scope: Scope::try_from(scope).ok()?,
    };
    // One item has one name.
    (ref_of(&item) == name).then_some(item)
}
