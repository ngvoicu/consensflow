//! What a new feed names, read through GitHub's API: the file of the feeds branch as the API
//! holds it, never its public address.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use cf_publish::version::{named_release, Channel, Version};
use serde_json::Value;

use super::super::{refused, Error, Release, REPOSITORY};

impl Release<'_> {
    /// The release `channel`'s new feed names, read from the feeds branch through the API
    /// (`repos/<repo>/contents/<path>?ref=<branch>`). A feed that names none is refused: the
    /// prover, run before, holds both files to an authentic release.
    pub(in crate::release) fn named_by(&mut self, channel: Channel) -> Result<Version, Error> {
        let feed = self.feed_name(channel);
        let path = format!(
            "repos/{REPOSITORY}/contents/{}?ref={}",
            self.manifest.path(channel),
            self.manifest.branch
        );
        let said = self.gh(&["api", &path])?;
        let unreadable = |why: String| Error::Answer {
            what: format!("{feed}, as the API holds it"),
            said: why,
        };
        let document: Value =
            serde_json::from_str(&said).map_err(|cause| unreadable(cause.to_string()))?;
        // The API wraps the base64 of a file's bytes in lines.
        let content: String = document
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| unreadable("it gives no content".to_owned()))?
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let bytes = STANDARD
            .decode(content)
            .map_err(|cause| unreadable(cause.to_string()))?;
        named_release(&bytes).ok_or_else(|| {
            refused(format!(
                "{feed} names no release, as the API holds it: run `cf-publish feeds prove`, which says what is wrong with it"
            ))
        })
    }
}
