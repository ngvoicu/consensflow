//! `feeds offer --tag vX`: main's publisher offers a release on the new feeds it serves.
//!
//! 1. **Plan, reading only.** Through the API alone: the whole invariant holds now (the untouched
//!    endpoints included); the release is public and whole; its `latest.json` is valid; its
//!    archive and signature verify; its sums are signed (a bridge cut from a tree without signed
//!    sums is exempt, by the manifest's word). Then, for each channel the release serves, the
//!    rule: at or below the channel's bridge the release declares 13.5 at most; above it, the
//!    channel's old feeds are frozen. Then for each feed: one that names an older release is
//!    written, one that names this release is kept, one that names a later authentic release is
//!    left. The plan makes no public read and no call that writes.
//! 2. **Write: one commit, one ref update.** The blobs, the tree and the commit are made first
//!    and are invisible. Then the branch is moved from the commit the plan read to the new one,
//!    never by force.
//! 3. **Read the outcome from the ref.** The new commit: done. The old one: not done, ask again a
//!    bounded number of times. Another commit: someone else wrote, stop. No answer: stop, and say
//!    the feed is the old or the new, both valid, and to run again.
//! 4. **Confirm through the API,** then prove.
//!
//! A rerun at any point plans again from the state as it is. It needs no file of the original
//! build. Where there is nothing to write, no call that writes is made.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use crate::api::{Api, Release};
use crate::assets::{name_of, ReleaseAssets};
use crate::digest::{git_blob_id, sha256_hex};
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::prove::{archive_name, prove_pinned, Pinned, Public};
use crate::rule::{minimum_problems, Offer};
use crate::state::{self, named, problems, read, World, LATEST};
use crate::sums::{check_signature, listed_in, signed_name, SIGNATURE, SUMS};
use crate::valid::{document_problems, release_problems, signature_problems};
use crate::version::{Channel, Version};

/// How many times the branch's update is asked again after a call whose answer said it did not
/// happen, and how long to wait between.
const AGAIN: u32 = 5;

/// What the offering is done with.
pub struct Means<'a> {
    pub api: &'a Api<'a>,
    pub manifest: &'a Manifest,
    /// The minisign key line the release's signatures must verify under.
    pub key: &'a str,
    pub public: &'a Public,
    /// How long to wait between asking again.
    pub pause: Duration,
}

/// Where the release comes from.
pub enum Source<'a> {
    /// The public release on GitHub, as the API holds it.
    Published,
    /// A latest.json built but not published, for the early refusal of a hand run or of the Mac
    /// job: nothing of the release is read, only the document and the rule.
    Built(&'a [u8]),
}

/// What happens to a channel's feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// It names an older release: it is written.
    Write,
    /// It already names this release: it is kept.
    Keep,
    /// It names a later release, authentic: it is left.
    Leave(Version),
}

/// What the plan decided.
#[derive(Clone, Debug)]
pub struct Plan {
    pub version: Version,
    /// The `latest.json` the feeds are offered.
    pub latest: Vec<u8>,
    /// The commit the plan read the branch at, and its files.
    pub commit: String,
    pub files: BTreeMap<String, String>,
    pub moves: Vec<(Channel, Action)>,
    /// What the proof after the write is held to: every feed address as the plan read it, what it
    /// writes put over it, and the release's archive as the plan verified it.
    pub pinned: Pinned,
}

impl Plan {
    /// The channels whose feed is written.
    pub fn writes(&self) -> Vec<Channel> {
        self.moves
            .iter()
            .filter(|(_, action)| *action == Action::Write)
            .map(|(channel, _)| *channel)
            .collect()
    }
}

/// What a run did.
#[derive(Clone, Debug)]
pub struct Offered {
    pub plan: Plan,
    /// The commit the branch was moved to, where it was.
    pub commit: Option<String>,
    /// How many public reads the proof made.
    pub reads: usize,
}

fn tag_of(tag: &str) -> Result<Version, Failure> {
    let version = tag
        .strip_prefix('v')
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .ok_or_else(|| Failure::new(format!("{tag} is not a version tag")))?;
    Version::parse(version)
}

/// What a release must hold, by name, to be offered: its six files, and its sums and their
/// signature where its tree signs them.
fn required_files(version: &Version, signed_sums: bool) -> Vec<String> {
    let mut names: Vec<String> = ReleaseAssets::of(version)
        .all()
        .into_iter()
        .map(|path| name_of(path).to_string())
        .collect();
    // The sums are ordinary for every release; only the signature of them may be missing, and
    // only for the one release the manifest says its tree does not sign.
    names.push(SUMS.to_string());
    if signed_sums {
        names.push(SIGNATURE.to_string());
    }
    names
}

