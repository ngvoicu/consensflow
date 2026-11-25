//! `feeds freeze --channel <c>`, once at each bridge: the old feed's last write.
//!
//! GitHub gives no atomic replacement of a release's file, and the old feed's address is fixed in
//! the apps already shipped, so this is the one place a feed can lack its file: between two
//! renames. The command makes that window one call wide and only ever moves forward.
//!
//! 1. **Plan:** the bridge is public, valid, at 13.5 at most, whole (its files and its sums are
//!    checked again here, as the offer checked them), and already offered on the new feed. The old
//!    feed is authentic and names an older release.
//! 2. Upload the bridge's `latest.json` as `latest.next.json`, and hold it to the bridge's bytes
//!    through the API. The public address is untouched so far; a bad upload is deleted and sent
//!    again.
//! 3. Rename `latest.json` to `latest.previous.json`. **The window opens.**
//! 4. Rename `latest.next.json` to `latest.json`. **The window closes.** This call is asked again,
//!    with waits, far longer than any other; it is never undone.
//! 5. Delete `latest.previous.json`. Confirm through the API. Prove. Title the feed "pinned".
//!    Prove again.
//!
//! Everything read goes into the one record of the run ([`crate::record`]). The old feed's release
//! is open while it is written and is closed with what it must now be; a record that moved is
//! spent, and nothing writes after it.
//!
//! **Recovery writes nothing by itself.** A run that finds the feed with no `latest.json` that it
//! did not itself open (a run stopped between the two renames, or one whose answer was lost) writes
//! nothing: it prints the one closing command and stops. `feeds close --channel <c>` is that
//! command, and it makes only the closing rename. It judges what it serves and nothing else: the
//! bridge's document (its minimum under the old feed's ceiling), its signature and its archive,
//! and the staged file, held to the bridge's own `latest.json`. A command whose job is to end a
//! window is not stopped by a release it does not touch: what is wrong elsewhere is looked at
//! after the window is closed, said, and stops nothing; `feeds prove` judges it. It never deletes
//! the staged file while the old address is empty, never uploads a document, and never installs
//! any other file. A finished freeze (`feeds freeze`) then removes what is left, confirms and
//! proves.
//!
//! What stays possible: if the process is stopped between steps 3 and 4, or step 4 keeps failing,
//! the old feed answers 404 until the closing command is run. The apps that ask meanwhile say the
//! feed is unavailable and ask again later; none is stranded and none is offered anything wrong.
//! So the freeze is run attended, and its failure says in its first line that the feed is in the
//! window and what to run.

use std::fs;
use std::thread;
use std::time::Duration;

use std::collections::BTreeSet;

use crate::api::{Asset, Object, Release, ASIDE};
use crate::assets::{name_of, ReleaseAssets};
use crate::failure::Failure;
use crate::manifest::{Manifest, OldFeed};
use crate::offer::{release_checks, Means};
use crate::prove::prove;
use crate::retained;
use crate::rule::{minimum_problems, Offer};
use crate::state::{named, new_problems, old_problems, problems, read, LATEST};
use crate::valid::{document_problems, release_problems};
use crate::version::{Channel, Version};

/// The staged file, and the file kept aside while the feed is in the window.
pub const NEXT: &str = "latest.next.json";
pub const PREVIOUS: &str = ASIDE;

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
    /// Only that it is there: its bytes decide nothing, and a failing read of them stops nothing.
    previous: Option<Asset>,
}

/// The one command that closes a window: it makes only the closing rename, after planning
/// everything again. The repository is named, and the run is not a dry one.
pub fn close_command(repo: &str, channel: Channel) -> String {
    format!(
        "gh workflow run feeds.yml --repo {repo} --ref main -f operation=close -f channel={} -f dry_run=false",
        channel.name()
    )
}

