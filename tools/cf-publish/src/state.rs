//! The state every operation agrees on, read through the API alone, and the invariant it must
//! satisfy after every operation, whichever release came last:
//!
//! 1. the branch of the new feeds exists, is protected, and holds exactly its two feed files (and
//!    a README);
//! 2. each new feed is authentic (its bytes are the `latest.json` of the public release it
//!    names) and valid as the installed app requires ([`crate::valid`]); the stable feed names
//!    no prerelease;
//! 3. each old feed is authentic and under its ceiling: its release is public and holds exactly
//!    one file, `latest.json`, whose bytes are the `latest.json` of the release it names; that
//!    version is at most its pin (the feed the first bridge was cut for: exactly its pin); and it
//!    declares a macOS minimum of the manifest's highest at most, or none;
//! 4. the names the manifest says must never exist have no release, draft or public;
//! 5. each public address serves exactly those bytes (`prove` reads them; nothing else does);
//! 6. along the branch's history no feed's version goes down (held by what writes it: a ref
//!    moves only forward, to a commit that does not lower a feed).
//!
//! Reading is [`read`], which fails where GitHub cannot be read and never turns that into an
//! absence; judging is [`problems`], which only looks at what was read.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::api::{Api, Release};
use crate::digest::{git_blob_id, sha256_hex};
use crate::failure::Failure;
use crate::manifest::{at_most, numbers, Manifest, OldFeed};
use crate::valid::document_problems;
use crate::version::{named_release, Channel, Version};

/// The file a release holds, and a feed is.
pub const LATEST: &str = "latest.json";

/// A file of the feeds' branch, read and held to its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: String,
    pub bytes: Vec<u8>,
}

/// The branch of the new feeds, as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// The commit it is at.
    pub commit: String,
    /// Every file in it, by path, with its id.
    pub files: BTreeMap<String, String>,
    /// Each channel's feed, where the branch holds it.
    pub feeds: BTreeMap<&'static str, Held>,
}

impl Branch {
    /// `channel`'s feed.
    pub fn feed(&self, channel: Channel) -> Option<&Held> {
        self.feeds.get(channel.name())
    }
}

/// An old feed, as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Old {
    pub feed: OldFeed,
    /// Its release, public or a draft.
    pub release: Option<Release>,
    /// The bytes of its `latest.json`, where it holds one.
    pub latest: Option<Vec<u8>>,
}

/// Everything the invariant names, as read.
#[derive(Clone, Debug)]
pub struct World {
    pub releases: crate::api::Releases,
    pub branch: Option<Branch>,
    pub protected: bool,
    pub old: Vec<Old>,
    /// The `latest.json` of each release a feed names, by tag; none where the release is not
    /// public or holds none.
    pub named: BTreeMap<String, Option<Vec<u8>>>,
    /// The names that must never exist, each with whether a release of it, draft or public, does.
    pub never: Vec<(String, bool)>,
}

/// The bytes of the `latest.json` of the public release `tag`, none where it is not there.
fn latest_of(
    api: &Api,
    releases: &crate::api::Releases,
    tag: &str,
) -> Result<Option<Vec<u8>>, Failure> {
    let Some(release) = releases.public(tag)? else {
        return Ok(None);
    };
    let Some(asset) = release.asset(LATEST) else {
        return Ok(None);
    };
    api.bytes(asset).map(Some)
}

/// The version a document names, as text.
fn named_tag(bytes: &[u8]) -> Option<String> {
    named_release(bytes).map(|version| format!("v{version}"))
}

