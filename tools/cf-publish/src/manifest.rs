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

/// The guard: the first release that checks a system's minimum before it
/// downloads an update, and that reads a third generation of feeds. The apps
/// before it read [`Manifest::feeds`]; those feeds are pinned to the guard for
/// the channels in `pinned`, so that every app that reads them is offered the
/// guard first, whatever its system, and the guard refuses what the system
/// cannot run. A channel not in `pinned` has its old feed moved along with the
/// release, as it was, until it is decided which release bridges it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    pub version: Version,
    /// The feeds the guard and every release after it read.
    pub feeds: Feeds,
    /// The channels whose second-generation feed is pinned to the guard.
    pub pinned: Vec<Channel>,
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

/// The guard `document` names: a release after the bridge, feeds named nowhere
/// else, and among the channels it belongs to, the ones whose feed it pins.
fn guard_of(
    guard: &Value,
    bridge: &Version,
    feeds: &Feeds,
    legacy: &Feeds,
) -> Result<Guard, Failure> {
    let version = guard
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::new("app/feeds.json: guard.version names no release"))?;
    let version = Version::parse(version)?;
    if version <= *bridge {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.version {version} does not come after the bridge {bridge}"
        )));
    }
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
    let belongs = version.channels();
    let pinned: Option<Vec<Channel>> = guard
        .get("pinned")
        .and_then(Value::as_array)
        .filter(|listed| !listed.is_empty())
        .and_then(|listed| {
            listed
                .iter()
                .map(|name| name.as_str().and_then(Channel::from_name))
                .collect()
        })
        .filter(|channels: &Vec<Channel>| channels.iter().all(|c| belongs.contains(c)));
    let Some(pinned) = pinned else {
        return Err(Failure::new(format!(
            "app/feeds.json: guard.pinned names the channels that {version} belongs to and pins"
        )));
    };
    Ok(Guard {
        version,
        feeds: named,
        pinned,
    })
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
            pinned.extend(guard.pinned.iter().map(|channel| self.feeds.of(*channel)));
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
                if guard.pinned.contains(&channel) && self.feeds.of(channel) == feed {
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
            Some(guard) => Some(guard_of(guard, &version, &feeds, &legacy)?),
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
