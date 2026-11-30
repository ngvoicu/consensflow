//! `feeds init`, once: makes the branch of the new feeds, both endpoints in one call.
//!
//! Given the two releases to start from (what `feed-alpha` and `feed-stable` name on the day), it
//! authenticates and validates both documents, checks each equals its old feed's bytes, makes the
//! root commit and creates the branch in one call. The branch already there with the same files:
//! nothing to do. With other files: refused. Then prove. The ruleset on the branch is made first,
//! by a repository admin: nothing here runs without it.

use std::collections::{BTreeMap, BTreeSet};
use std::thread;

use crate::failure::Failure;
use crate::offer::Means;
use crate::prove::prove;
use crate::retained;
use crate::state::{old_problems, read, LATEST};
use crate::valid::document_problems;
use crate::version::{Channel, Version};

/// The README the branch carries.
pub const README: &str = "# The update feeds\n\n\
This branch holds the two files the installed ConsensFlow apps read to learn of a new release:\n\
`alpha/latest.json` and `stable/latest.json`. Every commit on it is one feed move, made by the\n\
`Feeds` workflow of this repository from the releases it publishes, and by nothing else: nobody\n\
pushes to it by hand. A ruleset forbids deleting it and any update that is not a fast-forward.\n";

/// What `init` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inited {
    /// The branch was made at this commit.
    Made(String),
    /// The branch was there with exactly these files: nothing was written.
    Already,
}

/// The `latest.json` of the public release `tag`, and what is wrong with it as the start of the
/// new feed of `channel`.
fn start_of(
    means: &Means,
    world: &crate::state::World,
    tag: &str,
    channel: Channel,
) -> Result<(Vec<u8>, Vec<String>), Failure> {
    let Some(release) = world.releases.public(tag)? else {
        return Ok((Vec::new(), vec![format!("{tag} is not a public release")]));
    };
    let Some(asset) = release.asset(LATEST) else {
        return Ok((Vec::new(), vec![format!("{tag} holds no {LATEST}")]));
    };
    let bytes = means.api.bytes(asset)?;
    let version = tag
        .strip_prefix('v')
        .and_then(|text| Version::parse(text).ok());
    let mut problems: Vec<String> =
        document_problems(&bytes, means.api.repo(), Some(channel), version.as_ref())
            .into_iter()
            .map(|problem| format!("{tag}'s latest.json: {problem}"))
            .collect();
    if version.is_none() {
        problems.push(format!("{tag} is not a version tag"));
    }
    Ok((bytes, problems))
}

/// Makes the branch from the two releases `alpha_from` and `stable_from` (tags). With `dry_run`
/// it plans and writes nothing.
pub fn init(
    means: &Means,
    alpha_from: &str,
    stable_from: &str,
    dry_run: bool,
) -> Result<Inited, Failure> {
    let manifest = means.manifest;
    let api = means.api;
    let world = read(api, manifest)?;
    let mut found = old_problems(&world, manifest);
    if !world.protected {
        found.push(format!(
            "the branch {} is not protected: the ruleset is made first, by a repository admin",
            manifest.branch
        ));
    }
    let mut documents = BTreeMap::new();
    for (channel, tag) in [(Channel::Alpha, alpha_from), (Channel::Stable, stable_from)] {
        let (bytes, problems) = start_of(means, &world, tag, channel)?;
        found.extend(problems);
        for feed in manifest.frozen_at_bridge(channel) {
            let held = world
                .old
                .iter()
                .find(|old| old.feed.name == feed.name)
                .and_then(|old| old.latest.as_ref());
            if held != Some(&bytes) {
                found.push(format!(
                    "{tag}'s latest.json is not what {} serves: the new {} feed starts as its old one",
                    feed.name,
                    channel.name()
                ));
            }
        }
        documents.insert(channel, bytes);
    }
    // Every release the clients still read, and each a feed names, is judged as a feed serves it
    // before anything is written.
    let mut retained: BTreeSet<String> = world.named.keys().cloned().collect();
    retained.extend([alpha_from.to_string(), stable_from.to_string()]);
    let (more, _) = retained::all(api, &world.releases, &retained, means.key, manifest)?;
    found.extend(more);
    if let Some(branch) = &world.branch {
        let same = Channel::ALL
            .into_iter()
            .all(|channel| branch.feed(channel).map(|held| &held.bytes) == documents.get(&channel))
            && branch.files.keys().all(|path| {
                path == "README.md" || Channel::ALL.iter().any(|c| manifest.path(*c) == path)
            });
        if !same {
            found.push(format!(
                "the branch {} exists and holds other files than these: nothing is changed",
                manifest.branch
            ));
        }
    }
    if !found.is_empty() {
        return Err(Failure::new(format!(
            "the new feeds are not made, and nothing was written:\n- {}",
            found.join("\n- ")
        )));
    }
    if dry_run {
        // "Would be made" is said of a plan that still held.
        api.last_read()?;
        return Ok(if world.branch.is_some() {
            Inited::Already
        } else {
            Inited::Made("(dry run)".to_string())
        });
    }
    let done = if world.branch.is_some() {
        Inited::Already
    } else {
        let mut files = BTreeMap::new();
        for channel in Channel::ALL {
            let id = api.create_blob(&documents[&channel])?;
            files.insert(manifest.path(channel).to_string(), id);
        }
        files.insert("README.md".to_string(), api.create_blob(README.as_bytes())?);
        let tree = api.create_tree(&files)?;
        let commit = api.create_commit(
            &format!("Start the feeds at {alpha_from} and {stable_from}"),
            &tree,
            &[],
        )?;
        api.made_commit(&commit, &tree, &[], &files)?;
        api.open_branch(&manifest.branch);
        let mut asked = 0;
        loop {
            asked += 1;
            let Err(failure) = api.create_branch(&manifest.branch, &commit) else {
                break;
            };
            match api.branch(&manifest.branch) {
                Ok(Some(at)) if at == commit => break,
                Ok(None) if asked <= 5 => thread::sleep(means.pause),
                Ok(None) => {
                    return Err(Failure::new(format!(
                        "the branch {} was not made after {asked} asks ({failure}): nothing is there, run this again",
                        manifest.branch
                    )))
                }
                Ok(Some(at)) => {
                    return Err(Failure::new(format!(
                        "another run wrote: the branch {} is at {at}, not the commit this run made ({commit})",
                        manifest.branch
                    )))
                }
                Err(unread) => {
                    return Err(Failure::new(format!(
                        "the branch's creation ended with {failure}, and the branch could not be read after ({unread}): run this again"
                    )))
                }
            }
        }
        api.close_branch(&manifest.branch, &commit)?;
        Inited::Made(commit)
    };
    prove(api, manifest, means.public, None, None)?;
    Ok(done)
}
