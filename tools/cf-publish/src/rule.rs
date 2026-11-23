//! The rule: which feeds a release moves, and what it must be refused for.
//!
//! The bridge moves the new feed of each of its channels and the old feed of
//! each channel in use, once. A later release moves the new feeds only. A
//! release before the bridge is refused: it would read feeds no installed app
//! reads, and name a bridge that is not the first. That the bridge reached the
//! old apps is not implied by the manifest naming it: `checks` reads it, from
//! the feeds, every time it matters.

use std::cmp::Ordering;

use crate::failure::Failure;
use crate::manifest::{numbers, Manifest};
use crate::version::Channel;
use crate::version::Version;

/// What a release is to the bridge the manifest names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The bridge itself.
    Bridge,
    /// The guard: the first release that checks a system's minimum.
    Guard,
    /// A release after it.
    Later,
}

impl Role {
    /// How the plan says it.
    pub fn describe(self) -> &'static str {
        match self {
            Role::Bridge => "the bridge",
            Role::Guard => "the guard",
            Role::Later => "a later release",
        }
    }
}

/// What `version` is to the bridge `manifest` names. A release before it is refused.
pub fn role_of(version: &Version, manifest: &Manifest) -> Result<Role, Failure> {
    if let Some(guard) = &manifest.guard {
        if *version < guard.alpha {
            return Err(Failure::new(format!(
                "{version} comes before the guard {} that app/feeds.json names, and it would read feeds that the apps before the guard are pinned away from or that no app reads: set guard.alpha.version to the first release made from this tree",
                guard.alpha
            )));
        }
        if let Some(stable) = &guard.stable {
            if version
                .channels()
                .contains(&crate::version::Channel::Stable)
                && version < stable
            {
                return Err(Failure::new(format!(
                    "{version} comes before Stable's guard {stable} that app/feeds.json names: no stable release is made before it"
                )));
            }
        }
        let is_a_guard = version
            .channels()
            .iter()
            .any(|channel| guard.of(*channel) == Some(version));
        return Ok(if is_a_guard { Role::Guard } else { Role::Later });
    }
    let bridge = &manifest.bridge.version;
    let order = version.cmp(bridge);
    if order == Ordering::Less {
        return Err(Failure::new(format!(
            "{version} comes before the bridge {bridge} that app/feeds.json names, and it would read feeds that no installed app does: set bridge.version to the first release made from this tree"
        )));
    }
    Ok(if order == Ordering::Equal {
        Role::Bridge
    } else {
        Role::Later
    })
}

/// The feeds a release moves: the new feed of each of its channels, and for the
/// bridge the old ones in use too.
pub fn feeds_moved(version: &Version, manifest: &Manifest) -> Result<Vec<String>, Failure> {
    if let Some(guard) = &manifest.guard {
        role_of(version, manifest)?;
        // The third generation's feeds first, then the old feed of each channel that has no guard
        // yet, which still moves with the release as it was, and of each channel whose guard this
        // is, which the release pins.
        let mut feeds: Vec<String> = version
            .channels()
            .iter()
            .map(|channel| guard.feeds.of(*channel).to_string())
            .collect();
        for channel in version.channels() {
            if guard.of(*channel).is_none_or(|pinned| pinned == version) {
                feeds.push(manifest.feeds.of(*channel).to_string());
            }
        }
        return Ok(feeds);
    }
    let mut feeds: Vec<String> = version
        .channels()
        .iter()
        .map(|channel| manifest.feeds.of(*channel).to_string())
        .collect();
    if role_of(version, manifest)? == Role::Later {
        return Ok(feeds);
    }
    feeds.extend(
        manifest
            .bridge
            .legacy
            .iter()
            .map(|channel| manifest.legacy.of(*channel).to_string()),
    );
    Ok(feeds)
}

/// The feeds a release moves, or why it may not: it comes before the bridge, or
/// it is the bridge and its archive (`missing`, see
/// [`missing_for_old_apps`](crate::assets::missing_for_old_apps)) lacks what the
/// old apps would refuse it for.
pub fn plan_feeds(
    version: &Version,
    missing: &[String],
    manifest: &Manifest,
) -> Result<Vec<String>, Failure> {
    let feeds = feeds_moved(version, manifest)?;
    if role_of(version, manifest)? == Role::Bridge && !missing.is_empty() {
        return Err(Failure::new(format!(
            "the bridge must keep the layout the apps before it check for: its archive lacks {}",
            missing.join(", ")
        )));
    }
    Ok(feeds)
}

/// What the release's own latest.json (`latest`, bytes) declares of the macOS it needs, held to
/// the rule: from the guard on a release declares one (`prepare-update` always writes it, so a
/// missing one is a build that went wrong), and none is above the highest minimum the apps
/// without the check have been handed where a feed those apps read is among the feeds the release
/// moves (the feed pinned to a guard, the feed of a channel with no guard yet, an `update-*` feed):
/// those apps cannot refuse it, and would be left with an app that will not open. None where the
/// manifest names no guard.
pub fn minimum_problems(version: &Version, manifest: &Manifest, latest: &[u8]) -> Vec<String> {
    let Some(guard) = &manifest.guard else {
        return Vec::new();
    };
    let Ok(moved) = feeds_moved(version, manifest) else {
        return Vec::new();
    };
    let unchecked: Vec<&str> = moved
        .iter()
        .map(String::as_str)
        .filter(|feed| {
            *feed != guard.feeds.of(Channel::Alpha) && *feed != guard.feeds.of(Channel::Stable)
        })
        .collect();
    let document: serde_json::Value = serde_json::from_slice(latest).unwrap_or_default();
    let declared = document.pointer("/consensflow/minimum_system/macos");
    let Some(declared) = declared else {
        return vec![format!(
            "{version}'s latest.json declares no macOS minimum, and every release from the guard on does: the build went wrong"
        )];
    };
    let Some(wanted) = declared.as_str().and_then(numbers) else {
        return vec![format!(
            "{version}'s latest.json declares a macOS minimum that cannot be read ({declared})"
        )];
    };
    let highest = numbers(&guard.highest_minimum).unwrap_or_default();
    let pad = |v: &[u64]| {
        (0..3)
            .map(|i| v.get(i).copied().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    if unchecked.is_empty() || pad(&wanted) <= pad(&highest) {
        return Vec::new();
    }
    vec![format!(
        "{version} declares macOS {}, above {}, the highest minimum the apps that read {} have been handed: those apps cannot refuse it, and would be left with an app that will not open",
        declared.as_str().unwrap_or_default(),
        guard.highest_minimum,
        unchecked.join(", ")
    )]
}
