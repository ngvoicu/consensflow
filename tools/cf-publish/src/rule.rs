//! The rule: which feeds a release moves, what must already hold before it does, and what it
//! must be refused for. Everything is judged by the kind of release and its channel, never by
//! version order alone: Stable's bridge (a maintenance release, 3.0.6) comes before Alpha's
//! (3.0.7-alpha.16) in version order and is cut before it, after it, or between two alphas.
//!
//! A feed is *frozen* at a release: the last one it is ever moved to, the bridge of the apps that
//! read it. `update-alpha` is frozen at the first bridge and is never written by a release made
//! from this tree. `feed-alpha` and `feed-stable` are each frozen at their channel's bridge
//! (`guard.alpha`, `guard.stable`). A release after a channel's bridge moves the third
//! generation's feed of its channel only (`feed2-alpha`, `feed2-stable`), and is held to what the
//! bridge's own bytes say the frozen feed serves ([`Pin`]).
//!
//! | release | moves | needs |
//! |---|---|---|
//! | an alpha up to Alpha's bridge | `feed2-alpha`, `feed-alpha` | `update-alpha` serves the first bridge |
//! | an alpha after it | `feed2-alpha` | `feed-alpha` serves Alpha's bridge |
//! | Stable's bridge and the stables before it | `feed2-stable`, `feed-stable` | nothing |
//! | a stable after it | `feed2-stable`, `feed2-alpha` | `feed-stable` serves Stable's bridge, `feed-alpha` Alpha's |
//!
//! A manifest with no guard (the rule before the checking apps) moves `feed-alpha` and
//! `feed-stable` with every release and `update-alpha` with the first bridge only.

use crate::failure::Failure;
use crate::manifest::{numbers, Manifest};
use crate::version::Channel;
use crate::version::Version;

/// What a release is to the bridges the manifest names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The first bridge, which moves the feeds the apps before it read (a manifest with no guard).
    Bridge,
    /// A release that moves a frozen feed: Alpha's or Stable's bridge, or one before it.
    Guard,
    /// A release after the bridges of its channel.
    Later,
}

impl Role {
    /// How the plan says it.
    pub fn describe(self) -> &'static str {
        match self {
            Role::Bridge => "the bridge",
            Role::Guard => "a bridge to the apps that check a system's minimum",
            Role::Later => "a later release",
        }
    }
}

/// A feed a release moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub feed: String,
    /// The release the feed is frozen at, where it is: nothing after it is ever written there.
    pub frozen_at: Option<Version>,
}

/// A feed that must serve a bridge's own latest.json before a release may move anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub feed: String,
    pub version: Version,
    /// How the problems name the bridge.
    pub what: &'static str,
}

/// What a release moves and needs, by the rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    pub role: Role,
    /// The feeds it moves, the feeds read by the newest apps first.
    pub moves: Vec<Move>,
    /// What must already hold.
    pub pins: Vec<Pin>,
    /// The highest macOS minimum it may declare, where a feed the apps without the check read is
    /// among the feeds it moves.
    pub ceiling: Option<String>,
    /// Whether its latest.json must declare a minimum.
    pub declares: bool,
}

impl Rules {
    /// The names of the feeds it moves.
    pub fn feeds(&self) -> Vec<String> {
        self.moves.iter().map(|moved| moved.feed.clone()).collect()
    }

    /// The feeds it moves that are not frozen: the ones no run moves backward and that serve it.
    pub fn open(&self) -> Vec<&Move> {
        self.moves
            .iter()
            .filter(|moved| moved.frozen_at.is_none())
            .collect()
    }
}

/// What a release moves and needs, or why it may not be made.
pub fn rules_for(version: &Version, manifest: &Manifest) -> Result<Rules, Failure> {
    let bridge = &manifest.bridge.version;
    if version < bridge {
        return Err(Failure::new(format!(
            "{version} comes before the bridge {bridge} that app/feeds.json names, and it would read feeds that no installed app does: set bridge.version to the first release made from this tree"
        )));
    }
    let Some(guard) = &manifest.guard else {
        return Ok(unguarded(version, manifest));
    };
    if version == bridge {
        return Err(Failure::new(format!(
            "{version} is the first bridge, whose feed {} is never written by a release made from this tree",
            manifest.legacy.of(Channel::Alpha)
        )));
    }
    let (feeds, old) = (&guard.feeds, &manifest.feeds);
    let own = |channel: Channel| Move {
        feed: feeds.of(channel).to_string(),
        frozen_at: None,
    };
    let frozen = |channel: Channel| Move {
        feed: old.of(channel).to_string(),
        frozen_at: Some(guard.of(channel).clone()),
    };
    let pin = |channel: Channel, what: &'static str| Pin {
        feed: old.of(channel).to_string(),
        version: guard.of(channel).clone(),
        what,
    };
    let channel = if version.is_prerelease() {
        Channel::Alpha
    } else {
        Channel::Stable
    };
    let up_to = version <= guard.of(channel);
    let (moves, pins) = match (channel, up_to) {
        (Channel::Alpha, true) => (
            vec![own(Channel::Alpha), frozen(Channel::Alpha)],
            vec![Pin {
                feed: manifest.legacy.of(Channel::Alpha).to_string(),
                version: bridge.clone(),
                what: "the bridge",
            }],
        ),
        (Channel::Alpha, false) => (
            vec![own(Channel::Alpha)],
            vec![pin(Channel::Alpha, "Alpha's bridge")],
        ),
        (Channel::Stable, true) => (vec![own(Channel::Stable), frozen(Channel::Stable)], vec![]),
        (Channel::Stable, false) => (
            vec![own(Channel::Stable), own(Channel::Alpha)],
            vec![
                pin(Channel::Stable, "Stable's bridge"),
                pin(Channel::Alpha, "Alpha's bridge"),
            ],
        ),
    };
    let declares = version >= guard.of(channel);
    Ok(Rules {
        role: if up_to { Role::Guard } else { Role::Later },
        ceiling: moves
            .iter()
            .any(|moved| moved.frozen_at.is_some())
            .then(|| guard.highest_minimum.clone()),
        moves,
        pins,
        declares,
    })
}

