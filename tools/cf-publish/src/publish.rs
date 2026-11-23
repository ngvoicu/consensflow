//! Publishes a release and moves its feeds, so that a run that died or was cut
//! short is finished by running it again, and no run leaves an installed app
//! without the feed it reads.
//!
//! `dir` holds what the workflow's jobs built (the files of
//! [`ReleaseAssets`](crate::assets::ReleaseAssets)), notes.txt, and the
//! SHA256SUMS of those files with its signature, which the signing job made
//! ([`sums`](crate::sums)); `base` is
//! where GitHub serves a release's files
//! (`https://github.com/<owner>/<repo>/releases/download`). It runs only for the
//! push of a version tag (`cli` holds that guard): a hand run publishes
//! nothing. In two halves:
//!
//! **The plan, which reads and writes nothing.** Everything is judged before anything is moved,
//! and a plan that fails any check carries out nothing:
//!
//! 1. the rule ([`rule`](crate::rule)): the feeds the release moves, by its kind and channel,
//!    and what must already hold. A release before the first bridge is refused; so is one whose
//!    SHA256SUMS is not signed or not the one its files say, whose latest.json names another
//!    version or archive than this release's, or declares a macOS minimum the rule refuses;
//! 2. what must already hold: each bridge a release needs has reached the feed that pins it, with
//!    its files ([`check_prerequisites`]);
//! 3. each feed it moves, as it serves now ([`feed::read`]): a feed that is not there, or reads as
//!    missing or not at all, is a failure and never an empty feed to fill; one that serves
//!    a later release is left where it is, and one that serves this release is rewritten only with
//!    the same bytes; a feed frozen at a bridge that serves more than the bridge is refused;
//! 4. a published release that holds every file is held to the files built here.
//!
//! **Carrying the plan out.** The versioned release, whose files are never replaced: none yet, a
//! draft is made, filled, and published only when every file is there at its size; a draft left by
//! a run that died is emptied and filled again, being nobody's; a published one that lacks files
//! is given them, and every file is downloaded and held to the file built here, a mismatch
//! refusing the run before a feed moves. Then each feed the plan moves, the new ones first, its
//! latest.json swapped by renames (so the feed lacks the file for one API call, not for an
//! upload), the previous one kept until the swap is done and put back if it fails; what a run
//! that died left beside latest.json is settled first. Then every feed is read again and must
//! serve exactly the planned bytes (or a later release, which a release that went out meanwhile
//! left); only then is a feed frozen at this release marked as pinned.
//!
//! What the feeds serve afterwards is [`checks`](crate::checks)' to say. A run
//! that finished leaves `dir` a record ([`FEEDS_BEFORE`]) of what each open feed
//! named when it was read, before any was changed, so that the check can tell a
//! feed that went back to this release from one that never left it.

mod feed;

use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use self::feed::{Action, Planned};
use crate::assets::{missing_for_old_apps, name_of, on_disk, ReleaseAssets};
use crate::checks::{
    asset_problems, candidate_problems, check_prerequisites_with, legacy_problems,
    listing_problems, FEEDS_BEFORE,
};
use crate::failure::Failure;
use crate::gh::{Gh, ReleaseState, Runner};
use crate::manifest::Manifest;
use crate::read::{Patience, Reader};
use crate::rule::{minimum_problems, plan_feeds, rules_for};
use crate::sums::{signed_sums, SIGNATURE, SUMS};
use crate::version::{later_release, named_release, Version};

/// What a feed serves, and what a release is replaced by.
pub const LATEST: &str = "latest.json";

/// What was done to the versioned release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseDone {
    /// None was there: a draft was made, filled, and published.
    Created,
    /// A draft a run that died left was emptied, filled again and published.
    Remade,
    /// A published release that lacked files was given them.
    Completed,
    /// A published release that lacked nothing.
    Kept,
}

impl fmt::Display for ReleaseDone {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ReleaseDone::Created => "created",
            ReleaseDone::Remade => "remade",
            ReleaseDone::Completed => "completed",
            ReleaseDone::Kept => "kept",
        })
    }
}

/// What was done to a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedDone {
    /// Its latest.json was swapped for this release's.
    Replaced,
    /// It already served this release's latest.json.
    Kept,
    /// It already names a later release, which it is left at: no feed is moved backward.
    Superseded(Version),
}

impl fmt::Display for FeedDone {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeedDone::Replaced => formatter.write_str("replaced"),
            FeedDone::Kept => formatter.write_str("kept"),
            FeedDone::Superseded(later) => write!(formatter, "superseded by {later}"),
        }
    }
}

/// What a run did: the release, and each feed in the order it was moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub version: Version,
    pub release: ReleaseDone,
    pub feeds: Vec<(String, FeedDone)>,
}

