//! The publisher's prover, as the release commands run it: `cf-publish feeds prove`, built
//! from the checkout's tree by cargo and run to its end through the machine's process runner.
//! It is the one check of what the public addresses serve. It writes nothing; it reads the
//! state through the API, then every public address as an app does, until each serves exactly
//! what the API holds, so it can take minutes. These commands read no feed of their own.

use std::path::Path;

use super::{Error, Release, REPOSITORY};
use crate::process::Invocation;

/// How cargo builds and starts the publisher of the checkout's tree.
pub(super) const PUBLISHER: [&str; 8] = [
    "run",
    "-q",
    "--locked",
    "-p",
    "cf-publish",
    "--bin",
    "cf-publish",
    "--",
];

impl Release<'_> {
    /// `cf-publish feeds prove`, with `--tag v<version>` where a release is named, and
    /// `--held <list>` where the files of it were checked: what it said of the proof when it
    /// holds, or why it does not.
    pub(super) fn prove(
        &mut self,
        version: Option<&str>,
        held: Option<&Path>,
    ) -> Result<Result<String, String>, Error> {
        let tag = version.map(|version| format!("v{version}"));
        let mut words = vec!["feeds", "prove", "--repo", REPOSITORY];
        if let Some(tag) = &tag {
            words.extend(["--tag", tag.as_str()]);
        }
        let list = held.map(|held| held.to_string_lossy().into_owned());
        if let Some(list) = &list {
            words.extend(["--held", list.as_str()]);
        }
        let invocation = Invocation::new("cargo", &self.root)
            .args(PUBLISHER)
            .args(words.iter().copied());
        let shown = format!("cf-publish {}", words.join(" "));
        self.say(&format!(
            "prove: `{shown}`, until every public address serves what the API holds"
        ));
        let answered = self.system.capture(&invocation)?;
        if answered.code == 0 {
            return Ok(Ok(proof_of(&answered.stdout)));
        }
        let said = answered.stderr.trim();
        let said = said.strip_prefix("feeds: ").unwrap_or(said);
        Ok(Err(if said.is_empty() {
            format!(
                "`{shown}` ended with status {} and said nothing",
                answered.code
            )
        } else {
            said.to_owned()
        }))
    }
}

/// What the prover said of a proof that holds: its own lines, not the calls it logged.
fn proof_of(stdout: &str) -> String {
    let lines: Vec<&str> = stdout
        .lines()
        .map(|line| line.strip_prefix("feeds: ").unwrap_or(line).trim())
        .filter(|line| !line.is_empty() && !line.starts_with("gh "))
        .collect();
    if lines.is_empty() {
        "it holds".to_owned()
    } else {
        lines.join("; ")
    }
}
