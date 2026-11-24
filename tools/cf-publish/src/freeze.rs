//! `feeds freeze --channel <c>`, once at each bridge: the old feed's last write.
//!
//! GitHub gives no atomic replacement of a release's file, and the old feed's address is fixed in
//! the apps already shipped, so this is the one place a feed can lack its file: between two
//! renames. The command makes that window one call wide and only ever moves forward.
//!
//! 1. **Plan:** the bridge is public, valid, at 13.5 at most, and already offered on the new feed.
//!    The old feed is authentic and names an older release.
//! 2. Upload the bridge's `latest.json` as `latest.next.json`, and hold it to the bridge's bytes
//!    through the API. The public address is untouched so far; a bad upload is deleted and sent
//!    again.
//! 3. Rename `latest.json` to `latest.previous.json`. **The window opens.**
//! 4. Rename `latest.next.json` to `latest.json`. **The window closes.** This call is asked again,
//!    with waits, far longer than any other; it is never undone.
//! 5. Delete `latest.previous.json`. Confirm through the API. Prove. Title the feed "pinned".
//!    Prove again.
//!
//! **Recovery is the same command.** It reads which of the three names are there and which bytes
//! each holds, and goes forward from that state. Where a rename's answer was lost and the state
//! cannot be read, it tries step 4 first: GitHub refuses it while the old `latest.json` is still
//! there, which says step 3 is still to do. Whenever the feed has no `latest.json`, the verified
//! new file becomes it. It never deletes the staged file while the feed lacks its file.
//!
//! What stays possible: if the process is stopped between steps 3 and 4, or step 4 keeps failing,
//! the old feed answers 404 until the command is run again. The apps that ask meanwhile say the
//! feed is unavailable and ask again later; none is stranded and none is offered anything wrong.
//! So the freeze is run attended, and its failure says in its first line that the feed is in the
//! window and what to run.

use std::fs;
use std::thread;
use std::time::Duration;

use crate::api::Asset;
use crate::failure::Failure;
use crate::manifest::{Manifest, OldFeed};
use crate::offer::Means;
use crate::prove::prove;
use crate::rule::{minimum_problems, Offer};
use crate::state::{named, new_problems, old_problems, read, LATEST};
use crate::valid::document_problems;
use crate::version::{Channel, Version};

/// The staged file, and the file kept aside while the feed is in the window.
pub const NEXT: &str = "latest.next.json";
pub const PREVIOUS: &str = "latest.previous.json";

/// How many times the closing rename is asked, and how long the longest wait between asks is.
const CLOSE_ASKS: u32 = 20;
const LONGEST_WAIT: Duration = Duration::from_secs(15);
/// How many times in a row the state may fail to be read before the command stops.
const UNREAD_ASKS: u32 = 5;

/// What `freeze` did for a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frozen {
    /// The feed was moved to the bridge by this run.
    Written,
    /// The feed already named the bridge: nothing of its files was written.
    Already,
}

/// What an old feed's release holds, classified by bytes.
#[derive(Clone, Debug)]
struct Seen {
    latest: Option<(Asset, Vec<u8>)>,
    next: Option<(Asset, Vec<u8>)>,
    previous: Option<(Asset, Vec<u8>)>,
}

/// The words a failure inside the window starts with.
fn window(feed: &str, channel: Channel) -> String {
    format!(
        "THE FEED {feed} HAS NO {LATEST}: it is in the freeze's window; run `cf-publish feeds freeze --channel {}` again, now.",
        channel.name()
    )
}

/// The bridge, as the plan read it.
struct Bridged {
    bytes: Vec<u8>,
}