/// Whether the release `version` is cut from a tree that signs its SHA256SUMS: all are, but a
/// bridge the manifest says is not.
fn signs_sums(version: &Version, manifest: &Manifest) -> bool {
    Channel::ALL.into_iter().all(|channel| {
        let bridge = manifest.bridge(channel);
        bridge.signed_sums || bridge.version != *version
    })
}

/// What is wrong with the release as GitHub holds it, for it to be offered. Reads through the API
/// only.
pub(crate) fn release_checks(
    means: &Means,
    release: &Release,
    version: &Version,
    latest: &[u8],
) -> Result<Vec<String>, Failure> {
    let api = means.api;
    let mut problems = Vec::new();
    let signed = signs_sums(version, means.manifest);
    for name in required_files(version, signed) {
        match release.asset(&name) {
            None => problems.push(format!("the release {} holds no {name}", release.tag)),
            Some(asset)
                if asset
                    .state
                    .as_deref()
                    .is_some_and(|state| state != "uploaded") =>
            {
                problems.push(format!("{name} of {} is not fully uploaded", release.tag));
            }
            Some(_) => {}
        }
    }
    // Nothing else is a file of the release: a stray asset is refused, as xtask's `release verify`
    // refuses it.
    let required = required_files(version, signed);
    for asset in &release.assets {
        if asset.name != SIGNATURE && !required.contains(&asset.name) {
            problems.push(format!(
                "the release {} holds {}, which is no file of it",
                release.tag, asset.name
            ));
        }
    }
    if !problems.is_empty() {
        return Ok(problems);
    }
    problems.extend(
        document_problems(latest, api.repo(), None, Some(version))
            .into_iter()
            .map(|problem| format!("{}'s latest.json: {problem}", release.tag)),
    );
    let assets = ReleaseAssets::of(version);
    let archive_name = name_of(&assets.archive);
    let signature_name = name_of(&assets.signature);
    let (Some(archive), Some(signature)) =
        (release.asset(archive_name), release.asset(signature_name))
    else {
        return Ok(problems);
    };
    let signature_bytes = api.bytes(signature)?;
    problems.extend(release_problems(latest, release, Some(&signature_bytes)));
    let archive_bytes = api.bytes(archive)?;
    problems.extend(crate::floor::problems_of_bytes(
        latest,
        &archive_bytes,
        api.runner().dir(),
    ));
    problems.extend(signature_problems(
        means.key,
        &signature_bytes,
        &archive_bytes,
        archive_name,
    ));
    // The list of the files' hashes is held to the files for every release; its signature is
    // checked wherever the release has one to carry.
    let sums = api.bytes(release.asset(SUMS).ok_or_else(|| Failure::new("no sums"))?)?;
    // Where a signature is there it is checked, for the release that must carry one and for the
    // one that may lack it alike.
    if let Some(asset) = release.asset(SIGNATURE) {
        let sig = api.bytes(asset)?;
        if let Err(why) = check_signature(means.key, &sig, &sums, &signed_name(version)) {
            problems.push(format!("{SIGNATURE} does not hold: {why}"));
        }
    }
    match listed_in(&sums) {
        Err(wrong) => problems.extend(wrong.into_iter().map(|row| format!("{SUMS}: {row}"))),
        Ok(listed) => {
            let wanted: Vec<&str> = assets.all().iter().map(|path| name_of(path)).collect();
            for name in &wanted {
                let Some(asset) = release.asset(name) else {
                    continue;
                };
                match listed.get(*name) {
                    None => problems.push(format!("{SUMS} lists no {name}")),
                    Some(hash) if *hash != api.identity(asset)? => {
                        problems.push(format!("{name} is not the file {SUMS} lists"))
                    }
                    Some(_) => {}
                }
            }
            for listed_name in listed.keys() {
                if !wanted.contains(&listed_name.as_str()) {
                    problems.push(format!(
                        "{SUMS} lists {listed_name}, which is no file of the release"
                    ));
                }
            }
        }
    }
    Ok(problems)
}

