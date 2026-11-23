//! `app/feeds.json`, as the rule reads it: the feeds of both generations, and
//! the bridge. The binary holds the file as it was when it was built, so the
//! job that publishes needs nothing of the tree, and the app's own test
//! (`app/src-tauri/src/updates.rs`) reads the same file for the addresses the
//! installed apps read.
//!
//! An installed app reads the `latest.json` of a rolling GitHub release, the
//! feed of its channel. The apps before the bridge (3.0.0-alpha.80 and earlier)
//! read `update-alpha` and `update-stable` (`legacy`); the bridge and every
//! release after it read `feed-alpha` and `feed-stable` (`feeds`). Which release
//! is the bridge is a decision, made when the release is cut: `bridge.version`.
//! `bridge.legacy` names the channels of the old generation that have a release
//! in use, which are the ones the bridge moves an old feed for.

use serde_json::Value;

use crate::failure::Failure;
use crate::version::{Channel, Version};

/// `app/feeds.json` as it was when this was built.
const EMBEDDED: &str = include_str!("../../../app/feeds.json");

/// The name of a feed for each channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feeds {
    alpha: String,
    stable: String,
}

impl Feeds {
    /// The feed of `channel`.
    pub fn of(&self, channel: Channel) -> &str {
        match channel {
            Channel::Alpha => &self.alpha,
            Channel::Stable => &self.stable,
        }
    }

    /// Whether `feed` is one of the two.
    pub fn contains(&self, feed: &str) -> bool {
        self.alpha == feed || self.stable == feed
    }
}

/// The bridge: the first release that reads the new feeds, and the one the old
/// apps are offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridge {
    pub version: Version,
    /// The channels whose old feed the bridge moves.
    pub legacy: Vec<Channel>,
}

/// The guards: for each channel, the first release that checks a system's minimum before it
/// downloads an update, and that reads a third generation of feeds ([`Guard::feeds`]). The apps
/// before it read [`Manifest::feeds`]; the feed of a channel that has a guard is pinned to it, so
/// that every app that reads it is offered the guard first, whatever its system, and the guard
/// refuses what the system cannot run. A channel with no guard yet has its old feed moved along
/// with the release, as it was, until it is decided which release bridges it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// The feeds the guards and every release after them read.
    pub feeds: Feeds,
    /// Alpha's guard: the release the second-generation alpha feed is pinned to.
    pub alpha: Version,
    /// Stable's guard, once it is decided: the release the second-generation stable feed is pinned to.
    pub stable: Option<Version>,
    /// The highest macOS minimum the apps without the check have been handed: no feed they read
    /// is given a release that declares more.
    pub highest_minimum: String,
}

impl Guard {
    /// The release `channel`'s old feed is pinned to, where it has one.
    pub fn of(&self, channel: Channel) -> Option<&Version> {
        match channel {
            Channel::Alpha => Some(&self.alpha),
            Channel::Stable => self.stable.as_ref(),
        }
    }

    /// The channels whose old feed is pinned.
    pub fn pinned(&self) -> Vec<Channel> {
        Channel::ALL
            .into_iter()
            .filter(|channel| self.of(*channel).is_some())
            .collect()
    }

    /// The earliest release of any guard.
    pub fn first(&self) -> &Version {
        self.stable
            .as_ref()
            .map_or(&self.alpha, |stable| stable.min(&self.alpha))
    }
}

/// What the rule needs of `app/feeds.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub feeds: Feeds,
    pub legacy: Feeds,
    pub bridge: Bridge,
    pub guard: Option<Guard>,
}

/// The feed that `group.channel` names in `document`.
fn feed_of(document: &Value, group: &str, channel: Channel) -> Result<String, Failure> {
    document
        .get(group)
        .and_then(|feeds| feeds.get(channel.name()))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            Failure::new(format!(
                "app/feeds.json: {group}.{} names no feed",
                channel.name()
            ))
        })
}

fn feeds_of(document: &Value, group: &str) -> Result<Feeds, Failure> {
    Ok(Feeds {
        alpha: feed_of(document, group, Channel::Alpha)?,
        stable: feed_of(document, group, Channel::Stable)?,
    })
}

/// The version `entry` of the guard names, or none where the channel has no guard yet (the entry
/// is absent, null or an empty object); a version that belongs to the channel, and comes after
/// `after` (or is it, where not `strictly`).
fn entry_of(
    guard: &Value,
    channel: Channel,
    after: &Version,
    strictly: bool,
) -> Result<Option<Version>, Failure> {
    let name = channel.name();
    let entry = match guard.get(name) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(entry)) if entry.is_empty() => return Ok(None),
        Some(entry) => entry,
    };
    let version = entry
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Failure::new(format!(
                "app/feeds.json: guard.{name}.version names no release"
            ))
        })?;
    let version = Version::parse(version)?;
    if !version.channels().contains(&channel) {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.{name}.version {version} does not belong to the {name} channel"
        )));
    }
    if version < *after || (strictly && version == *after) {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.{name}.version {version} does not come after {after}"
        )));
    }
    Ok(Some(version))
}

