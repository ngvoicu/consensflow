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

/// The bridges to the apps that check a system's minimum, one per channel: the last release the
/// channel's second-generation feed (`feed-alpha`, `feed-stable`) is moved to. The apps that read
/// it are offered that release and nothing after it. It checks a system's minimum before it
/// downloads an update, and reads the third generation of feeds ([`Guard::feeds`]), which every
/// release after it moves instead. The two channels' bridges are independent: Stable's (a
/// maintenance release) is older than Alpha's, and either is cut first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// The feeds the bridges and every release after them read.
    pub feeds: Feeds,
    /// Alpha's bridge: the last release `feed-alpha` is moved to.
    pub alpha: Version,
    /// Stable's bridge: the last release `feed-stable` is moved to.
    pub stable: Version,
    /// The highest macOS minimum the apps without the check have been handed: no feed they read
    /// is given a release that declares more.
    pub highest_minimum: String,
}

impl Guard {
    /// The release `channel`'s second-generation feed freezes at.
    pub fn of(&self, channel: Channel) -> &Version {
        match channel {
            Channel::Alpha => &self.alpha,
            Channel::Stable => &self.stable,
        }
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

/// The version `channel`'s entry of the guard names: a release that belongs to the channel (an
/// alpha's bridge is an alpha, a stable's a plain version) and comes after `after`.
fn entry_of(guard: &Value, channel: Channel, after: &Version) -> Result<Version, Failure> {
    let name = channel.name();
    let version = guard
        .get(name)
        .and_then(|entry| entry.get("version"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Failure::new(format!(
                "app/feeds.json: guard.{name}.version names no release: each channel has a bridge"
            ))
        })?;
    let version = Version::parse(version)?;
    if version.is_prerelease() != (channel == Channel::Alpha) {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.{name}.version {version} does not belong to the {name} channel"
        )));
    }
    if version <= *after {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.{name}.version {version} does not come after {after}"
        )));
    }
    Ok(version)
}

/// The bridges `document` names: feeds named nowhere else, and for each channel a bridge after
/// the first one. The two are independent: Stable's may come before Alpha's in version order.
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
    let alpha = entry_of(guard, Channel::Alpha, bridge)?;
    let stable = entry_of(guard, Channel::Stable, bridge)?;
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

    /// The feeds no release moves any more, once the one they freeze at has gone out.
    pub fn pinned_feeds(&self) -> Vec<&str> {
        let mut pinned: Vec<&str> = self
            .bridge
            .legacy
            .iter()
            .map(|channel| self.legacy.of(*channel))
            .collect();
        if self.guard.is_some() {
            pinned.extend(Channel::ALL.into_iter().map(|c| self.feeds.of(c)));
        }
        pinned
    }

    /// The feed the apps that read the frozen `feed` are moved on to by the release it freezes at.
    pub fn successor_of(&self, feed: &str) -> Option<&str> {
        for channel in Channel::ALL {
            if self.bridge.legacy.contains(&channel) && self.legacy.of(channel) == feed {
                return Some(self.feeds.of(channel));
            }
            if let Some(guard) = &self.guard {
                if self.feeds.of(channel) == feed {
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