/// The rule of a manifest with no guard: `feed-alpha` (and `feed-stable` for a stable) with
/// every release, and `update-alpha` with the bridge, which freezes it.
fn unguarded(version: &Version, manifest: &Manifest) -> Rules {
    let bridge = &manifest.bridge.version;
    let mut moves: Vec<Move> = version
        .channels()
        .iter()
        .map(|channel| Move {
            feed: manifest.feeds.of(*channel).to_string(),
            frozen_at: None,
        })
        .collect();
    let first = version == bridge;
    if first {
        moves.extend(manifest.bridge.legacy.iter().map(|channel| Move {
            feed: manifest.legacy.of(*channel).to_string(),
            frozen_at: Some(bridge.clone()),
        }));
    }
    let pins = if first {
        Vec::new()
    } else {
        manifest
            .bridge
            .legacy
            .iter()
            .map(|channel| Pin {
                feed: manifest.legacy.of(*channel).to_string(),
                version: bridge.clone(),
                what: "the bridge",
            })
            .collect()
    };
    Rules {
        role: if first { Role::Bridge } else { Role::Later },
        moves,
        pins,
        ceiling: None,
        declares: false,
    }
}

/// What `version` is to the bridges `manifest` names.
pub fn role_of(version: &Version, manifest: &Manifest) -> Result<Role, Failure> {
    rules_for(version, manifest).map(|rules| rules.role)
}

/// The feeds a release moves, the newest apps' first.
pub fn feeds_moved(version: &Version, manifest: &Manifest) -> Result<Vec<String>, Failure> {
    rules_for(version, manifest).map(|rules| rules.feeds())
}

/// The rolling feed a release moves, which serves the newest release of its channel: what a
/// proposed version is compared with before it is tagged.
pub fn rolling_feed(version: &Version, manifest: &Manifest) -> Result<String, Failure> {
    let rules = rules_for(version, manifest)?;
    rules
        .open()
        .first()
        .map(|moved| moved.feed.clone())
        .ok_or_else(|| Failure::new(format!("{version} moves no rolling feed")))
}

/// The feeds a release moves, or why it may not: it comes before the first bridge, or it is the
/// first bridge and its archive (`missing`, see
/// [`missing_for_old_apps`](crate::assets::missing_for_old_apps)) lacks what the old apps would
/// refuse it for.
pub fn plan_feeds(
    version: &Version,
    missing: &[String],
    manifest: &Manifest,
) -> Result<Vec<String>, Failure> {
    let rules = rules_for(version, manifest)?;
    if rules.role == Role::Bridge && !missing.is_empty() {
        return Err(Failure::new(format!(
            "the bridge must keep the layout the apps before it check for: its archive lacks {}",
            missing.join(", ")
        )));
    }
    Ok(rules.feeds())
}

/// What a declared macOS minimum (`declared`: the text of `consensflow.minimum_system.macos`, or
/// none where the file declares none) is held to for `version`: it is declared where the rule says
/// so (`prepare-update` always writes it, so a missing one is a build that went wrong), it reads,
/// and it is none above the highest minimum the apps without the check have been handed where a
/// feed those apps read is among the feeds the release moves: those apps cannot refuse it, and
/// would be left with an app that will not open.
pub fn declared_problems(
    version: &Version,
    manifest: &Manifest,
    declared: Option<&serde_json::Value>,
) -> Vec<String> {
    let Ok(rules) = rules_for(version, manifest) else {
        return Vec::new();
    };
    let Some(declared) = declared else {
        if rules.declares {
            return vec![format!(
                "{version}'s latest.json declares no macOS minimum, and every release from its channel's bridge on does: the build went wrong"
            )];
        }
        return Vec::new();
    };
    let Some(wanted) = declared.as_str().and_then(numbers) else {
        return vec![format!(
            "{version}'s latest.json declares a macOS minimum that cannot be read ({declared})"
        )];
    };
    let Some(ceiling) = &rules.ceiling else {
        return Vec::new();
    };
    let highest = numbers(ceiling).unwrap_or_default();
    let pad = |v: &[u64]| {
        (0..3)
            .map(|i| v.get(i).copied().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    if pad(&wanted) <= pad(&highest) {
        return Vec::new();
    }
    let unchecked: Vec<String> = rules
        .moves
        .iter()
        .filter(|moved| moved.frozen_at.is_some())
        .map(|moved| moved.feed.clone())
        .collect();
    vec![format!(
        "{version} declares macOS {}, above {ceiling}, the highest minimum the apps that read {} have been handed: those apps cannot refuse it, and would be left with an app that will not open",
        declared.as_str().unwrap_or_default(),
        unchecked.join(", ")
    )]
}

/// What the release's own latest.json (`latest`, bytes) declares of the macOS it needs, held to
/// [`declared_problems`]. None where the manifest names no guard.
pub fn minimum_problems(version: &Version, manifest: &Manifest, latest: &[u8]) -> Vec<String> {
    if manifest.guard.is_none() {
        return Vec::new();
    }
    let document: serde_json::Value = serde_json::from_slice(latest).unwrap_or_default();
    declared_problems(
        version,
        manifest,
        document.pointer("/consensflow/minimum_system/macos"),
    )
}
