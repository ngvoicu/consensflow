//! agy releases tested and the release its CLI names.

use crate::shared::pattern::compile;
use regex::Regex;
use std::sync::LazyLock;

/// The release of the Mac's live check (T-2495, `research/harness-facts-r1-agy.md`); the
/// signed-in recordings of `tests/fixtures/agy/live` are 1.5.13's. agy updates itself, and no
/// oldest release is known.
pub(crate) const NEWEST_TESTED: &str = "1.5.20";

/// `agy --version`: one line that is the release alone (the real CLI's, 1.5.20 on the Mac, and
/// the stand-in's).
static LINE: LazyLock<Regex> = LazyLock::new(|| compile(r"^([0-9]+\.[0-9]+\.[0-9]+)$"));

/// The one whole version line in the CLI's answer, if there is exactly one.
pub(crate) fn release(said: &str) -> Option<&str> {
    let mut found = said
        .lines()
        .filter_map(|line| LINE.captures(line)?.get(1).map(|m| m.as_str()));
    let only = found.next()?;
    found.next().is_none().then_some(only)
}