fn label_of(feed: &str) -> String {
    let name = feed.split_once('-').map_or(feed, |(_, name)| name);
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The title and the notes of a pinned feed: `successor` is the address the apps go on to read.
fn pinned_words(feed: &str, bridge: &Version, successor: &str) -> (String, String) {
    (
        format!("{} update feed, pinned", label_of(feed)),
        format!(
            "Pinned to ConsensFlow {bridge}, the last release this feed serves: the apps before it read this feed and install it, and from it on read {successor}. Never move this feed, and never delete this release or the one it names."
        ),
    )
}

fn read_seen(means: &Means, feed: &OldFeed) -> Result<Seen, Failure> {
    let releases = means.api.releases()?;
    let release = releases.public(&feed.name)?.cloned().ok_or_else(|| {
        Failure::new(format!(
            "the old feed {} is not a public release",
            feed.name
        ))
    })?;
    let held = |name: &str| -> Result<Option<(Asset, Vec<u8>)>, Failure> {
        match release.asset(name) {
            None => Ok(None),
            Some(asset) => Ok(Some((asset.clone(), means.api.bytes(asset)?))),
        }
    };
    let (latest, next, previous) = (held(LATEST)?, held(NEXT)?, held(PREVIOUS)?);
    for asset in &release.assets {
        if ![LATEST, NEXT, PREVIOUS].contains(&asset.name.as_str()) {
            return Err(Failure::new(format!(
                "the old feed {} holds {}, which no freeze made: nothing is changed",
                feed.name, asset.name
            )));
        }
    }
    Ok(Seen {
        latest,
        next,
        previous,
    })
}

/// Whether the bytes are the `latest.json` of the earlier release they name, below the bridge.
fn earlier(means: &Means, bytes: &[u8], bridge: &Version) -> Result<bool, Failure> {
    let Some(version) = named(bytes) else {
        return Ok(false);
    };
    if version >= *bridge {
        return Ok(false);
    }
    let tag = format!("v{version}");
    let releases = means.api.releases()?;
    let Some(release) = releases.public(&tag)? else {
        return Ok(false);
    };
    let Some(asset) = release.asset(LATEST) else {
        return Ok(false);
    };
    Ok(means.api.bytes(asset)? == bytes)
}

fn upload(means: &Means, tag: &str, name: &str, bytes: &[u8]) -> Result<(), Failure> {
    let dir = means.api.runner().dir();
    let target = dir.join(name);
    fs::write(&target, bytes)
        .map_err(|cause| Failure::new(format!("could not write {name}: {cause}")))?;
    let made = means.api.release(
        &["upload", tag, name],
        &format!("uploading {name} to {tag}"),
    );
    let _ = fs::remove_file(&target);
    made.map(|_| ())
}

fn delete(means: &Means, tag: &str, name: &str) -> Result<(), Failure> {
    means
        .api
        .release(
            &["delete-asset", tag, name, "--yes"],
            &format!("deleting {name} of {tag}"),
        )
        .map(|_| ())
}

/// The wait before the `ask`th asking of the closing rename: growing, and never more than the
/// longest.
fn wait_of(means: &Means, ask: u32) -> Duration {
    if means.pause.is_zero() {
        return Duration::ZERO;
    }
    means
        .pause
        .saturating_mul(1u32 << ask.min(10))
        .min(LONGEST_WAIT)
}

/// Whether a refusal says the name is already taken: step 3 is then not done.
fn name_taken(failure: &Failure) -> bool {
    let said = failure.message().to_lowercase();
    said.contains("already_exists") || said.contains("already exists") || said.contains("422")
}

/// Carries one old feed to the bridge, going forward from whatever state it finds.
fn forward(
    means: &Means,
    feed: &OldFeed,
    channel: Channel,
    bridge: &Bridged,
    bridge_version: &Version,
) -> Result<Frozen, Failure> {
    let tag = feed.name.as_str();
    let mut last: Option<Seen> = None;
    // Step 3 was sent and may have taken effect: the feed may lack its file.
    let mut sent_3 = false;
    let mut closing_asks = 0;
    let mut unread_streak = 0;
    let mut wrote = false;
    for _ in 0..200 {
        let seen = match read_seen(means, feed) {
            Ok(seen) => {
                unread_streak = 0;
                last = Some(seen.clone());
                seen
            }
            Err(unread) => {
                // The state cannot be read. With nothing sent that could open the window, ask
                // again a few times, and stop.
                let (true, Some(known)) = (sent_3, last.as_ref()) else {
                    unread_streak += 1;
                    if unread_streak > UNREAD_ASKS {
                        return Err(unread);
                    }
                    thread::sleep(wait_of(means, unread_streak));
                    continue;
                };
                closing_asks += 1;
                if closing_asks > CLOSE_ASKS {
                    return Err(Failure::new(format!(
                        "{} the state could not be read ({unread}), and step 4 did not answer",
                        window(tag, channel)
                    )));
                }
                thread::sleep(wait_of(means, closing_asks));
                // Step 4 first: GitHub refuses it while the old file is still there.
                if let Some((next, _)) = &known.next {
                    match means.api.rename(next, LATEST) {
                        Ok(()) => {
                            sent_3 = false;
                            wrote = true;
                            last = None;
                        }
                        Err(why) if name_taken(&why) => {
                            if let Some((old, _)) = &known.latest {
                                if means.api.rename(old, PREVIOUS).is_ok() {
                                    sent_3 = true;
                                }
                            }
                        }
                        Err(_) => {}
                    }
                }
                continue;
            }
        };
        match (&seen.latest, &seen.next, &seen.previous) {
            // The feed serves the bridge.
            (Some((_, bytes)), _, _) if *bytes == bridge.bytes => {
                for (name, stray) in [(NEXT, &seen.next), (PREVIOUS, &seen.previous)] {
                    if stray.is_some() {
                        delete(means, tag, name)?;
                        wrote = true;
                    }
                }
                return Ok(if wrote {
                    Frozen::Written
                } else {
                    Frozen::Already
                });
            }
            // The window: the feed has no latest.json.
            (None, next, _) => {
                closing_asks += 1;
                if closing_asks > CLOSE_ASKS {
                    return Err(Failure::new(format!(
                        "{} step 4 was asked {CLOSE_ASKS} times and did not hold",
                        window(tag, channel)
                    )));
                }
                if closing_asks > 1 {
                    thread::sleep(wait_of(means, closing_asks));
                }
                match next {
                    Some((asset, bytes)) if *bytes == bridge.bytes => {
                        let _ = means.api.rename(asset, LATEST);
                        wrote = true;
                    }
                    // A staged file that is not the bridge's is not renamed into place.
                    Some(_) => {
                        let _ = delete(means, tag, NEXT);
                    }
                    None => {
                        let _ = upload(means, tag, LATEST, &bridge.bytes);
                        wrote = true;
                    }
                }
            }
            // The feed serves what it served: step 2, then step 3.
            (Some((old, bytes)), next, previous) => {
                if !earlier(means, bytes, bridge_version)? {
                    return Err(Failure::new(format!(
                        "the old feed {tag} serves a {LATEST} that is not an earlier release's (or the bridge's): nothing is changed"
                    )));
                }
                if previous.is_some() {
                    return Err(Failure::new(format!(
                        "the old feed {tag} holds both {LATEST} and {PREVIOUS}: nothing is changed"
                    )));
                }
                sent_3 = false;
                match next {
                    None => {
                        upload(means, tag, NEXT, &bridge.bytes)?;
                        wrote = true;
                    }
                    Some((stage, staged)) if *staged != bridge.bytes => {
                        let _ = stage;
                        delete(means, tag, NEXT)?;
                    }
                    Some((stage, _)) => {
                        // Steps 3 and 4, back to back: the staged file is verified, and the
                        // closing rename is the very next call, with no read between. The window
                        // is one call wide.
                        wrote = true;
                        let aside = means.api.rename(old, PREVIOUS);
                        let closing = means.api.rename(stage, LATEST);
                        sent_3 = match (&aside, &closing) {
                            // Closed.
                            (_, Ok(())) => false,
                            // The name is taken: step 3 did not happen, the feed has its file.
                            (Err(_), Err(why)) if name_taken(why) => false,
                            // Open, or not known to be closed: the loop reads and closes it.
                            _ => true,
                        };
                        if let Err(why) = aside {
                            means
                                .api
                                .runner()
                                .log(&format!("step 3 did not answer: {why}"));
                        }
                    }
                }
            }
        }
    }
    Err(Failure::new(format!(
        "the old feed {tag} did not settle after many tries: run this again"
    )))
}

/// What the plan read of one bridge.
struct Planned {
    channel: Channel,
    bridge_version: Version,
    bridge: Bridged,
    feeds: Vec<OldFeed>,
}

fn plan(means: &Means, channel: Channel) -> Result<Planned, Failure> {
    let manifest = means.manifest;
    let bridge_version = manifest.bridge(channel).version.clone();
    let tag = format!("v{bridge_version}");
    let world = read(means.api, manifest)?;
    // The new feeds must hold; the old feeds are the ones this changes, and may be mid-freeze.
    let mut found = new_problems(&world, manifest, means.api.repo());
    let feeds: Vec<OldFeed> = manifest
        .frozen_at_bridge(channel)
        .into_iter()
        .cloned()
        .collect();
    if feeds.is_empty() {
        found.push(format!(
            "no old feed is pinned to the {} bridge",
            channel.name()
        ));
    }
    let mut bytes = Vec::new();
    match world.releases.public(&tag)? {
        None => found.push(format!("the bridge {tag} is not a public release")),
        Some(release) => match release.asset(LATEST) {
            None => found.push(format!("the bridge {tag} holds no {LATEST}")),
            Some(asset) => {
                bytes = means.api.bytes(asset)?;
                found.extend(
                    document_problems(
                        &bytes,
                        means.api.repo(),
                        Some(channel),
                        Some(&bridge_version),
                    )
                    .into_iter()
                    .map(|problem| format!("{tag}'s latest.json: {problem}")),
                );
                found.extend(minimum_problems(
                    &Offer::of(&bridge_version, manifest),
                    manifest,
                    &bytes,
                ));
            }
        },
    }
    match world
        .branch
        .as_ref()
        .and_then(|branch| branch.feed(channel))
        .and_then(|held| named(&held.bytes))
    {
        Some(offered) if offered >= bridge_version => {}
        _ => found.push(format!(
            "{} does not yet offer {bridge_version}: `feeds offer` it first",
            manifest.path(channel)
        )),
    }
    // The old feeds: every other problem in them than the freeze's own states is a refusal;
    // the states a freeze leaves (staged files, the window) are read by the steps.
    for problem in old_problems(&world, manifest) {
        let ours = feeds.iter().any(|feed| problem.contains(&feed.name));
        if !ours {
            found.push(problem);
        }
    }
    if !found.is_empty() {
        return Err(Failure::new(format!(
            "the {} feed is not frozen, and nothing was written:\n- {}",
            channel.name(),
            found.join("\n- ")
        )));
    }
    Ok(Planned {
        channel,
        bridge_version,
        bridge: Bridged { bytes },
        feeds,
    })
}

/// The title and notes of a pinned feed, written once and only if not already right.
fn mark_pinned(
    means: &Means,
    feed: &OldFeed,
    planned: &Planned,
    manifest: &Manifest,
) -> Result<(), Failure> {
    let successor = manifest.raw_url(&means.public.raw, planned.channel);
    let (title, notes) = pinned_words(&feed.name, &planned.bridge_version, &successor);
    let releases = means.api.releases()?;
    let right = releases
        .public(&feed.name)?
        .is_some_and(|release| release.title == title && release.body.trim() == notes.trim());
    if right {
        return Ok(());
    }
    means.api.release(
        &["edit", &feed.name, "--title", &title, "--notes", &notes],
        &format!("marking {} as pinned", feed.name),
    )?;
    Ok(())
}

/// What a failure of the plan or of the steps says of the feeds: where the command could not read
/// the state, or stopped inside the steps, a feed may be in the window (a run stopped earlier may
/// have left it there, and this one could not see), and the first line says so. A refusal made
/// from a state that was read, and says it changed nothing, is said as it is.
fn windowed(failure: Failure, names: &[String], channel: Channel) -> Failure {
    let said = failure.message();
    if said.starts_with("THE FEED ")
        || said.contains("and nothing was written")
        || said.contains("nothing is changed")
    {
        return failure;
    }
    Failure::new(format!(
        "THE FEED {} MAY HAVE NO {LATEST}: the freeze did not finish, so run `cf-publish feeds freeze --channel {}` again, now. ({said})",
        names.join(" AND "),
        channel.name()
    ))
}

/// A feed a run left in the window is closed first, before the plan reads anything unrelated
/// (the branch's rules, the new feeds): the one thing read is the old feed's own release and the
/// bridge's file, and the verified staged file is renamed into place at once.
fn recover(means: &Means, channel: Channel) -> Result<(), Failure> {
    let bridge_version = means.manifest.bridge(channel).version.clone();
    let tag = format!("v{bridge_version}");
    for feed in means.manifest.frozen_at_bridge(channel) {
        if read_seen(means, feed)?.latest.is_some() {
            continue;
        }
        let releases = means.api.releases()?;
        let asset = releases
            .public(&tag)?
            .and_then(|release| release.asset(LATEST))
            .ok_or_else(|| Failure::new(format!("the bridge {tag} holds no {LATEST}")))?;
        let bridge = Bridged {
            bytes: means.api.bytes(asset)?,
        };
        forward(means, feed, channel, &bridge, &bridge_version)?;
    }
    Ok(())
}

/// Freezes the old feeds of `channel` at its bridge. With `dry_run` it plans and writes nothing.
pub fn freeze(
    means: &Means,
    channel: Channel,
    dry_run: bool,
) -> Result<Vec<(String, Frozen)>, Failure> {
    let names: Vec<String> = means
        .manifest
        .frozen_at_bridge(channel)
        .iter()
        .map(|feed| feed.name.clone())
        .collect();
    if !dry_run {
        recover(means, channel).map_err(|failure| windowed(failure, &names, channel))?;
    }
    let planned = plan(means, channel).map_err(|failure| windowed(failure, &names, channel))?;
    if dry_run {
        return Ok(Vec::new());
    }
    let mut done = Vec::new();
    for feed in &planned.feeds {
        let frozen = forward(
            means,
            feed,
            channel,
            &planned.bridge,
            &planned.bridge_version,
        )
        .map_err(|failure| windowed(failure, &names, channel))?;
        done.push((feed.name.clone(), frozen));
    }
    // Confirm through the API, prove, title, prove again.
    let world = read(means.api, means.manifest)?;
    let wrong = old_problems(&world, means.manifest);
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the feeds were written and do not hold:\n- {}",
            wrong.join("\n- ")
        )));
    }
    prove(means.api, means.manifest, means.public, None, false)?;
    for feed in &planned.feeds {
        mark_pinned(means, feed, &planned, means.manifest)?;
    }
    prove(means.api, means.manifest, means.public, None, false)?;
    Ok(done)
}