/// What is published, from where, and by what rule.
pub struct Publication<'a> {
    /// The folder the jobs built the release into.
    pub dir: &'a Path,
    /// `v<version>`.
    pub tag: &'a str,
    /// Where GitHub serves a release's files.
    pub base: &'a str,
    /// `<owner>/<repo>`.
    pub repo: &'a str,
    pub manifest: &'a Manifest,
    /// How long the reads of the files and feeds wait for GitHub to catch up.
    pub patience: Patience,
    /// The minisign key line SHA256SUMS must be signed by: the update key
    /// ([`update_key`](crate::sums::update_key)), a test's own in the tests.
    pub key: &'a str,
}

/// What a publication is done through, so that the tests stand in for them.
pub struct Means<'a> {
    /// GitHub.
    pub gh: &'a dyn Gh,
    /// The members of an archive, as `tar -t` lists them.
    pub members: &'a dyn Fn(&Path) -> Result<Vec<String>, Failure>,
    /// Where each call, and what a run decides, is said.
    pub log: &'a dyn Fn(&str),
}

/// What a feed's run needs, which does not change from one feed to the next.
struct Run<'a> {
    runner: Runner<'a>,
    dir: &'a Path,
    repo: &'a str,
    base: &'a str,
    version: &'a Version,
}

/// The text of the release's page: its notes, and where each file is for whom.
fn page_of(notes: &str, version: &Version) -> String {
    [
        notes.trim_end_matches('\n'),
        "",
        "**Downloads.** macOS on Apple silicon: the DMG, signed with a Developer ID",
        "and notarized by Apple. Windows x64: the installer (`-setup.exe`), or the",
        "portable exe (`-portable.exe`), one file you run from anywhere: its first",
        "start unpacks its `cf` into",
        "`%LOCALAPPDATA%\\dev.ngvoicu.consensflow\\portable-runtime`. Its data stays in your user",
        "folder either way. Neither Windows file is code-signed, so Windows shows its",
        "unknown-publisher warning. The Mac app updates itself through",
        &format!(
            "ConsensFlow → Check for Updates on the {} channel.",
            if version.is_prerelease() {
                "Alpha"
            } else {
                "Stable"
            }
        ),
        "",
    ]
    .join("\n")
}

/// The versioned release, made as it should be or finished from what a run that
/// died left. Its files are checked
/// ([`asset_problems`]) by the caller, which is where a published release that
/// differs is found.
fn release_versioned(
    run: &Run,
    tag: &str,
    files: &[&str],
    notes_file: &str,
    existing: Option<ReleaseState>,
) -> Result<ReleaseDone, Failure> {
    let runner = &run.runner;
    let made = existing.is_none();
    let state = match existing {
        Some(state) => state,
        None => {
            let title = format!("ConsensFlow {}", run.version);
            let mut args = vec!["release", "create", tag, "--draft", "--verify-tag"];
            args.extend(["--title", &title, "--notes-file", notes_file]);
            if run.version.is_prerelease() {
                args.push("--prerelease");
            }
            runner.must(&args, &format!("making the release {tag}"))?;
            ReleaseState {
                draft: true,
                assets: Vec::new(),
            }
        }
    };
    if !state.draft {
        let lacking: Vec<&str> = files
            .iter()
            .copied()
            .filter(|file| !state.has(name_of(file)))
            .collect();
        if lacking.is_empty() {
            return Ok(ReleaseDone::Kept);
        }
        let mut args = vec!["release", "upload", tag];
        args.extend(&lacking);
        runner.must(&args, &format!("adding to the release {tag}"))?;
        return Ok(ReleaseDone::Completed);
    }
    for asset in &state.assets {
        let args = ["release", "delete-asset", tag, asset.name.as_str(), "--yes"];
        runner.must(&args, &format!("emptying the draft {tag}"))?;
    }
    let mut args = vec!["release", "upload", tag];
    args.extend(files);
    runner.must(&args, &format!("filling the release {tag}"))?;
    let filled = runner
        .state(tag)?
        .ok_or_else(|| Failure::new(format!("the release {tag} is gone after it was filled")))?;
    for file in files {
        let asset = filled.asset(name_of(file));
        let size = fs::metadata(on_disk(run.dir, file))
            .map_err(|cause| Failure::new(format!("could not read {file}: {cause}")))?
            .len();
        let whole = asset.is_some_and(|asset| {
            asset.size == Some(size) && asset.state.as_deref().unwrap_or("uploaded") == "uploaded"
        });
        if !whole {
            let held = match asset {
                None => "not at all".to_string(),
                Some(asset) => format!(
                    "as {} bytes, {}",
                    asset
                        .size
                        .map_or_else(|| "undefined".to_string(), |size| size.to_string()),
                    asset.state.as_deref().unwrap_or("undefined")
                ),
            };
            return Err(Failure::new(format!(
                "the draft {tag} holds {} {held}, not as the {size} built: nothing is public, run it again",
                name_of(file)
            )));
        }
    }
    runner.must(
        &["release", "edit", tag, "--draft=false"],
        &format!("publishing the release {tag}"),
    )?;
    Ok(if made {
        ReleaseDone::Created
    } else {
        ReleaseDone::Remade
    })
}

