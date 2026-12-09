//! The rule for offering a release: which channels it serves, what it is held to by each
//! channel's bridge, and what it declares.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::manifest::Manifest;
use cf_publish::rule::{declared_problems, minimum_problems, Offer};
use cf_publish::testing::{rule_bridged, v, AFTER_GUARD, AFTER_STABLE_GUARD, GUARD, STABLE_GUARD};
use cf_publish::version::Channel;
use serde_json::json;

fn manifest() -> Manifest {
    rule_bridged(GUARD, STABLE_GUARD)
}

fn with_minimum(minimum: Option<&str>) -> Vec<u8> {
    let mut document = json!({"version": "x"});
    if let Some(minimum) = minimum {
        document["consensflow"] = json!({"minimum_system": {"macos": minimum}});
    }
    document.to_string().into_bytes()
}

#[test]
fn an_alpha_serves_alpha_and_a_stable_serves_both() {
    let manifest = manifest();
    assert_eq!(
        Offer::of(&v(AFTER_GUARD), &manifest).served(),
        [Channel::Alpha]
    );
    let mut stable = Offer::of(&v(AFTER_STABLE_GUARD), &manifest).served();
    stable.sort();
    assert_eq!(stable, [Channel::Alpha, Channel::Stable]);
}

#[test]
fn a_release_at_or_below_a_bridge_needs_nothing_frozen_and_a_release_above_it_does() {
    let manifest = manifest();
    let at = Offer::of(&v(GUARD), &manifest);
    assert!(at
        .channels
        .iter()
        .all(|rule| !rule.needs_frozen && rule.at_or_below_bridge));
    let above = Offer::of(&v(AFTER_GUARD), &manifest);
    assert!(above
        .channels
        .iter()
        .all(|rule| rule.needs_frozen && !rule.at_or_below_bridge));
    // Stable's bridge is below Alpha's in version order: it serves Alpha too, at or below that bridge.
    let stable_bridge = Offer::of(&v(STABLE_GUARD), &manifest);
    assert!(stable_bridge.channels.iter().all(|rule| !rule.needs_frozen));
    // A stable above both bridges needs both channels' old feeds frozen.
    let later = Offer::of(&v(AFTER_STABLE_GUARD), &manifest);
    assert_eq!(
        later
            .channels
            .iter()
            .filter(|rule| rule.needs_frozen)
            .count(),
        2
    );
}

#[test]
fn at_or_below_a_bridge_a_release_declares_13_5_at_most_and_above_it_any_minimum_that_reads() {
    let manifest = manifest();
    let at = Offer::of(&v(GUARD), &manifest);
    assert!(minimum_problems(&at, &manifest, &with_minimum(Some("13.5"))).is_empty());
    assert!(minimum_problems(&at, &manifest, &with_minimum(Some("13"))).is_empty());
    assert_eq!(
        minimum_problems(&at, &manifest, &with_minimum(Some("14.0"))).len(),
        1
    );
    let above = Offer::of(&v(AFTER_GUARD), &manifest);
    assert!(minimum_problems(&above, &manifest, &with_minimum(Some("15.4"))).is_empty());
}

#[test]
fn from_the_bridge_on_a_document_declares_a_minimum_that_reads_and_below_it_may_not() {
    let manifest = manifest();
    let bridge = Offer::of(&v(GUARD), &manifest);
    assert_eq!(
        minimum_problems(&bridge, &manifest, &with_minimum(None)).len(),
        1
    );
    let above = Offer::of(&v(AFTER_GUARD), &manifest);
    assert_eq!(
        minimum_problems(&above, &manifest, &with_minimum(None)).len(),
        1
    );
    assert_eq!(
        declared_problems(&above, &manifest, Some(&json!("15.x"))).len(),
        1,
        "a minimum that does not read is refused"
    );
    let below = Offer::of(&v("3.0.2-alpha.1"), &manifest);
    assert!(minimum_problems(&below, &manifest, &with_minimum(None)).is_empty());
    // A stable bridge also serves Alpha, below Alpha's bridge: it may not declare above 13.5 either.
    let stable_bridge = Offer::of(&v(STABLE_GUARD), &manifest);
    assert_eq!(
        minimum_problems(&stable_bridge, &manifest, &with_minimum(Some("15.4"))).len(),
        1
    );
}

#[test]
fn the_real_manifest_says_what_the_design_says() {
    let manifest = Manifest::embedded().expect("app/feeds.json");
    assert_eq!(manifest.branch, "feeds");
    assert_eq!(manifest.path(Channel::Alpha), "alpha/latest.json");
    assert_eq!(manifest.path(Channel::Stable), "stable/latest.json");
    assert_eq!(
        manifest.bridge(Channel::Alpha).version.as_str(),
        "3.0.7-alpha.19"
    );
    // Stable's bridge is 3.0.7 (2026-12-09): no 3.0.6 is cut, and 3.0.7's tree signs its sums.
    assert_eq!(manifest.bridge(Channel::Stable).version.as_str(), "3.0.7");
    assert!(manifest.bridge(Channel::Stable).signed_sums);
    assert!(manifest.bridge(Channel::Alpha).signed_sums);
    assert_eq!(manifest.never, ["update-stable"]);
    assert_eq!(manifest.highest_minimum, "13.5");
    let pins: Vec<(String, String)> = manifest
        .old
        .iter()
        .map(|feed| (feed.name.clone(), manifest.pin_of(feed).to_string()))
        .collect();
    assert!(pins.contains(&("update-alpha".to_string(), "3.0.0-alpha.81".to_string())));
    assert!(pins.contains(&("feed-alpha".to_string(), "3.0.7-alpha.19".to_string())));
    assert!(pins.contains(&("feed-stable".to_string(), "3.0.7".to_string())));
}

