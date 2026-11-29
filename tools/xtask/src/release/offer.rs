//! The offer of a published release, the step `release alpha` and `release promote` take once
//! the tag's Release run ended green, and `cargo xtask release offer X.Y.Z[-alpha.N]` alone, for
//! a release tagged by hand (3.0.6):
//!
//! 1. upstream's main, its commit recorded: the code that moves feeds is main's;
//! 2. CI passed that commit, by the rule the tag's gate holds a commit to;
//! 3. a run of the Feeds workflow (`feeds.yml`, `operation=offer`, `tag=v<version>`) asked for
//!    on main, checked to be of that commit, and watched to its end: main's `cf-publish feeds
//!    offer` moves the new feeds the release serves, forward only;
//! 4. `cf-publish feeds prove --tag v<version>`: every public address serves what the API
//!    holds, and each feed the release serves names it or a later authentic release;
//! 5. a release that is its channel's bridge ends by saying the freeze of the old feed, which
//!    is started by hand and watched, and stops there.
//!
//! An offer that ran before is no harm: the Feeds run keeps a feed that names the release
//! already, and the proof is the same.

use cf_publish::rule::Offer;

use super::github::Left;
use super::{first_word, parsed, refused, short, Error, Release};

/// What `left` says to do, after an error of a step that is not a refusal of its own.
fn stopped(error: Error, left: Left) -> Error {
    match error {
        Error::Refused(_) => error,
        other => refused(format!("{other}; {}", left.then(None))),
    }
}

/// A release offered.
pub(super) struct Offered {
    /// The run of the Feeds workflow that offered it.
    pub run: u64,
    /// The commit of main it ran on.
    pub main: String,
}

impl Release<'_> {
    /// Steps 1 to 4 for the published release of `version`.
    pub(super) fn offer(&mut self, version: &str) -> Result<Offered, Error> {
        let left = Left::Offer(version);
        let said = self
            .git(&["ls-remote", "upstream", "refs/heads/main"])
            .map_err(|error| stopped(error, left))?;
        let main = first_word(&said);
        if main.is_empty() {
            return Err(refused(format!(
                "upstream has no main to offer v{version} from; {}",
                left.then(None)
            )));
        }
        self.say(&format!(
            "offer: v{version} from main at {}, as upstream has it",
            short(&main)
        ));
        self.ci_passed(&main, left)
            .map_err(|error| stopped(error, left))?;
        let run = self
            .feeds_run(&main, version)
            .map_err(|error| stopped(error, left))?;
        let proved = match self
            .prove(Some(version), None)
            .map_err(|error| stopped(error, left))?
        {
            Ok(proved) => proved,
            Err(why) => {
                return Err(refused(format!(
                    "feeds run {run} ended green, yet `cf-publish feeds prove --tag v{version}` does not hold: \
                     {why}\n{}",
                    left.then(Some(run))
                )))
            }
        };
        self.say(&format!("prove: {proved}"));
        Ok(Offered { run, main })
    }

    /// What is said of an offer done: the feeds it is on, and the run that put it there.
    pub(super) fn offered_words(&self, version: &str, offered: &Offered) -> Result<String, Error> {
        let ours = parsed(version)?;
        let feeds: Vec<String> = Offer::of(&ours, &self.manifest)
            .served()
            .into_iter()
            .map(|channel| self.feed_name(channel))
            .collect();
        Ok(format!(
            "feeds run {} offered it from main at {} on {}, and the feeds prove",
            offered.run,
            short(&offered.main),
            feeds.join(" and ")
        ))
    }
}

/// `release offer`: the published release of `version` offered on its new feeds, and proved.
pub(super) fn release(release: &mut Release, version: &str) -> Result<String, Error> {
    let offered = release.offer(version)?;
    let mut done = format!(
        "offered v{version}: {}\n",
        release.offered_words(version, &offered)?
    );
    if let Some(freeze) = release.freeze_words(version)? {
        done += &freeze;
    }
    Ok(done)
}