/// The words a failure with the window open starts with: the command is the way to close it.
fn window(feed: &str, channel: Channel, repo: &str) -> String {
    format!(
        "THE FEED {feed} HAS NO {LATEST}: it is in the freeze's window. Close it with exactly: {}",
        close_command(repo, channel)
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
    let (latest, next) = (held(LATEST)?, held(NEXT)?);
    let previous = release.asset(PREVIOUS).cloned();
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
    let dir = means.api.dir();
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
            Err(moved) if moved.is_moved() && !means.api.window_open() => return Err(moved),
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
                        window(tag, channel, means.api.repo())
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
                for (name, stray) in [
                    (NEXT, seen.next.is_some()),
                    (PREVIOUS, seen.previous.is_some()),
                ] {
                    if stray {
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
            // The window: the feed has no latest.json. A window this run did not open (its own
            // step 3 was not sent) is not closed here: nothing is written, and the command that
            // closes it is the answer.
            (None, next, _) => {
                if !sent_3 {
                    return Err(Failure::new(window(tag, channel, means.api.repo())));
                }
                closing_asks += 1;
                if closing_asks > CLOSE_ASKS {
                    return Err(Failure::new(format!(
                        "{} step 4 was asked {CLOSE_ASKS} times and did not hold",
                        window(tag, channel, means.api.repo())
                    )));
                }
                if closing_asks > 1 {
                    thread::sleep(wait_of(means, closing_asks));
                }
                match next {
                    // The staged file this run verified before it opened the window.
                    Some((asset, bytes)) if *bytes == bridge.bytes => {
                        let _ = means.api.rename(asset, LATEST);
                        wrote = true;
                    }
                    // Anything else is not put in its place, and the stage is not deleted.
                    _ => {
                        return Err(Failure::new(format!(
                            "{} the staged file is not the bridge's, or is gone, and nothing was written to put another in its place",
                            window(tag, channel, means.api.repo())
                        )))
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
                            means.api.log(&format!("step 3 did not answer: {why}"));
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
                // The files of the bridge and its sums are checked again here, as the offer
                // checked them: a fault after a good offer must not be pinned.
                found.extend(release_checks(means, release, &bridge_version, &bytes)?);
            }
        },
    }
    // Every release a feed names is judged as a feed serves it, before anything is written.
    let tags: BTreeSet<String> = world.named.keys().cloned().collect();
    let (more, _) = retained::all(means.api, &world.releases, &tags, means.key, manifest)?;
    found.extend(more);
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

/// The title and notes of a pinned feed, written once and only if not already right; the release
/// is open meanwhile and closed as the same row with the pinned title and notes.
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
    means.api.open_release(&feed.name);
    means.api.release(
        &["edit", &feed.name, "--title", &title, "--notes", &notes],
        &format!("marking {} as pinned", feed.name),
    )?;
    means.api.close_release(&feed.name, |before, now| {
        let wanted = Release {
            title: title.clone(),
            body: now.body.clone(),
            ..before.clone()
        };
        if now.body.trim() == notes.trim() && same_row(&wanted, now) {
            Ok(())
        } else {
            Err(format!(
                "it is not the same release with the pinned title and notes (title {:?}, files {})",
                now.title,
                names_of(now)
            ))
        }
    })?;
    Ok(())
}

/// Whether two rows are the same release, whatever order its files are listed in.
fn same_row(left: &Release, right: &Release) -> bool {
    let sorted = |release: &Release| {
        let mut release = release.clone();
        release.assets.sort_by_key(|asset| asset.id);
        release
    };
    sorted(left) == sorted(right)
}

fn names_of(release: &Release) -> String {
    release
        .assets
        .iter()
        .map(|asset| asset.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The freeze's own closing read of an old feed it wrote: the same release, its title and notes as
/// they were, holding `latest.json` alone with the bridge's bytes.
fn close_frozen(means: &Means, feed: &OldFeed, bridge: &Bridged) -> Result<(), Failure> {
    let release = means.api.close_release(&feed.name, |before, now| {
        let kept = Release {
            assets: now.assets.clone(),
            ..before.clone()
        };
        if kept == *now && now.assets.len() == 1 && now.assets[0].name == LATEST {
            Ok(())
        } else {
            Err(format!(
                "it is not the same release holding {LATEST} alone (title {:?}, files {})",
                now.title,
                names_of(now)
            ))
        }
    })?;
    let held = match release.asset(LATEST) {
        Some(asset) => means.api.bytes(asset)? == bridge.bytes,
        None => false,
    };
    if held {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "the old feed {} was written and does not hold the bridge's {LATEST}: another run wrote it, or somebody did",
            feed.name
        )))
    }
}

/// What a failure of the plan or of the steps says of the feeds: where the command could not read
/// the state, or stopped inside the steps, a feed may be in the window (a run stopped earlier may
/// have left it there, and this one could not see), and the first line says so and gives the one
/// command that closes it. A refusal made from a state that was read, and says it changed nothing
/// or begins with the window's own words, is said as it is.
fn windowed(
    failure: Failure,
    names: &[String],
    channel: Channel,
    repo: &str,
    window_open: bool,
) -> Failure {
    // A record that moved while no window was open: nothing was moved aside, and nothing is
    // said of a file the feed may lack.
    if failure.is_moved() && !window_open {
        return failure;
    }
    let said = failure.message();
    if said.starts_with("THE FEED ")
        || said.contains("and nothing was written")
        || said.contains("nothing is changed")
    {
        return failure;
    }
    Failure::new(format!(
        "THE FEED {} MAY HAVE NO {LATEST}: the freeze did not finish. Look, and close it if it has none, with exactly: {} ({said})",
        names.join(" AND "),
        close_command(repo, channel)
    ))
}

/// The old feeds of `channel` that have no `latest.json`, read from the release listing alone: no
/// file is read, so nothing but the listing can fail.
fn open_windows(means: &Means, channel: Channel) -> Result<Vec<String>, Failure> {
    let mut open = Vec::new();
    let releases = means.api.releases()?;
    for feed in means.manifest.frozen_at_bridge(channel) {
        let release = releases.public(&feed.name)?.ok_or_else(|| {
            Failure::new(format!(
                "the old feed {} is not a public release",
                feed.name
            ))
        })?;
        if !release.has(LATEST) {
            open.push(feed.name.clone());
        }
    }
    Ok(open)
}

/// What `close` did for a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The feed has its `latest.json`: there is no window.
    NoWindow,
    /// The staged file was renamed to `latest.json`.
    Closed,
    /// A dry run: the staged file would be renamed.
    Would,
}

/// What a `close` did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Closing {
    /// What became of each old feed of the channel.
    pub feeds: Vec<(String, Closed)>,
    /// What is wrong with releases and feeds `close` does not serve: said, and stopping nothing.
    pub elsewhere: Vec<String>,
}

