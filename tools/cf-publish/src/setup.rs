//! The setup of the third generation of feeds, made once, by hand, before either bridge ships:
//! `cf-publish feeds setup`. It reads `feed-alpha` and `feed-stable`, then makes `feed2-alpha` and
//! `feed2-stable` serve exactly their bytes, then checks each new feed against the old one byte for
//! byte. So an app that reads a new endpoint never meets a 404, whichever bridge ships first, and
//! no release ever makes a feed.
//!
//! Every read comes before any write: a new feed that already holds other bytes refuses the
//! setup with nothing written, and so does an old feed that is not there, serves nothing, or
//! cannot be read (a 404 or a failure is never an empty feed). Run again with the same bytes it
//! changes nothing.

use std::fs;
use std::path::Path;

use crate::checks::usable_problems;
use crate::failure::Failure;
use crate::gh::{Gh, ReleaseState, Runner};
use crate::manifest::Manifest;
use crate::publish::LATEST;
use crate::read::{Patience, Reader};
use crate::version::{named_release, Channel};

/// What the setup is done through.
pub struct SetupMeans<'a> {
    pub gh: &'a dyn Gh,
    /// Where each call, and what the setup decides, is said.
    pub log: &'a dyn Fn(&str),
}

/// What is to be done for a channel: the old feed's bytes, and the new feed as it is.
struct Channeled {
    old: String,
    new: String,
    bytes: Vec<u8>,
    state: Option<ReleaseState>,
}

/// What the setup did for one new feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// The feed was made and given its latest.json.
    Made,
    /// The feed was there without a latest.json, and was given one.
    Filled,
    /// The feed already served those bytes.
    Kept,
}

impl std::fmt::Display for Done {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Done::Made => "made",
            Done::Filled => "filled",
            Done::Kept => "kept",
        })
    }
}

