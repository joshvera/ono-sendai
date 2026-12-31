//! What the drives have to see of the memory, since a second connection shows
//! only the database. They ask the state itself and are told nothing else.
use crate::Record;
use std::path::Path;

impl Record {
    /// Whether what this session has named, as it is in memory now, would take
    /// something out of this text, which marks nothing itself.
    #[doc(hidden)]
    pub fn knows(&self, session: &str, text: &str) -> bool {
        self.sessions
            .get(session)
            .is_some_and(|memory| memory.secrets.redact_text(text) != text)
    }

    /// Whether the file at this path is one that a session goes on with.
    #[doc(hidden)]
    pub fn follows(&self, path: &Path) -> bool {
        self.sessions.values().any(|memory| memory.follows(path))
    }

    /// Whether the file at this path is not opened, as a second copy.
    #[doc(hidden)]
    pub fn passes_over(&self, path: &Path) -> bool {
        self.sessions
            .values()
            .any(|memory| memory.passes_over(path))
    }
}