/// What `close` serves, judged: the bridge's document, signature and archive. No other file of the
/// bridge, no feed and no other release is judged here: a window is not left open over them.
fn close_plan(means: &Means, channel: Channel) -> Result<Planned, Failure> {
    let manifest = means.manifest;
    let bridge_version = manifest.bridge(channel).version.clone();
    let tag = format!("v{bridge_version}");
    let releases = means.api.releases()?;
    let mut found = Vec::new();
    let mut bytes = Vec::new();
    match releases.public(&tag)? {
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
                let file = name_of(&ReleaseAssets::of(&bridge_version).archive).to_string();
                match retained::inspect(means.api, release, means.key, &bridge_version)? {
                    None => found.push(format!(
                        "the bridge {tag} does not hold {file} and {file}.sig"
                    )),
                    Some((inspected, signature)) => {
                        found.extend(release_problems(&bytes, release, Some(&signature)));
                        found.extend(inspected.problems(&bytes, &file));
                    }
                }
            }
        },
    }
    if !found.is_empty() {
        return Err(Failure::new(format!(
            "what would be served is not right:\n- {}",
            found.join("\n- ")
        )));
    }
    Ok(Planned {
        channel,
        bridge_version,
        bridge: Bridged { bytes },
        feeds: manifest
            .frozen_at_bridge(channel)
            .into_iter()
            .cloned()
            .collect(),
    })
}

/// What `close` serves, in one place: the bridge's release and its files, and the old feeds of the
/// channel (the staged file and the `latest.json` it renames). The listing, by which each is looked
/// up, is served too. The branch, its rules, another channel's releases and any other release a feed
/// names are not.
fn serves(manifest: &Manifest, channel: Channel, object: &Object) -> bool {
    let bridge = format!("v{}", manifest.bridge(channel).version);
    let ours = |tag: &str| {
        tag == bridge
            || manifest
                .frozen_at_bridge(channel)
                .iter()
                .any(|feed| feed.name == tag)
    };
    match object {
        Object::Listing => true,
        Object::Release(tag) => ours(tag),
        Object::File { release, .. } => ours(release),
        Object::Branch(_)
        | Object::Commit(_)
        | Object::Tree(_)
        | Object::Rules(_)
        | Object::State => false,
    }
}

