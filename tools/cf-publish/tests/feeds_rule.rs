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
        "3.0.7-alpha.18"
    );
    assert_eq!(manifest.bridge(Channel::Stable).version.as_str(), "3.0.6");
    assert!(!manifest.bridge(Channel::Stable).signed_sums);
    assert_eq!(manifest.never, ["update-stable"]);
    assert_eq!(manifest.highest_minimum, "13.5");
    let pins: Vec<(String, String)> = manifest
        .old
        .iter()
        .map(|feed| (feed.name.clone(), manifest.pin_of(feed).to_string()))
        .collect();
    assert!(pins.contains(&("update-alpha".to_string(), "3.0.0-alpha.81".to_string())));
    assert!(pins.contains(&("feed-alpha".to_string(), "3.0.7-alpha.18".to_string())));
    assert!(pins.contains(&("feed-stable".to_string(), "3.0.6".to_string())));
}
