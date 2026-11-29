//! What a step that could not finish says: the words a person reads, as the
//! scripts this replaces said them. A problem found in the feeds is not one of
//! these (it is a line the checks return); this is the run itself stopping.

use std::fmt;
use std::io;

/// Why a step stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    message: String,
    moved: bool,
}

impl Failure {
    /// A failure that says `message`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            moved: false,
        }
    }

    /// A failure that says the state moved under the run: a later read of something the run had
    /// read says something else ([`crate::record`]).
    pub fn moved(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            moved: true,
        }
    }

    /// Whether the state moved under the run.
    pub fn is_moved(&self) -> bool {
        self.moved
    }

    /// The same failure, with `words` before what it says.
    pub fn after(self, words: &str) -> Self {
        Self {
            message: format!("{words}{}", self.message),
            moved: self.moved,
        }
    }

    /// The words.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

impl From<io::Error> for Failure {
    /// What could not be written to the console, or read from the disk without
    /// a word of context: the system's own.
    fn from(cause: io::Error) -> Self {
        Self::new(cause.to_string())
    }
}
