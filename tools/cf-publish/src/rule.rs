//! The rule for offering a release: which new feeds it is offered on, and what must hold first.
//! Judged by the kind of release and its channel, never by the order a release was cut in: a
//! channel's bridge may be older or newer in version order than the other's (Stable's, 3.0.7, is
//! newer than Alpha's, 3.0.7-alpha.19), and a stable is cut before, after or between alphas.
//!
//! A release serves the channels it belongs to: an alpha serves Alpha, a stable serves Stable and
//! Alpha. For each channel `c` with bridge `B`:
//!
//! - a release at or below `B` declares a macOS minimum of the manifest's highest (13.5) at most;
//!   from `B` itself on, the document declares one and it reads (below `B` it may declare none:
//!   those documents were made before the check existed);
//! - a release above `B` is offered only when `c`'s old feeds are frozen: each names `B`, and is
//!   authentic. That is what the apps that read those feeds were handed last.
//!
//! The rule writes the new feeds of the release's channels and nothing else, forward only: a
//! feed that names an older release is written, one that names this release with these bytes is
//! kept, one that names a later authentic release is left. It never writes an old feed.

use serde_json::Value;

use crate::manifest::{at_most, numbers, Manifest};
use crate::version::{Channel, Version};

/// What offering a release means for one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelRule {
    pub channel: Channel,
    /// The release is at or below the channel's bridge: the apps that cannot check a minimum read
    /// the channel's old feeds up to here, so the minimum it declares has a ceiling.
    pub at_or_below_bridge: bool,
    /// The release is above the bridge: the channel's old feeds must already be frozen.
    pub needs_frozen: bool,
    /// The document must declare a minimum (from the channel's bridge on).
    pub must_declare: bool,
}

/// The rule for one release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub channels: Vec<ChannelRule>,
}

impl Offer {
    /// The rule for `version`, by the manifest's bridges.
    pub fn of(version: &Version, manifest: &Manifest) -> Self {
        let channels = version
            .channels()
            .iter()
            .map(|channel| {
                let bridge = &manifest.bridge(*channel).version;
                ChannelRule {
                    channel: *channel,
                    at_or_below_bridge: version <= bridge,
                    needs_frozen: version > bridge,
                    must_declare: version >= bridge,
                }
            })
            .collect();
        Self {
            version: version.clone(),
            channels,
        }
    }

    /// The channels the release is offered on.
    pub fn served(&self) -> Vec<Channel> {
        self.channels.iter().map(|rule| rule.channel).collect()
    }

    /// Whether the release is offered on `channel`.
    pub fn serves(&self, channel: Channel) -> bool {
        self.channels.iter().any(|rule| rule.channel == channel)
    }
}

/// What a declared macOS minimum (`declared`: the value of `consensflow.minimum_system.macos` in
/// the release's latest.json, none where the file declares none) is held to for the release the
/// rule is for: it is declared where the rule says so (`prepare-update` always writes it from the
/// bridge on, so a missing one is a build that went wrong), it reads, and it is none above the
/// highest minimum the apps without the check have been handed where the release is at or below a
/// bridge, since those apps cannot refuse it.
pub fn declared_problems(
    offer: &Offer,
    manifest: &Manifest,
    declared: Option<&Value>,
) -> Vec<String> {
    let version = &offer.version;
    let Some(declared) = declared else {
        if offer.channels.iter().any(|rule| rule.must_declare) {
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
    if !offer.channels.iter().any(|rule| rule.at_or_below_bridge) {
        return Vec::new();
    }
    let ceiling = &manifest.highest_minimum;
    if at_most(&wanted, &numbers(ceiling).unwrap_or_default()) {
        return Vec::new();
    }
    vec![format!(
        "{version} declares macOS {}, above {ceiling}, the highest minimum the apps without the check have been handed: those apps cannot refuse it, and would be left with an app that will not open",
        declared.as_str().unwrap_or_default(),
    )]
}

/// What a release's own latest.json (`latest`, bytes) declares of the macOS it needs, held to
/// [`declared_problems`].
pub fn minimum_problems(offer: &Offer, manifest: &Manifest, latest: &[u8]) -> Vec<String> {
    let document: Value = serde_json::from_slice(latest).unwrap_or_default();
    declared_problems(
        offer,
        manifest,
        document.pointer("/consensflow/minimum_system/macos"),
    )
}
