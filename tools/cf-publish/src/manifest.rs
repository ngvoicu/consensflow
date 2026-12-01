//! `app/feeds.json`, as the rule reads it: the branch the new feeds live on, the two bridges, the
//! old feeds and what each is pinned to, the names that must never exist, and the highest macOS
//! minimum a release may declare for the apps that cannot check one. The binary holds the file as
//! it was when it was built, so the job that publishes needs nothing of the tree; only main's
//! copy decides a feed, and the app's own test (`app/src-tauri/src/updates.rs`) reads the same
//! file for the addresses the installed apps read.
//!
//! One value per bridge, and no release number anywhere else in the code but in fixtures.

use serde_json::Value;

use crate::failure::Failure;
use crate::version::{Channel, Version};

/// `app/feeds.json` as it was when this was built.
const EMBEDDED: &str = include_str!("../../../app/feeds.json");

/// A channel's bridge: the last release its old feed is written to, and the first the apps that
/// check a system's minimum read the new feed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridge {
    pub version: Version,
    /// Whether the release is cut from a tree that signs its SHA256SUMS: Stable's bridge is cut
    /// from 3.0.5's tree, which does not, and is exempt by this, never by its number.
    pub signed_sums: bool,
}

/// What an old feed is pinned to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// A release named here.
    Release(Version),
    /// The bridge of a channel: the feed's last write is that release.
    Bridge(Channel),
}

/// A feed the apps before the bridges read: a release of the repository that holds one file,
/// `latest.json`, and is written once more, at its bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldFeed {
    pub name: String,
    pub channel: Channel,
    pub pin: Pin,
}

/// What the rule needs of `app/feeds.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The branch the new feeds live on.
    pub branch: String,
    alpha_path: String,
    stable_path: String,
    alpha: Bridge,
    stable: Bridge,
    pub old: Vec<OldFeed>,
    /// Names no release may ever have.
    pub never: Vec<String>,
    /// The highest macOS minimum a release the apps without the check read may declare.
    pub highest_minimum: String,
}

/// A system version as its numbers: one to three parts of one to nine digits, as the release tool
/// writes one and the app reads one.
pub fn numbers(text: &str) -> Option<Vec<u64>> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() > 3
        || !parts
            .iter()
            .all(|part| (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    parts.iter().map(|part| part.parse().ok()).collect()
}

/// Two system versions compared as numbers, a missing part being 0.
pub fn at_most(left: &[u64], right: &[u64]) -> bool {
    let pad = |v: &[u64]| [0, 1, 2].map(|i| v.get(i).copied().unwrap_or(0));
    pad(left) <= pad(right)
}

fn text<'a>(document: &'a Value, pointer: &str) -> Result<&'a str, Failure> {
    document
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| Failure::new(format!("app/feeds.json: {pointer} names nothing")))
}

fn path_of(document: &Value, channel: Channel) -> Result<String, Failure> {
    let path = text(document, &format!("/paths/{}", channel.name()))?;
    let plain = path.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    });
    if !plain || path.starts_with('/') {
        return Err(Failure::new(format!(
            "app/feeds.json: paths.{} is not a plain path ({path})",
            channel.name()
        )));
    }
    Ok(path.to_string())
}

fn bridge_of(document: &Value, channel: Channel) -> Result<Bridge, Failure> {
    let name = channel.name();
    let version = Version::parse(text(document, &format!("/bridge/{name}/version"))?)?;
    if version.is_prerelease() != (channel == Channel::Alpha) {
        return Err(Failure::new(format!(
            "app/feeds.json: bridge.{name} {version} does not belong to the {name} channel"
        )));
    }
    let signed_sums = match document.pointer(&format!("/bridge/{name}/signed_sums")) {
        None => true,
        Some(Value::Bool(signed)) => *signed,
        Some(_) => {
            return Err(Failure::new(format!(
                "app/feeds.json: bridge.{name}.signed_sums is not true or false"
            )))
        }
    };
    Ok(Bridge {
        version,
        signed_sums,
    })
}

