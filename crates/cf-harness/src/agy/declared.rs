//! agy releases tested and the release its CLI names.

use crate::shared::pattern::compile;
use regex::Regex;
use std::sync::LazyLock;

/// The release the signed-in recordings of `tests/fixtures/agy/live` were made on (T-1861,
/// `research/harness-facts-r1-agy.md`). agy updates itself, and no oldest release is known.
pub(crate) const NEWEST_TESTED: &str = "1.5.13";

/// `agy --version` as the stand-in answers it: one line that is the release alone. What the real
/// CLI prints around it is not recorded.
static LINE: LazyLock<Regex> = LazyLock::new(|| compile(r"^([0-9]+\.[0-9]+\.[0-9]+)$"));

/// The one whole version line in the CLI's answer, if there is exactly one.
pub(crate) fn release(said: &str) -> Option<&str> {
    let mut found = said
        .lines()
        .filter_map(|line| LINE.captures(line)?.get(1).map(|m| m.as_str()));
    let only = found.next()?;
    found.next().is_none().then_some(only)
}