/// Each old feed this run closed holds the bridge's bytes under `latest.json`, read again by its
/// own id: a read that fails is the failure of the command, said with the feed's name.
fn served_feeds_hold_the_bridge(means: &Means, planned: &Planned) -> Result<(), Failure> {
    let listing = means.api.releases()?;
    for feed in &planned.feeds {
        let words = |why: String| {
            Failure::new(format!(
                "the window of {} was closed by this run's rename, and reading its {LATEST} again failed: {why}. The old feed may not hold its file: run `cf-publish feeds prove`",
                feed.name
            ))
        };
        let Some(asset) = listing
            .public(&feed.name)?
            .and_then(|release| release.asset(LATEST))
        else {
            return Err(words(format!("{} lists no {LATEST}", feed.name)));
        };
        match means.api.bytes(asset) {
            Ok(bytes) if bytes == planned.bridge.bytes => {}
            Ok(_) => return Err(words(format!("it is not the bridge's {LATEST}"))),
            Err(failure) if failure.is_moved() => return Err(failure),
            Err(failure) => return Err(words(failure.to_string())),
        }
    }
    Ok(())
}

/// What is wrong with what `close` does not serve: the new feeds, the other old feeds and every
/// release a feed names, judged as a feed serves it. A read that fails is said and stops nothing;
/// a state that moved ends the run, as under every read.
fn elsewhere(means: &Means, channel: Channel) -> Result<Vec<String>, Failure> {
    let manifest = means.manifest;
    // A read that fails is said where the object is not one `close` serves; where it is, it is a
    // failure of the command, and so is a state that moved.
    let unread = |object: Object, what: &str, failure: Failure| {
        if failure.is_moved() || serves(manifest, channel, &object) {
            Err(failure)
        } else {
            Ok(vec![format!("{what} could not be looked at: {failure}")])
        }
    };
    let world = match read(means.api, manifest) {
        Ok(world) => world,
        // What `close` serves was read strictly before this (the plan, and the old feeds after
        // the rename); the rest of the state is not served.
        Err(failure) => return unread(Object::State, "the feeds", failure),
    };
    // The feeds this closes are the freeze's work until it ends.
    let ours = manifest.frozen_at_bridge(channel);
    let mut found: Vec<String> = problems(&world, manifest, means.api.repo())
        .into_iter()
        .filter(|problem| !ours.iter().any(|feed| problem.contains(&feed.name)))
        .collect();
    let bridge = &manifest.bridge(channel).version;
    let offered = world
        .branch
        .as_ref()
        .and_then(|branch| branch.feed(channel))
        .and_then(|held| named(&held.bytes));
    if offered.as_ref().is_none_or(|offered| offered < bridge) {
        found.push(format!(
            "{} does not offer {bridge}",
            manifest.path(channel)
        ));
    }
    for tag in world.named.keys() {
        match retained::problems(means.api, &world.releases, tag, means.key, manifest) {
            Ok((wrong, _)) => found.extend(wrong),
            Err(failure) => found.extend(unread(Object::Release(tag.clone()), tag, failure)?),
        }
    }
    Ok(found)
}