/// The real manifest's Stable bridge is 3.0.7 itself: the first stable the new updater is in, and
/// the one 3.0.5's apps take from `feed-stable`, which they read and which cannot check a minimum.
/// It serves Stable at its bridge and Alpha above Alpha's (alpha.19), whose old feeds are frozen.
#[test]
fn the_real_stable_bridge_is_3_0_7_and_it_is_ruled_by_both_bridges() {
    let manifest = Manifest::embedded().expect("app/feeds.json");
    let offer = Offer::of(&v("3.0.7"), &manifest);
    assert_eq!(offer.served(), [Channel::Alpha, Channel::Stable]);
    let rule = |channel| {
        offer
            .channels
            .iter()
            .find(|rule| rule.channel == channel)
            .expect("a rule of each channel")
    };
    let stable = rule(Channel::Stable);
    assert_eq!(stable.channel, Channel::Stable);
    assert!(stable.at_or_below_bridge, "3.0.7 is Stable's bridge");
    assert!(!stable.needs_frozen, "feed-stable still serves the bridge");
    assert!(stable.must_declare, "the bridge declares a minimum");
    let alpha = rule(Channel::Alpha);
    assert!(!alpha.at_or_below_bridge, "3.0.7 is above alpha.19");
    assert!(alpha.needs_frozen, "feed-alpha is frozen at alpha.19 first");
    assert!(alpha.must_declare);
    assert_eq!(
        minimum_problems(&offer, &manifest, &with_minimum(None)).len(),
        1,
        "3.0.7 declares its minimum"
    );
    assert!(minimum_problems(&offer, &manifest, &with_minimum(Some("13.5"))).is_empty());
    assert_eq!(
        minimum_problems(&offer, &manifest, &with_minimum(Some("26.0"))).len(),
        1,
        "3.0.5's apps cannot refuse a minimum: the bridge stays at 13.5"
    );
    // The stable after the bridge is offered only once feed-stable is frozen at 3.0.7.
    let after = Offer::of(&v("3.0.8"), &manifest);
    assert!(after.channels.iter().all(|rule| rule.needs_frozen));
    assert!(after.channels.iter().all(|rule| !rule.at_or_below_bridge));
    // The alphas of 3.0.7 are above Alpha's bridge and below Stable's: an alpha serves Alpha alone.
    let alpha_29 = Offer::of(&v("3.0.7-alpha.29"), &manifest);
    assert_eq!(alpha_29.served(), [Channel::Alpha]);
    assert!(alpha_29.channels[0].needs_frozen);
}

/// The real manifest's Alpha bridge is the first release the new updater is in: alpha.18 was cut
/// on the old publisher as alpha.17 was, so it is below the bridge, and alpha.20 is the first
/// release above it.
#[test]
fn the_real_alpha_bridge_is_alpha_19_and_the_releases_around_it_are_ruled_by_it() {
    let manifest = Manifest::embedded().expect("app/feeds.json");
    let rule_of = |version: &str| {
        let offer = Offer::of(&v(version), &manifest);
        assert_eq!(offer.served(), [Channel::Alpha], "{version}");
        offer.channels[0].clone()
    };
    for below in ["3.0.7-alpha.17", "3.0.7-alpha.18"] {
        let rule = rule_of(below);
        assert!(rule.at_or_below_bridge, "{below} is below the bridge");
        assert!(!rule.needs_frozen, "{below}: the old feeds still serve it");
        assert!(!rule.must_declare, "{below}: it declares no minimum");
        let offer = Offer::of(&v(below), &manifest);
        assert!(
            minimum_problems(&offer, &manifest, &with_minimum(None)).is_empty(),
            "{below}"
        );
    }
    let bridge = rule_of("3.0.7-alpha.19");
    assert!(bridge.at_or_below_bridge, "the bridge is at the bridge");
    assert!(!bridge.needs_frozen, "the old feeds still serve the bridge");
    assert!(bridge.must_declare, "the bridge declares a minimum");
    let offer = Offer::of(&v("3.0.7-alpha.19"), &manifest);
    assert_eq!(
        minimum_problems(&offer, &manifest, &with_minimum(None)).len(),
        1
    );
    assert!(minimum_problems(&offer, &manifest, &with_minimum(Some("13.5"))).is_empty());
    assert_eq!(
        minimum_problems(&offer, &manifest, &with_minimum(Some("26.0"))).len(),
        1,
        "the bridge stays at 13.5"
    );
    let above = rule_of("3.0.7-alpha.20");
    assert!(!above.at_or_below_bridge, "alpha.20 is above the bridge");
    assert!(
        above.needs_frozen,
        "the old Alpha feed must be frozen first"
    );
    assert!(above.must_declare, "alpha.20 declares a minimum");
    let offer = Offer::of(&v("3.0.7-alpha.20"), &manifest);
    assert!(minimum_problems(&offer, &manifest, &with_minimum(Some("26.0"))).is_empty());
}