/// What the plan reads and decides, before anything is written.
struct Plan {
    /// Each feed it moves, as it was read.
    feeds: Vec<Planned>,
    /// The versioned release as it is, or none.
    release: Option<ReleaseState>,
}

/// Reads, and writes nothing: the plan of `publication`, or every problem that stops it. What is
/// decided is read through GitHub's API, each asset as the listing identifies it (id, size,
/// digest): a public download, which a CDN can serve stale, decides nothing.
fn plan_of(publication: &Publication, means: &Means, run: &Run) -> Result<Plan, Failure> {
    let Publication {
        dir,
        tag,
        base,
        repo,
        manifest,
        patience,
        key,
        ..
    } = *publication;
    let version = run.version.clone();
    let assets = ReleaseAssets::of(&version);
    for path in assets.all().into_iter().chain(["notes.txt"]) {
        let size = fs::metadata(on_disk(dir, path)).map_or(0, |found| found.len());
        if size == 0 {
            return Err(Failure::new(format!("missing {path}")));
        }
    }
    signed_sums(dir, &version, key)?;
    let missing = missing_for_old_apps(&(means.members)(&on_disk(dir, &assets.archive))?);
    plan_feeds(&version, &missing, manifest)?;
    let rules = rules_for(&version, manifest)?;
    let built = fs::read(on_disk(dir, &assets.metadata))
        .map_err(|cause| Failure::new(format!("could not read {}: {cause}", assets.metadata)))?;
    let mut decide = Reader::through(means.gh, repo, patience);
    let mut problems = candidate_problems(dir, &built, &version, base);
    problems.extend(minimum_problems(&version, manifest, &built));
    problems.extend(check_prerequisites_with(
        &version,
        base,
        manifest,
        &mut decide,
    ));
    problems.extend(legacy_problems(&version, base, manifest, &decide));
    let mut feeds = Vec::new();
    for moved in &rules.moves {
        match feed::read(run, &decide, moved, &built) {
            Ok(planned) => feeds.push(planned),
            Err(problem) => problems.push(problem),
        }
    }
    let release = match run.runner.state(tag) {
        Ok(state) => state,
        Err(cause) => {
            problems.push(cause.to_string());
            None
        }
    };
    if let Some(published) = release.as_ref().filter(|state| !state.draft) {
        // Each public asset is held to the file built before any is added to a partly public
        // release, by the identity the listing gives it.
        problems.extend(listing_problems(dir, &version, published)?);
    }
    if !problems.is_empty() {
        return Err(Failure::new(format!(
            "{version} may not move a feed, and nothing was moved:\n- {}",
            problems.join("\n- ")
        )));
    }
    Ok(Plan { feeds, release })
}