impl Manifest {
    /// `document` itself, once it says what the rule needs of it.
    pub fn from_json(document: &Value) -> Result<Self, Failure> {
        let branch = text(document, "/branch")?.to_string();
        let alpha_path = path_of(document, Channel::Alpha)?;
        let stable_path = path_of(document, Channel::Stable)?;
        if alpha_path == stable_path {
            return Err(Failure::new("app/feeds.json: a path is named twice"));
        }
        let alpha = bridge_of(document, Channel::Alpha)?;
        let stable = bridge_of(document, Channel::Stable)?;
        let mut old = Vec::new();
        let listed = document
            .get("old")
            .and_then(Value::as_object)
            .filter(|listed| !listed.is_empty())
            .ok_or_else(|| Failure::new("app/feeds.json: old names no feed"))?;
        for (name, entry) in listed {
            let channel = entry
                .get("channel")
                .and_then(Value::as_str)
                .and_then(Channel::from_name)
                .ok_or_else(|| {
                    Failure::new(format!(
                        "app/feeds.json: old.{name}.channel names no channel"
                    ))
                })?;
            let pin = match entry.get("pin").and_then(Value::as_str) {
                Some("bridge") => Pin::Bridge(channel),
                Some(version) => Pin::Release(Version::parse(version)?),
                None => {
                    return Err(Failure::new(format!(
                        "app/feeds.json: old.{name}.pin names nothing"
                    )))
                }
            };
            old.push(OldFeed {
                name: name.clone(),
                channel,
                pin,
            });
        }
        let never: Vec<String> = document
            .get("never")
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut named: Vec<&str> = old.iter().map(|feed| feed.name.as_str()).collect();
        named.extend(never.iter().map(String::as_str));
        let distinct: std::collections::BTreeSet<_> = named.iter().collect();
        if distinct.len() != named.len() {
            return Err(Failure::new("app/feeds.json: a name is listed twice"));
        }
        let highest_minimum = document
            .pointer("/highest_minimum_without_check/macos")
            .and_then(Value::as_str)
            .filter(|text| numbers(text).is_some())
            .ok_or_else(|| {
                Failure::new(
                    "app/feeds.json: highest_minimum_without_check.macos names no macOS version",
                )
            })?
            .to_string();
        Ok(Self {
            branch,
            alpha_path,
            stable_path,
            alpha,
            stable,
            old,
            never,
            highest_minimum,
        })
    }

    /// The manifest this was built with.
    pub fn embedded() -> Result<Self, Failure> {
        let document: Value = serde_json::from_str(EMBEDDED)
            .map_err(|cause| Failure::new(format!("app/feeds.json: {cause}")))?;
        Self::from_json(&document)
    }

    /// The bridge of `channel`.
    pub fn bridge(&self, channel: Channel) -> &Bridge {
        match channel {
            Channel::Alpha => &self.alpha,
            Channel::Stable => &self.stable,
        }
    }

    /// Where `channel`'s feed is, in the branch.
    pub fn path(&self, channel: Channel) -> &str {
        match channel {
            Channel::Alpha => &self.alpha_path,
            Channel::Stable => &self.stable_path,
        }
    }

    /// The release an old feed is pinned to: its last write.
    pub fn pin_of<'a>(&'a self, feed: &'a OldFeed) -> &'a Version {
        match &feed.pin {
            Pin::Release(version) => version,
            Pin::Bridge(channel) => &self.bridge(*channel).version,
        }
    }

    /// The old feed named `name`.
    pub fn old_feed(&self, name: &str) -> Option<&OldFeed> {
        self.old.iter().find(|feed| feed.name == name)
    }

    /// The old feeds that get their one last write at `channel`'s bridge.
    pub fn frozen_at_bridge(&self, channel: Channel) -> Vec<&OldFeed> {
        self.old
            .iter()
            .filter(|feed| feed.pin == Pin::Bridge(channel))
            .collect()
    }

    /// The raw address of `channel`'s new feed under `base` (`…/refs/heads/<branch>`).
    pub fn raw_url(&self, base: &str, channel: Channel) -> String {
        format!("{base}/{}", self.path(channel))
    }
}
