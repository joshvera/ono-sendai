//! Names and numbers that were checked once, when they came in.

use std::fmt;
use std::io::{self, ErrorKind, Read};
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// A text that is no such name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Malformed {
    pub what: &'static str,
    pub text: String,
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not {}", self.text, self.what)
    }
}

impl std::error::Error for Malformed {}

macro_rules! name {
    ($(#[$doc:meta])* $name:ident, $what:literal, $is_valid:expr) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = Malformed;
            fn try_from(text: String) -> Result<Self, Malformed> {
                let is_valid: fn(&str) -> bool = $is_valid;
                if is_valid(&text) { Ok(Self(text)) } else { Err(Malformed { what: $what, text }) }
            }
        }

        impl TryFrom<&str> for $name {
            type Error = Malformed;
            fn try_from(text: &str) -> Result<Self, Malformed> {
                Self::try_from(text.to_owned())
            }
        }

        impl std::str::FromStr for $name {
            type Err = Malformed;
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::try_from(text)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> String {
                name.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

/// What ono-mcp takes as an ID.
fn is_id(text: &str, min: usize) -> bool {
    (min..=128).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn stored_length(text: &str) -> usize {
    let is_plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    text.bytes().map(|b| if is_plain(b) { 1 } else { 3 }).sum()
}

/// Lowercase letters, digits, `_` and `-`, and the first of them passes `is_first`.
fn is_slug(text: &str, max: usize, is_first: fn(u8) -> bool) -> bool {
    let is_part = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    text.len() <= max && text.bytes().next().is_some_and(is_first) && text.bytes().all(is_part)
}

name!(
    /// ono's ID of a project. It is also part of a name in the store, where each letter in uppercase and each `.` or `:` takes
    /// three characters. A file name has at most 255, so one that is longer than 200 there is refused.
    ProjectId,
    "a project ID",
    |text| is_id(text, 1) && stored_length(text) <= 200
);
impl ProjectId {
    /// As a part of a file's name. No two projects have the same, also where the disk does not tell case apart.
    pub fn as_file_name(&self) -> String {
        let mut name = String::new();
        for byte in self.0.bytes() {
            if byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-') {
                name.push(char::from(byte));
            } else {
                name.push_str(&format!("%{byte:02x}"));
            }
        }
        name
    }
}
name!(
    /// One task in a project. It is also part of a name in the store, and lowercase since a disk may not tell case apart.
    Scope,
    "a scope",
    |text| is_slug(text, 64, |b| b.is_ascii_lowercase() || b.is_ascii_digit())
);
name!(
    /// `<host>:<session>`, as ono names an agent.
    SessionAddress,
    "a session address",
    |text| is_id(text, 3)
        && text
            .split_once(':')
            .is_some_and(|(host, session)| !host.is_empty() && !session.is_empty())
);
name!(
    /// The `requestId` of an `agents_prompt`. Under another one, the same prompt is a second prompt.
    RequestId,
    "a request ID",
    |text| is_id(text, 8)
);
name!(
    /// The `idempotencyKey` of an `agents_create`.
    CreateKey,
    "an idempotency key",
    |text| is_id(text, 8)
);
name!(
    /// What a field of a product's receipt is called. It is a name, and never the value.
    FieldName,
    "a field name",
    |text| is_slug(text, 64, |b| b.is_ascii_lowercase())
);
name!(
    /// What the product calls a kind of action that it starts itself.
    ActionKind,
    "a kind of action",
    |text| is_slug(text, 64, |b| b.is_ascii_lowercase())
);
name!(
    /// Where the product notes what became of an action that it started itself. Only the product knows how to read it.
    ReceiptId,
    "a receipt",
    |text| (1..=1024).contains(&text.len()) && !text.contains(char::is_control)
);
name!(
    /// Given to a start by the product, and never to another one of the same task.
    StartId,
    "a start ID",
    |text| is_id(text, 1)
);
name!(
    /// Given to a request by its writer, and never to another one of the same task.
    OperationId,
    "an operation ID",
    |text| is_id(text, 8)
);
name!(
    /// What a store calls one revision, such as the ID of a commit. Only that store can read it.
    Position,
    "a position",
    |text| is_id(text, 1)
);
name!(
    /// Where the product finds a content. Only the product knows how to read it.
    Locator,
    "a locator",
    |text| (1..=1024).contains(&text.len()) && !text.contains(char::is_control)
);
name!(
    /// A worker role that the project defines.
    RoleName,
    "a role of one worker",
    |text| is_slug(text, 32, |b| b.is_ascii_lowercase())
        && text != "orchestrator"
        && text != "worker"
);
name!(
    /// SHA-256, in lowercase hexadecimal digits.
    Digest,
    "a SHA-256 digest",
    |text| text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
);

impl Digest {
    /// Of these bytes.
    pub fn of(bytes: &[u8]) -> Self {
        Self(hex(&Sha256::digest(bytes)))
    }

    /// Of all that is left to read there. None of it is kept, however much that is.
    pub fn of_all(mut from: impl Read) -> io::Result<Self> {
        let mut sum = Sha256::new();
        let mut part = [0; 64 * 1024];
        loop {
            match from.read(&mut part) {
                Ok(0) => return Ok(Self(hex(&sum.finalize()))),
                Ok(count) => sum.update(&part[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whoever holds it answers for the task. It is never a session, since a role goes from one to the next.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "String", into = "String")]
pub enum Role {
    Orchestrator,
    Custom(RoleName),
}

impl TryFrom<String> for Role {
    type Error = Malformed;
    fn try_from(text: String) -> Result<Self, Malformed> {
        if text == "orchestrator" {
            Ok(Self::Orchestrator)
        } else {
            RoleName::try_from(text).map(Self::Custom)
        }
    }
}

impl From<Role> for String {
    fn from(role: Role) -> String {
        match role {
            Role::Orchestrator => "orchestrator".to_owned(),
            Role::Custom(name) => name.into(),
        }
    }
}

/// Of a record. The first is 1, and there are no gaps.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Revision(NonZeroU32);

impl Revision {
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    pub fn new(number: u32) -> Option<Self> {
        NonZeroU32::new(number).map(Self)
    }

    pub fn get(self) -> u32 {
        self.0.get()
    }

    /// None after the last number there is.
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// In milliseconds since 1970, by the clock of the process that asks.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Timestamp(pub u64);