/// The new feeds, in the order the manifest names the channels, made to serve what the old ones
/// serve: what was done to each. `dir` is a folder the setup may write its scratch in.
pub fn setup_feeds(
    manifest: &Manifest,
    base: &str,
    repo: &str,
    patience: Patience,
    means: &SetupMeans,
    dir: &Path,
    dry_run: bool,
) -> Result<Vec<(String, Done)>, Failure> {
    let Some(guard) = &manifest.guard else {
        return Err(Failure::new(
            "app/feeds.json names no guard, so there are no new feeds to make",
        ));
    };
    let runner = Runner::new(means.gh, dir, means.log);
    // What is decided is read through the API, as GitHub holds each asset.
    let reads = Reader::through(means.gh, repo, patience);
    let mut problems = Vec::new();
    let mut channels = Vec::new();
    for channel in Channel::ALL {
        let old = manifest.feeds.of(channel);
        let new = guard.feeds.of(channel);
        let bytes = match old_bytes(&runner, &reads, base, old) {
            Ok(bytes) => bytes,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let state = match runner.state(new) {
            Ok(Some(state)) => Some(state),
            // A lookup that finds nothing is asked again another way before a feed is made: one
            // that missed a release that is there would make it fail after the other was made.
            Ok(None) => match runner.confirmed_missing(repo, new) {
                Ok(true) => None,
                Ok(false) => {
                    problems.push(format!(
                        "{new} was not found and was found: it is not known whether it exists, and nothing is made until it is"
                    ));
                    continue;
                }
                Err(cause) => {
                    problems.push(format!("{new} cannot be looked at: {cause}"));
                    continue;
                }
            },
            Err(cause) => {
                problems.push(format!("{new} cannot be looked at: {cause}"));
                continue;
            }
        };
        if state.as_ref().is_some_and(|state| state.draft) {
            problems.push(format!(
                "{new} is a draft, which no app sees: it is left as it is"
            ));
            continue;
        }
        if let Some(state) = &state {
            if let Some(problem) = new_problem(&reads, base, new, &bytes, state) {
                problems.push(problem);
                continue;
            }
        }
        channels.push(Channeled {
            old: old.to_string(),
            new: new.to_string(),
            bytes,
            state,
        });
    }
    if !problems.is_empty() {
        return Err(Failure::new(format!(
            "the new feeds were not made, and nothing was written:\n- {}",
            problems.join("\n- ")
        )));
    }
    let mut done = Vec::new();
    for channel in &channels {
        let did = match &channel.state {
            Some(state) if state.has(LATEST) => Done::Kept,
            Some(_) => Done::Filled,
            None => Done::Made,
        };
        if did != Done::Kept && !dry_run {
            make(&runner, channel, dir, did)?;
        }
        done.push((channel.new.clone(), did));
    }
    if dry_run {
        return Ok(done);
    }
    // Each new feed holds what its old one holds, byte for byte, and the old ones are as they
    // were (as GitHub holds them); then the public downloads are looked at, last, waiting for the
    // CDN, and they decide nothing.
    let reads = Reader::through(means.gh, repo, patience);
    let public = Reader::new(patience);
    let mut wrong = Vec::new();
    for channel in &channels {
        for (feed, wanted) in [
            (&channel.new, &channel.bytes),
            (&channel.old, &channel.bytes),
        ] {
            let url = format!("{base}/{feed}/{LATEST}");
            match reads.feed(&url, wanted) {
                Ok(body) if body == *wanted => {}
                Ok(_) => {
                    wrong.push(format!(
                        "{feed} does not hold what {} held when it was read",
                        channel.old
                    ));
                    continue;
                }
                Err(refusal) => {
                    wrong.push(format!("{feed} cannot be read ({})", refusal.why));
                    continue;
                }
            }
            match public.feed(&url, wanted) {
                Ok(body) if body == *wanted => {}
                Ok(_) => wrong.push(format!("{feed} is not downloaded as GitHub holds it")),
                Err(refusal) => wrong.push(format!(
                    "{feed} cannot be downloaded ({}) to confirm what GitHub holds",
                    refusal.why
                )),
            }
        }
    }
    if wrong.is_empty() {
        Ok(done)
    } else {
        Err(Failure::new(format!(
            "the new feeds were made, and do not check:\n- {}",
            wrong.join("\n- ")
        )))
    }
}

/// The bytes the old feed serves, or why it cannot be a source.
fn old_bytes(runner: &Runner, reads: &Reader, base: &str, old: &str) -> Result<Vec<u8>, String> {
    match runner.state(old) {
        Ok(Some(state)) if state.has(LATEST) => {}
        Ok(_) => {
            return Err(format!(
                "{old} does not exist or holds no {LATEST}: it is not an empty feed to copy"
            ))
        }
        Err(cause) => return Err(format!("{old} cannot be looked at: {cause}")),
    }
    let bytes = reads
        .served(&format!("{base}/{old}/{LATEST}"))
        .map_err(|refusal| format!("{old} cannot be read ({})", refusal.why))?;
    if named_release(&bytes).is_none() {
        return Err(format!(
            "{old} serves something that is not a latest.json naming a release"
        ));
    }
    let unusable = usable_problems(&bytes, None, None);
    if !unusable.is_empty() {
        return Err(format!(
            "{old} serves a latest.json the apps cannot use ({}): it is not copied",
            unusable.join("; ")
        ));
    }
    Ok(bytes)
}

/// Why the new feed `new`, which is there as `state`, cannot be left as it is.
fn new_problem(
    reads: &Reader,
    base: &str,
    new: &str,
    bytes: &[u8],
    state: &ReleaseState,
) -> Option<String> {
    if !state.has(LATEST) {
        let leftovers = state.assets.iter().map(|asset| asset.name.as_str());
        let leftovers: Vec<&str> = leftovers.collect();
        return (!leftovers.is_empty()).then(|| {
            format!(
                "{new} holds {} and no {LATEST}: it is left as it is",
                leftovers.join(", ")
            )
        });
    }
    match reads.served(&format!("{base}/{new}/{LATEST}")) {
        Err(refusal) => Some(format!(
            "{new} cannot be read ({}): it is not known whether it holds other bytes",
            refusal.why
        )),
        Ok(held) if held == bytes => None,
        Ok(held) => Some(format!(
            "{new} already holds other bytes ({}): it is left as it is",
            named_release(&held)
                .map_or_else(|| "no release".to_string(), |named| named.to_string())
        )),
    }
}

/// Makes `channel`'s new feed, or fills it, with the bytes of the old one.
fn make(runner: &Runner, channel: &Channeled, dir: &Path, did: Done) -> Result<(), Failure> {
    fs::write(dir.join(LATEST), &channel.bytes)
        .map_err(|cause| Failure::new(format!("could not write {LATEST}: {cause}")))?;
    let new = channel.new.as_str();
    if did == Done::Made {
        let name = new.split_once('-').map_or(new, |(_, name)| name);
        let mut letters = name.chars();
        let label: String = letters
            .next()
            .map(|first| first.to_uppercase().chain(letters).collect())
            .unwrap_or_default();
        let title = format!("{label} update feed");
        runner.must(
            &[
                "release",
                "create",
                new,
                "--prerelease",
                "--title",
                &title,
                "--notes",
                "The latest.json installed apps read on this channel. Do not delete.",
            ],
            &format!("making the feed {new}"),
        )?;
    }
    runner.must(
        &["release", "upload", new, LATEST],
        &format!("uploading {LATEST} to {new}"),
    )?;
    Ok(())
}