/// Publishes the release `publication.tag` built in `publication.dir`, and
/// moves its feeds. Resolves to what was done; fails, with nothing written,
/// when the plan has a problem.
pub fn publish_release(publication: &Publication, means: &Means) -> Result<Published, Failure> {
    let Publication {
        dir,
        tag,
        base,
        repo,
        manifest,
        patience,
        ..
    } = *publication;
    if !tag
        .strip_prefix('v')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    {
        return Err(Failure::new(format!("{tag} is not a version tag")));
    }
    let version = Version::parse(&tag[1..])?;
    let run = Run {
        runner: Runner::new(means.gh, dir, means.log),
        dir,
        repo,
        base,
        version: &version,
    };
    let plan = plan_of(publication, means, &run)?;
    let assets = ReleaseAssets::of(&version);
    let paths = assets.all();

    let read = |path: &str| {
        fs::read(on_disk(dir, path))
            .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))
    };
    let notes = read("notes.txt")?;
    write(
        dir,
        "body.md",
        page_of(&String::from_utf8_lossy(&notes), &version).as_bytes(),
    )?;
    let mut files = paths.to_vec();
    files.extend([SUMS, SIGNATURE]);
    let versioned = release_versioned(&run, tag, &files, "body.md", plan.release.clone())?;
    // The release as GitHub lists it: every file there, at the identity of the file built, and
    // public. A public download decides nothing and is looked at last.
    let state = run
        .runner
        .state(tag)?
        .ok_or_else(|| Failure::new(format!("the release {tag} is gone after it was made")))?;
    let mut wrong = listing_problems(dir, &version, &state)?;
    for file in &files {
        if !state.has(name_of(file)) {
            wrong.push(format!("{} is not in the release", name_of(file)));
        }
    }
    if state.draft {
        wrong.push("the release is still a draft, which no app sees".to_string());
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the release {tag} ({versioned}) does not hold the files built here, and no feed was moved: a published release's files are not replaced, so delete the release if it was a mistake, and run again:\n- {}",
            wrong.join("\n- ")
        )));
    }
    let built = read(&assets.metadata)?;
    let mut moved = Vec::new();
    for planned in &plan.feeds {
        feed::carry_out(&run, planned)?;
        let done = match &planned.action {
            Action::Write => FeedDone::Replaced,
            Action::Same => FeedDone::Kept,
            Action::Later(later) => FeedDone::Superseded(later.clone()),
        };
        (means.log)(&format!("{}: {done}", planned.mv.feed));
        moved.push((planned.mv.feed.clone(), done));
    }
    // Every feed serves what was planned, before any is marked as pinned.
    let reads = Reader::through(means.gh, repo, patience);
    let mut wrong = Vec::new();
    for planned in &plan.feeds {
        let wanted = if planned.action == Action::Write {
            built.as_slice()
        } else {
            planned.served.as_slice()
        };
        let url = format!("{base}/{}/{LATEST}", planned.mv.feed);
        match reads.feed(&url, wanted) {
            Ok(body) if body == wanted => {}
            Ok(body)
                if later_release(&body, &planned.named.clone().max(version.clone())).is_some() => {}
            Ok(body) => wrong.push(format!(
                "{} serves {}, not the planned {}",
                planned.mv.feed,
                named_release(&body).map_or_else(
                    || "something that names no release".to_string(),
                    |named| named.to_string()
                ),
                named_release(wanted)
                    .map_or_else(|| "undefined".to_string(), |named| named.to_string()),
            )),
            Err(refusal) => wrong.push(format!(
                "{} cannot be read ({}) to check that it serves the planned release",
                planned.mv.feed, refusal.why
            )),
        }
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the feeds do not serve what was planned, and none was marked as pinned:\n- {}",
            wrong.join("\n- ")
        )));
    }
    for planned in &plan.feeds {
        let frozen_here = planned.mv.frozen_at.as_ref() == Some(&version);
        if frozen_here {
            if let Some(successor) = manifest.successor_of(&planned.mv.feed) {
                feed::mark_pinned(&run, &planned.mv.feed, successor)?;
            }
        }
    }
    // The public downloads, last: held to what GitHub holds, waiting a bounded time for the CDN.
    // They decide nothing, and a failure here fails the run loudly, after what is done is done.
    let mut public = Reader::new(patience);
    let mut late = asset_problems(dir, &version, base, &mut public)?;
    for planned in &plan.feeds {
        let wanted = if planned.action == Action::Write {
            built.as_slice()
        } else {
            planned.served.as_slice()
        };
        match public.feed(&format!("{base}/{}/{LATEST}", planned.mv.feed), wanted) {
            Ok(body)
                if body == wanted
                    || later_release(&body, &planned.named.clone().max(version.clone()))
                        .is_some() => {}
            Ok(_) => late.push(format!(
                "{} is not downloaded as GitHub holds it",
                planned.mv.feed
            )),
            Err(refusal) => late.push(format!(
                "{} cannot be downloaded ({}) to confirm what GitHub holds",
                planned.mv.feed, refusal.why
            )),
        }
    }
    if !late.is_empty() {
        return Err(Failure::new(format!(
            "GitHub holds what was planned, and the public downloads do not serve it yet; run this again when they do:\n- {}",
            late.join("\n- ")
        )));
    }
    // What the check that follows holds the open feeds to: none went back to this release.
    let mut before = Map::new();
    for planned in plan
        .feeds
        .iter()
        .filter(|planned| planned.mv.frozen_at.is_none())
    {
        before.insert(
            planned.mv.feed.clone(),
            Value::String(planned.named.to_string()),
        );
    }
    write(
        dir,
        FEEDS_BEFORE,
        format!("{}\n", Value::Object(before)).as_bytes(),
    )?;
    Ok(Published {
        version,
        release: versioned,
        feeds: moved,
    })
}

/// Writes `bytes` to `name` in `dir`.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Failure> {
    fs::write(dir.join(name), bytes)
        .map_err(|cause| Failure::new(format!("could not write {name}: {cause}")))
}