/// Reads the state, through the API alone. `releases` is the listing the caller already holds,
/// where it has one; none lists again.
pub fn read(api: &Api, manifest: &Manifest) -> Result<World, Failure> {
    let releases = api.releases()?;
    let protected = api.protected(&manifest.branch)?;
    let branch = match api.branch(&manifest.branch)? {
        None => None,
        Some(commit) => {
            let (tree, _) = api.commit(&commit)?;
            let files = api.tree(&tree)?;
            let mut feeds = BTreeMap::new();
            for channel in Channel::ALL {
                if let Some(id) = files.get(manifest.path(channel)) {
                    let bytes = api.blob(id)?;
                    feeds.insert(
                        channel.name(),
                        Held {
                            id: id.clone(),
                            bytes,
                        },
                    );
                }
            }
            Some(Branch {
                commit,
                files,
                feeds,
            })
        }
    };
    let mut old = Vec::new();
    for feed in &manifest.old {
        let release = releases.of(&feed.name)?.cloned();
        let latest = match release
            .as_ref()
            .filter(|release| !release.draft)
            .and_then(|release| release.asset(LATEST))
        {
            Some(asset) => Some(api.bytes(asset)?),
            None => None,
        };
        old.push(Old {
            feed: feed.clone(),
            release,
            latest,
        });
    }
    let mut tags: Vec<String> = Vec::new();
    if let Some(branch) = &branch {
        tags.extend(
            branch
                .feeds
                .values()
                .filter_map(|held| named_tag(&held.bytes)),
        );
    }
    tags.extend(
        old.iter()
            .filter_map(|old| old.latest.as_deref().and_then(named_tag)),
    );
    tags.sort();
    tags.dedup();
    let mut named = BTreeMap::new();
    for tag in tags {
        let latest = latest_of(api, &releases, &tag)?;
        named.insert(tag, latest);
    }
    let mut never = Vec::new();
    for name in &manifest.never {
        let there = releases.of(name)?.is_some();
        never.push((name.clone(), there));
    }
    Ok(World {
        never,
        releases,
        branch,
        protected,
        old,
        named,
    })
}

/// The release a feed's document names: its version.
fn version_of(bytes: &[u8]) -> Option<Version> {
    named_release(bytes)
}

fn declared_minimum(bytes: &[u8]) -> Option<Value> {
    let document: Value = serde_json::from_slice(bytes).ok()?;
    document
        .pointer("/consensflow/minimum_system/macos")
        .cloned()
}

/// What breaks the invariant in `world`, as sentences; none where it holds.
pub fn problems(world: &World, manifest: &Manifest, repo: &str) -> Vec<String> {
    let mut problems = new_problems(world, manifest, repo);
    problems.extend(old_problems(world, manifest));
    problems
}

/// What breaks the invariant (1) and (2): the branch and the new feeds.
pub fn new_problems(world: &World, manifest: &Manifest, repo: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let branch_name = &manifest.branch;
    match &world.branch {
        None => problems.push(format!("the branch {branch_name} does not exist")),
        Some(branch) => {
            let mut allowed: Vec<&str> = Channel::ALL
                .iter()
                .map(|channel| manifest.path(*channel))
                .collect();
            allowed.push("README.md");
            for path in branch.files.keys() {
                if !allowed.contains(&path.as_str()) {
                    problems.push(format!(
                        "the branch {branch_name} holds {path}, which is no feed of it"
                    ));
                }
            }
            for channel in Channel::ALL {
                let path = manifest.path(channel);
                let Some(held) = branch.feed(channel) else {
                    problems.push(format!("the branch {branch_name} holds no {path}"));
                    continue;
                };
                if git_blob_id(&held.bytes) != held.id {
                    problems.push(format!("{path} does not read as its id {}", held.id));
                }
                for problem in document_problems(&held.bytes, repo, Some(channel), None) {
                    problems.push(format!("{path}: {problem}"));
                }
                match named_tag(&held.bytes) {
                    None => {}
                    Some(tag) => match world.named.get(&tag) {
                        Some(Some(release_bytes)) if *release_bytes == held.bytes => {}
                        Some(Some(_)) => problems.push(format!(
                            "{path} is not the latest.json of the release {tag} it names: another file by that name"
                        )),
                        _ => problems.push(format!(
                            "{path} names {tag}, which is not a public release holding a {LATEST}"
                        )),
                    },
                }
            }
        }
    }
    if !world.protected {
        problems.push(format!(
            "the branch {branch_name} is not protected: a rule against deleting it and against an update that is not a fast-forward is needed first"
        ));
    }
    problems
}