/// Closes a window, and does nothing else: the one command a freeze that left a feed with no
/// `latest.json` prints. For each old feed of the channel that has no `latest.json`, what it
/// serves is judged again ([`close_plan`]), the staged file is read and held to the bridge's own
/// bytes, and the staged file is renamed to `latest.json`: one call. The staged file is never
/// deleted and no document is uploaded; where the staged file is missing or is not the bridge's,
/// nothing is written. What is wrong elsewhere is looked at afterwards and stops nothing.
pub fn close(means: &Means, channel: Channel, dry_run: bool) -> Result<Closing, Failure> {
    let open = open_windows(means, channel)?;
    let mut done: Vec<(String, Closed)> = Vec::new();
    for feed in means.manifest.frozen_at_bridge(channel) {
        if !open.contains(&feed.name) {
            done.push((feed.name.clone(), Closed::NoWindow));
        }
    }
    if open.is_empty() {
        means.api.last_read()?;
        return Ok(Closing {
            feeds: done,
            elsewhere: Vec::new(),
        });
    }
    let still = |why: String| {
        Failure::new(format!(
            "{} Nothing was written: {why}",
            window(&open.join(" AND "), channel, means.api.repo())
        ))
    };
    let planned = close_plan(means, channel).map_err(|failure| {
        let said = still(failure.to_string());
        if failure.is_moved() {
            Failure::moved(said.message())
        } else {
            said
        }
    })?;
    for feed in &planned.feeds {
        if !open.contains(&feed.name) {
            continue;
        }
        let release = means
            .api
            .releases()?
            .public(&feed.name)?
            .cloned()
            .ok_or_else(|| still(format!("the old feed {} is gone", feed.name)))?;
        let Some(stage) = release.asset(NEXT) else {
            return Err(still(format!(
                "the old feed {} holds no {NEXT}, the file this closes it with, and no other document is put in its place",
                feed.name
            )));
        };
        let staged = means.api.bytes(stage)?;
        if staged != planned.bridge.bytes {
            return Err(still(format!(
                "the {NEXT} of {} is not the bridge's own {LATEST}, and is neither deleted nor installed",
                feed.name
            )));
        }
        if dry_run {
            done.push((feed.name.clone(), Closed::Would));
            continue;
        }
        means.api.open_release(&feed.name);
        means.api.rename(stage, LATEST).map_err(|why| {
            Failure::new(format!(
                "{} the closing rename of {} was refused ({why})",
                window(&feed.name, channel, means.api.repo()),
                feed.name
            ))
        })?;
        // The closing read: the same release, its files as they were with the staged one now
        // `latest.json`.
        means.api.close_release(&feed.name, |before, now| {
            let mut wanted = before.clone();
            for asset in &mut wanted.assets {
                if asset.id == stage.id {
                    asset.name = LATEST.to_string();
                }
            }
            if same_row(&wanted, now) {
                Ok(())
            } else {
                Err(format!(
                    "it holds {} after the closing rename",
                    names_of(now)
                ))
            }
        })?;
        done.push((feed.name.clone(), Closed::Closed));
    }
    // The window is closed (or, dry, would be): what is wrong elsewhere is looked at now, and
    // the last read is of everything read. A failure from here on says the window is closed.
    let closed = done.iter().any(|(_, did)| *did == Closed::Closed);
    // What it serves is read again, strictly: the feeds it renamed hold the bridge's bytes.
    if closed {
        served_feeds_hold_the_bridge(means, &planned)?;
    }
    // A read that fails is said where the object is not one `close` serves, at the last read as at
    // the first; where it is, it fails the command. A state that moved fails it either way.
    let looked = elsewhere(means, channel).and_then(|mut found| {
        for unread in means.api.last_read_each()? {
            if serves(means.manifest, channel, &unread.object) {
                return Err(Failure::new(format!(
                    "reading again what this close serves failed ({:?}): {}",
                    unread.object, unread.failure
                )));
            }
            found.push(format!(
                "what was read could not be read again ({:?}): {}",
                unread.object, unread.failure
            ));
        }
        Ok(found)
    });
    match looked {
        Ok(elsewhere) => Ok(Closing {
            feeds: done,
            elsewhere,
        }),
        Err(failure) if closed => Err(failure
            .after("the window is closed: its staged file is now its latest.json. Then, though: ")),
        Err(failure) => Err(failure),
    }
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
    let repo = means.api.repo();
    // A window that is open is read from the listing alone, before the plan reads anything, and
    // is not closed here.
    let dressed =
        |failure: Failure| windowed(failure, &names, channel, repo, means.api.window_open());
    let open = open_windows(means, channel).map_err(dressed)?;
    if !open.is_empty() {
        return Err(Failure::new(window(&open.join(" AND "), channel, repo)));
    }
    let planned = plan(means, channel).map_err(|failure: Failure| {
        if failure.is_moved() {
            failure.after(&format!(
                "the {} feed is not frozen, and nothing was written: ",
                channel.name()
            ))
        } else {
            dressed(failure)
        }
    })?;
    if dry_run {
        means.api.last_read()?;
        return Ok(Vec::new());
    }
    let mut done = Vec::new();
    for feed in &planned.feeds {
        means.api.open_release(&feed.name);
        let frozen = forward(
            means,
            feed,
            channel,
            &planned.bridge,
            &planned.bridge_version,
        )
        .map_err(dressed)?;
        // The feed has its file by now (`forward` ended on it): what this read finds is said as
        // it is, and nothing of a feed that may lack its file.
        close_frozen(means, feed, &planned.bridge)?;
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
    let proved = || prove(means.api, means.manifest, means.public, None, None);
    proved()?;
    for feed in &planned.feeds {
        mark_pinned(means, feed, &planned, means.manifest)?;
    }
    proved()?;
    Ok(done)
}