/// The guards `document` names: feeds named nowhere else, alpha's guard after the bridge, and
/// stable's, where it has one, not before alpha's.
fn guard_of(
    guard: &Value,
    highest: Option<&Value>,
    bridge: &Version,
    feeds: &Feeds,
    legacy: &Feeds,
) -> Result<Guard, Failure> {
    let named = feeds_of(guard, "feeds")
        .map_err(|_| Failure::new("app/feeds.json: guard.feeds names no feed for each channel"))?;
    let taken = [
        feeds.of(Channel::Alpha),
        feeds.of(Channel::Stable),
        legacy.of(Channel::Alpha),
        legacy.of(Channel::Stable),
    ];
    for channel in Channel::ALL {
        if taken.contains(&named.of(channel)) {
            return Err(Failure::new("app/feeds.json: a feed is named twice"));
        }
    }
    if named.of(Channel::Alpha) == named.of(Channel::Stable) {
        return Err(Failure::new("app/feeds.json: a feed is named twice"));
    }
    let Some(alpha) = entry_of(guard, Channel::Alpha, bridge, true)? else {
        return Err(Failure::new(
            "app/feeds.json: guard.alpha names no release: the first channel's guard is the one the rule starts from",
        ));
    };
    let stable = entry_of(guard, Channel::Stable, &alpha, false)?;
    let highest_minimum = highest
        .and_then(|highest| highest.get("macos"))
        .and_then(Value::as_str)
        .filter(|text| numbers(text).is_some())
        .ok_or_else(|| {
            Failure::new(
                "app/feeds.json: highest_minimum_without_check.macos names no macOS version",
            )
        })?
        .to_string();
    Ok(Guard {
        feeds: named,
        alpha,
        stable,
        highest_minimum,
    })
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

impl Manifest {
    /// The feeds the newest release reads: the guard's where there is one.
    pub fn current(&self) -> &Feeds {
        self.guard
            .as_ref()
            .map_or(&self.feeds, |guard| &guard.feeds)
    }

    /// The feeds no release moves any more, once the one they are pinned to has.
    pub fn pinned_feeds(&self) -> Vec<&str> {
        let mut pinned: Vec<&str> = self
            .bridge
            .legacy
            .iter()
            .map(|channel| self.legacy.of(*channel))
            .collect();
        if let Some(guard) = &self.guard {
            pinned.extend(
                guard
                    .pinned()
                    .into_iter()
                    .map(|channel| self.feeds.of(channel)),
            );
        }
        pinned
    }

    /// The feed the apps that read the pinned `feed` are moved on to by the release it is pinned to.
    pub fn successor_of(&self, feed: &str) -> Option<&str> {
        for channel in Channel::ALL {
            if self.bridge.legacy.contains(&channel) && self.legacy.of(channel) == feed {
                return Some(self.feeds.of(channel));
            }
            if let Some(guard) = &self.guard {
                if guard.of(channel).is_some() && self.feeds.of(channel) == feed {
                    return Some(guard.feeds.of(channel));
                }
            }
        }
        None
    }

    /// `document` itself, once it says what the rule needs of it: the feeds of
    /// both generations, none named twice, and a bridge that is a release and
    /// names, among the channels it belongs to, the ones in use.
    pub fn from_json(document: &Value) -> Result<Self, Failure> {
        let feeds = feeds_of(document, "feeds")?;
        let legacy = feeds_of(document, "legacy")?;
        let named = [
            feeds.of(Channel::Alpha),
            feeds.of(Channel::Stable),
            legacy.of(Channel::Alpha),
            legacy.of(Channel::Stable),
        ];
        let distinct: std::collections::BTreeSet<_> = named.iter().collect();
        if distinct.len() != named.len() {
            return Err(Failure::new("app/feeds.json: a feed is named twice"));
        }
        let bridge = document.get("bridge");
        let Some(version) = bridge
            .and_then(|bridge| bridge.get("version"))
            .and_then(Value::as_str)
        else {
            return Err(Failure::new(
                "app/feeds.json: bridge.version names no release",
            ));
        };
        let version = Version::parse(version)?;
        let belongs = version.channels();
        let in_use = bridge.and_then(|bridge| bridge.get("legacy"));
        let channels: Option<Vec<Channel>> = in_use
            .and_then(Value::as_array)
            .filter(|listed| !listed.is_empty())
            .and_then(|listed| {
                listed
                    .iter()
                    .map(|name| name.as_str().and_then(Channel::from_name))
                    .collect()
            })
            .filter(|channels: &Vec<Channel>| channels.iter().all(|c| belongs.contains(c)));
        let Some(channels) = channels else {
            let belongs: Vec<_> = belongs.iter().map(|channel| channel.name()).collect();
            return Err(Failure::new(format!(
                "app/feeds.json: bridge.legacy names the channels in use that {version} belongs to ({}); it names {}",
                belongs.join(", "),
                in_use.map_or_else(|| "undefined".to_string(), Value::to_string),
            )));
        };
        let guard = match document.get("guard") {
            None | Some(Value::Null) => None,
            Some(guard) => Some(guard_of(
                guard,
                document.get("highest_minimum_without_check"),
                &version,
                &feeds,
                &legacy,
            )?),
        };
        Ok(Self {
            feeds,
            legacy,
            bridge: Bridge {
                version,
                legacy: channels,
            },
            guard,
        })
    }

    /// The manifest this was built with.
    pub fn embedded() -> Result<Self, Failure> {
        let document: Value = serde_json::from_str(EMBEDDED)
            .map_err(|cause| Failure::new(format!("app/feeds.json: {cause}")))?;
        Self::from_json(&document)
    }
}
