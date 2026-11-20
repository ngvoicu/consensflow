//! What agy's conversation says: not read yet. agy keeps its conversations in a protobuf store
//! and a summary database under `~/.gemini/antigravity-cli` that ConsensFlow does not read, and
//! its hooks' payloads (`hook_capture`) have not been seen from a run that signed in (T-1861 step
//! 2). Until then a reader answers that the record cannot be read, which the engine never takes
//! for a turn's end or for rest: an agy window is not delivered to on a guess.

use std::sync::Arc;

use cf_base::env::Env;

use crate::records::Options;
use crate::shared::record::cache::Look;
use crate::shared::record::reading::Reading;

/// The reason every look gives.
pub const NOT_READ: &str =
    "agy's conversation record is not read yet: its hook payloads have not been recorded from a signed-in run";

struct Unread;

impl Look for Unread {
    fn look(&mut self, _options: &Options, _now_ms: i64) -> Arc<Reading> {
        Arc::new(Reading::Unknown(NOT_READ.to_owned()))
    }
}

/// The reader of conversation `session`.
pub fn reader(_session: &str, _env: &Env) -> Box<dyn Look + Send> {
    Box::new(Unread)
}

#[cfg(test)]
mod tests;