/// Whether each old feed `offer`'s channels need frozen names its bridge.
fn frozen_problems(world: &World, offer: &Offer, manifest: &Manifest) -> Vec<String> {
    let mut problems = Vec::new();
    for rule in offer.channels.iter().filter(|rule| rule.needs_frozen) {
        let bridge = &manifest.bridge(rule.channel).version;
        for feed in manifest.frozen_at_bridge(rule.channel) {
            let names = world
                .old
                .iter()
                .find(|old| old.feed.name == feed.name)
                .and_then(|old| old.latest.as_deref())
                .and_then(named);
            if names.as_ref() != Some(bridge) {
                problems.push(format!(
                    "{} is not frozen at {bridge} ({}): {} is offered only after that, so that the apps that read {} were handed {bridge} last",
                    feed.name,
                    names.map_or_else(|| "it names no release".to_string(), |n| format!("it names {n}")),
                    offer.version,
                    feed.name
                ));
            }
        }
    }
    problems
}

/// The plan: reads, and writes nothing. Everything that stops the offer is listed.
pub fn plan(means: &Means, tag: &str, source: &Source) -> Result<Plan, Failure> {
    let version = tag_of(tag)?;
    let manifest = means.manifest;
    let world = read(means.api, manifest)?;
    let mut found = problems(&world, manifest, means.api.repo());
    let offer = Offer::of(&version, manifest);
    let latest: Vec<u8> = match source {
        Source::Built(bytes) => {
            found.extend(
                document_problems(bytes, means.api.repo(), None, Some(&version))
                    .into_iter()
                    .map(|problem| format!("{tag}'s latest.json: {problem}")),
            );
            bytes.to_vec()
        }
        Source::Published => match world.releases.of(tag)? {
            Some(release) if !release.draft => match release.asset(LATEST) {
                Some(asset) => {
                    let latest = means.api.bytes(asset)?;
                    found.extend(release_checks(means, release, &version, &latest)?);
                    latest
                }
                None => {
                    found.push(format!("the release {tag} holds no {LATEST}"));
                    Vec::new()
                }
            },
            Some(_) => {
                found.push(format!(
                    "the release {tag} is a draft: nothing is offered of it"
                ));
                Vec::new()
            }
            None => {
                found.push(format!("there is no release {tag}"));
                Vec::new()
            }
        },
    };
    if !latest.is_empty() {
        found.extend(minimum_problems(&offer, manifest, &latest));
    }
    found.extend(frozen_problems(&world, &offer, manifest));
    let Some(branch) = &world.branch else {
        found.push(format!(
            "the branch {} does not exist: `feeds init` makes it",
            manifest.branch
        ));
        return Err(refused(&version, &found));
    };
    let mut moves = Vec::new();
    for channel in offer.served() {
        let Some(held) = branch.feed(channel) else {
            continue;
        };
        let action = match named(&held.bytes) {
            Some(current) if current < version => Action::Write,
            Some(current) if current == version => {
                if sha256_hex(&held.bytes) == sha256_hex(&latest) {
                    Action::Keep
                } else {
                    found.push(format!(
                        "{} names {version} with other bytes than its release's",
                        manifest.path(channel)
                    ));
                    Action::Keep
                }
            }
            Some(current) => Action::Leave(current),
            None => Action::Write,
        };
        moves.push((channel, action));
    }
    if !found.is_empty() {
        return Err(refused(&version, &found));
    }
    let mut pinned = Pinned::of(&world, manifest);
    for (channel, action) in &moves {
        if matches!(action, Action::Write | Action::Keep) {
            pinned
                .documents
                .insert(manifest.path(*channel).to_string(), latest.clone());
        }
    }
    // The archive the checks above read and verified, by the identity the API gave it then.
    if matches!(source, Source::Published) {
        let tag = format!("v{version}");
        if let Some(asset) = world
            .releases
            .public(&tag)?
            .and_then(|release| release.asset(&archive_name(&version)))
        {
            pinned.archives.insert(tag, means.api.identity(asset)?);
        }
    }
    Ok(Plan {
        version,
        latest,
        commit: branch.commit.clone(),
        files: branch.files.clone(),
        moves,
        pinned,
    })
}

fn refused(version: &Version, found: &[String]) -> Failure {
    Failure::new(format!(
        "{version} is not offered, and nothing was written:\n- {}",
        found.join("\n- ")
    ))
}

/// Where the branch stands after an update whose answer is not known: its commit, read up to five
/// times.
fn read_ref(means: &Means) -> Result<Option<String>, Failure> {
    let mut last = Failure::new("the branch could not be read");
    for attempt in 0..AGAIN {
        match means.api.branch(&means.manifest.branch) {
            Ok(commit) => return Ok(commit),
            Err(failure) => last = failure,
        }
        if attempt + 1 < AGAIN {
            thread::sleep(means.pause);
        }
    }
    Err(last)
}