/// What breaks the invariant (3) and (4): the old feeds, and the names that must not exist.
pub fn old_problems(world: &World, manifest: &Manifest) -> Vec<String> {
    let mut problems = Vec::new();
    for old in &world.old {
        let name = &old.feed.name;
        let Some(release) = &old.release else {
            problems.push(format!("the old feed {name} has no release"));
            continue;
        };
        if release.draft {
            problems.push(format!("the old feed {name} is a draft"));
            continue;
        }
        let names: Vec<&str> = release
            .assets
            .iter()
            .map(|asset| asset.name.as_str())
            .collect();
        if names != [LATEST] {
            problems.push(format!(
                "the old feed {name} holds {} instead of {LATEST} alone",
                if names.is_empty() {
                    "no file".to_string()
                } else {
                    names.join(", ")
                }
            ));
        }
        let Some(bytes) = &old.latest else {
            if names.contains(&LATEST) {
                problems.push(format!("the old feed {name}'s {LATEST} could not be read"));
            } else {
                problems.push(format!("THE FEED {name} HAS NO {LATEST}"));
            }
            continue;
        };
        let Some(version) = version_of(bytes) else {
            problems.push(format!("the old feed {name} names no release"));
            continue;
        };
        let tag = format!("v{version}");
        match world.named.get(&tag) {
            Some(Some(release_bytes)) if release_bytes == bytes => {}
            Some(Some(_)) => problems.push(format!(
                "the old feed {name} is not the latest.json of the release {tag} it names"
            )),
            _ => problems.push(format!(
                "the old feed {name} names {tag}, which is not a public release holding a {LATEST}"
            )),
        }
        let pin = manifest.pin_of(&old.feed);
        let exact = matches!(old.feed.pin, crate::manifest::Pin::Release(_));
        if exact && version != *pin {
            problems.push(format!(
                "the old feed {name} names {version}, and it is pinned to {pin} and never written"
            ));
        } else if version > *pin {
            problems.push(format!(
                "the old feed {name} names {version}, above {pin} it is pinned to"
            ));
        }
        if let Some(declared) = declared_minimum(bytes) {
            let ceiling = numbers(&manifest.highest_minimum).unwrap_or_default();
            match declared.as_str().and_then(numbers) {
                Some(wanted) if at_most(&wanted, &ceiling) => {}
                _ => problems.push(format!(
                    "the old feed {name} declares macOS {declared}, above {}",
                    manifest.highest_minimum
                )),
            }
        }
    }
    for (never, there) in &world.never {
        if *there {
            problems.push(format!("{never} exists, and no release of that name may"));
        }
    }
    problems
}

/// How long a public address is waited on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// A raw address: up to twice the cache's lifetime (ten minutes).
    Raw,
    /// A release download: five minutes.
    Download,
}

/// What one public address must serve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expect {
    pub name: String,
    pub url: String,
    pub bytes: Vec<u8>,
    pub wait: Wait,
}

/// The five public addresses and the exact bytes each must serve, from the state alone. `raw` is
/// where the branch is served (`…/refs/heads/<branch>`), `download` where releases are.
pub fn expected(
    world: &World,
    manifest: &Manifest,
    raw: &str,
    download: &str,
) -> Result<Vec<Expect>, Failure> {
    let mut found = Vec::new();
    let branch = world
        .branch
        .as_ref()
        .ok_or_else(|| Failure::new(format!("the branch {} does not exist", manifest.branch)))?;
    for channel in Channel::ALL {
        let held = branch.feed(channel).ok_or_else(|| {
            Failure::new(format!("the branch holds no {}", manifest.path(channel)))
        })?;
        found.push(Expect {
            name: manifest.path(channel).to_string(),
            url: manifest.raw_url(raw, channel),
            bytes: held.bytes.clone(),
            wait: Wait::Raw,
        });
    }
    for old in &world.old {
        let bytes = old
            .latest
            .clone()
            .ok_or_else(|| Failure::new(format!("THE FEED {} HAS NO {LATEST}", old.feed.name)))?;
        found.push(Expect {
            name: old.feed.name.clone(),
            url: format!("{download}/{}/{LATEST}", old.feed.name),
            bytes,
            wait: Wait::Download,
        });
    }
    Ok(found)
}

/// The version a feed's bytes name.
pub fn named(bytes: &[u8]) -> Option<Version> {
    version_of(bytes)
}

/// The SHA-256 of a feed's bytes.
pub fn hash_of(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}