/// Makes the commit of `plan` (blobs, tree, commit; none of it visible), and moves the branch to
/// it from the commit the plan read: the one call that writes a feed. Resolves to the commit.
pub fn write(means: &Means, plan: &Plan) -> Result<String, Failure> {
    let manifest = means.manifest;
    let api = means.api;
    let mut files = plan.files.clone();
    let blob = api.create_blob(&plan.latest)?;
    for channel in plan.writes() {
        files.insert(manifest.path(channel).to_string(), blob.clone());
    }
    let tree = api.create_tree(&files)?;
    let names: Vec<&str> = plan.writes().into_iter().map(Channel::name).collect();
    let message = format!("Offer {} on {}", plan.version, names.join(" and "));
    let commit = api.create_commit(&message, &tree, std::slice::from_ref(&plan.commit))?;
    move_branch_to(means, &commit, &plan.commit)
}

/// Moves the branch from `from` to `to`, and reads the outcome from the ref where the call's
/// answer is not success.
pub fn move_branch_to(means: &Means, to: &str, from: &str) -> Result<String, Failure> {
    let branch = &means.manifest.branch;
    let mut asked = 0;
    loop {
        asked += 1;
        let Err(failure) = means.api.move_branch(branch, to) else {
            return Ok(to.to_string());
        };
        match read_ref(means) {
            Ok(Some(at)) if at == to => return Ok(to.to_string()),
            Ok(Some(at)) if at == from => {
                if asked > AGAIN {
                    return Err(Failure::new(format!(
                        "the branch {branch} was not moved after {asked} asks ({failure}): the feeds are as they were, both valid: run this again"
                    )));
                }
                thread::sleep(means.pause);
            }
            Ok(Some(at)) => {
                return Err(Failure::new(format!(
                    "another run wrote: the branch {branch} is at {at}, neither the commit this run read ({from}) nor the one it made ({to}): nothing more was written"
                )))
            }
            Ok(None) => {
                return Err(Failure::new(format!(
                    "the branch {branch} is gone: it is not made again here"
                )))
            }
            Err(unread) => {
                return Err(Failure::new(format!(
                    "the branch {branch}'s update ended with {failure}, and the branch could not be read after ({unread}): the feeds serve the earlier or the new release, both valid: run this again"
                )))
            }
        }
    }
}

/// Offers `tag`: plan, write, confirm, prove. With `dry_run` it stops after the plan.
pub fn offer(
    means: &Means,
    tag: &str,
    source: &Source,
    dry_run: bool,
    archives: bool,
) -> Result<Offered, Failure> {
    let plan = plan(means, tag, source)?;
    if dry_run {
        return Ok(Offered {
            plan,
            commit: None,
            reads: 0,
        });
    }
    let mut commit = None;
    if !plan.writes().is_empty() {
        commit = Some(write(means, &plan)?);
        let world = read(means.api, means.manifest)?;
        let wrong = problems(&world, means.manifest, means.api.repo());
        if !wrong.is_empty() {
            return Err(Failure::new(format!(
                "the feeds were written and do not hold:\n- {}",
                wrong.join("\n- ")
            )));
        }
        for channel in plan.writes() {
            let held = world
                .branch
                .as_ref()
                .and_then(|branch| branch.feed(channel))
                .map(|held| held.id.clone());
            if held != Some(git_blob_id(&plan.latest)) {
                return Err(Failure::new(format!(
                    "{} does not hold {} after it was written",
                    means.manifest.path(channel),
                    plan.version
                )));
            }
        }
    }
    let proved = prove_pinned(
        means.api,
        means.manifest,
        means.public,
        Some(&plan.version),
        archives,
        &plan.pinned,
    )?;
    Ok(Offered {
        plan,
        commit,
        reads: proved.reads,
    })
}

/// A word for what `state` gives, for the callers that print it.
pub fn feed_state(world: &World, channel: Channel, manifest: &Manifest) -> String {
    world
        .branch
        .as_ref()
        .and_then(|branch| branch.feed(channel))
        .and_then(|held| state::named(&held.bytes))
        .map_or_else(
            || format!("{} holds nothing", manifest.path(channel)),
            |version| format!("{} names {version}", manifest.path(channel)),
        )
}
