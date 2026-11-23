//! The two bridges, case by case: the setup, what each kind of release moves and needs, and the
//! cases the reviews named, each on the publisher as it stands (T-2123's findings 5 to 11). The
//! sweep (`bridges_sweep.rs`) holds the rest to every fault.

// A failure in a test is the test's answer.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::manifest::Manifest;
use cf_publish::testing::bridges::{
    today, today_with, Bridges, Client, ALPHA_BEFORE, STABLE_BEFORE,
};
use cf_publish::testing::worlds::{changes, mentioning};
use cf_publish::testing::{
    latest_json, rule_bridged, with_archive_url, AFTER_GUARD, AFTER_STABLE_GUARD, GUARD,
    STABLE_GUARD,
};
use cf_publish::version::Channel;
use serde_json::json;

fn world() -> Bridges {
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.declares(AFTER_STABLE_GUARD, "15.4");
    world
}

/// The world after the setup.
fn set_up() -> Bridges {
    let world = world();
    world.setup().expect("the setup");
    world
}

/// What `world` has changed on GitHub since it had made `since` calls.
fn written(world: &Bridges, since: usize) -> Vec<Vec<String>> {
    changes(&world.github.calls()[since..])
}

/// How many calls `world` has made.
fn mark(world: &Bridges) -> usize {
    world.github.calls().len()
}

fn refused(result: Result<cf_publish::publish::Published, cf_publish::failure::Failure>) -> String {
    result.expect_err("refused").to_string()
}

mod the_setup {
    use super::*;

    #[test]
    fn makes_each_new_feed_serve_exactly_the_bytes_of_its_old_feed() {
        let world = world();
        let done = world.setup().expect("the setup");
        assert_eq!(
            done.iter()
                .map(|(feed, did)| format!("{feed} {did}"))
                .collect::<Vec<_>>(),
            ["feed2-alpha made", "feed2-stable made"]
        );
        assert_eq!(world.bytes("feed2-alpha"), world.bytes("feed-alpha"));
        assert_eq!(world.bytes("feed2-stable"), world.bytes("feed-stable"));
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(ALPHA_BEFORE));
        assert_eq!(world.served("feed2-stable").as_deref(), Some(STABLE_BEFORE));
    }

    #[test]
    fn run_again_with_the_same_bytes_changes_nothing() {
        let world = set_up();
        let before = world.github.calls().len();
        let done = world.setup().expect("the setup again");
        assert!(done.iter().all(|(_, did)| did.to_string() == "kept"));
        let calls = world.github.calls();
        assert_eq!(changes(&calls[before..]), Vec::<Vec<String>>::new());
    }

    #[test]
    fn refuses_a_new_feed_that_holds_other_bytes_and_writes_nothing() {
        let world = world();
        // feed2-stable holds a release that feed-stable does not serve: the other channel's feed is
        // not made either, for every read comes before any write.
        cf_publish::testing::worlds::feed(
            &world.github,
            "feed2-stable",
            latest_json(world.github.base(), "3.0.9", "other"),
        );
        let why = world.setup().expect_err("refused").to_string();
        assert!(
            why.contains("feed2-stable already holds other bytes"),
            "{why}"
        );
        assert!(!world.github.has("feed2-alpha"), "feed2-alpha was made");
        assert_eq!(world.served("feed2-stable").as_deref(), Some("3.0.9"));
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
    }

    #[test]
    fn refuses_where_an_old_feed_is_missing_or_cannot_be_read_and_writes_nothing() {
        // An old feed that reads as 404 for good is no empty feed to copy.
        let world = world();
        world
            .github
            .fail_api_read("feed-stable", "latest.json", "HTTP 404: Not Found");
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("feed-stable cannot be read"), "{why}");
        assert!(!world.github.has("feed2-alpha"));
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
        // And a 503.
        let world = self::world();
        world
            .github
            .fail_api_read("feed-alpha", "latest.json", "HTTP 503");
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("feed-alpha cannot be read"), "{why}");
        assert!(!world.github.has("feed2-stable"));
    }

    #[test]
    fn a_failed_check_after_the_writes_fails_the_setup_loudly() {
        let world = world();
        // The new feed is written, and then reads back as something else.
        world.github.serve(
            "/feed2-alpha/latest.json",
            latest_json(world.github.base(), "3.0.9", "other"),
        );
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("do not check"), "{why}");
    }
}

mod no_publish_makes_a_feed {
    use super::*;

    #[test]
    fn a_bridge_is_refused_before_anything_is_written_while_the_new_feeds_are_not_there() {
        let world = world();
        let why = refused(world.publish(GUARD));
        assert!(why.contains("feed2-alpha does not exist"), "{why}");
        assert!(why.contains("feeds setup"), "{why}");
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
        assert!(!world.github.has(&format!("v{GUARD}")));
        assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
    }

    #[test]
    fn the_stable_feed_is_not_seeded_by_the_alpha_bridge_and_the_setup_made_it_before() {
        let world = set_up();
        let start = mark(&world);
        world.publish(GUARD).expect("alpha's bridge");
        // feed2-stable is the setup's, as it was, and the alpha bridge did not touch it.
        assert_eq!(world.served("feed2-stable").as_deref(), Some(STABLE_BEFORE));
        let touched = mentioning(&world.github.calls()[start..], "feed2-stable");
        assert_eq!(
            changes(&touched),
            Vec::<Vec<String>>::new(),
            "the alpha bridge wrote feed2-stable"
        );
    }

    #[test]
    fn a_feed_that_reads_as_404_is_a_failure_and_never_an_empty_feed_to_fill() {
        let world = set_up();
        let start = mark(&world);
        world
            .github
            .fail_api_read("feed-alpha", "latest.json", "HTTP 404: Not Found");
        let why = refused(world.publish(GUARD));
        assert!(why.contains("feed-alpha cannot be read"), "{why}");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(ALPHA_BEFORE));
        assert!(
            !world.github.has(&format!("v{GUARD}")),
            "the release was made"
        );
    }

    #[test]
    fn a_503_on_a_feed_read_moves_nothing() {
        let world = set_up();
        world
            .github
            .fail_api_read("feed2-alpha", "latest.json", "HTTP 503");
        let why = refused(world.publish(GUARD));
        assert!(why.contains("feed2-alpha cannot be read"), "{why}");
        assert!(!world.github.has(&format!("v{GUARD}")));
        assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
    }
}

mod the_pin_is_marked_on_the_bytes_it_names {
    use super::*;

    #[test]
    fn a_frozen_feed_that_already_serves_past_its_bridge_refuses_the_bridge_and_nothing_is_marked()
    {
        // feed-alpha already serves the alpha after the bridge (T-2123, finding 5).
        let world = set_up();
        let start = mark(&world);
        world.github.put(
            "feed-alpha",
            "latest.json",
            latest_json(world.github.base(), AFTER_GUARD, "n"),
        );
        let why = refused(world.publish(GUARD));
        assert!(why.contains("feed-alpha serves"), "{why}");
        assert!(why.contains("frozen at"), "{why}");
        assert_eq!(world.github.title("feed-alpha"), "feed-alpha");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
        // And a repeat keeps the same refusal instead of certifying the wrong bytes.
        refused(world.publish(GUARD));
        assert_eq!(world.github.title("feed-alpha"), "feed-alpha");
    }

    #[test]
    fn the_bridge_marks_each_frozen_feed_after_every_feed_serves_what_was_planned() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        assert_eq!(
            world.github.title("feed-alpha"),
            "Alpha update feed, pinned"
        );
        assert!(world.github.notes("feed-alpha").contains(GUARD));
        assert_eq!(world.github.title("feed2-alpha"), "Alpha update feed");
    }

    #[test]
    fn a_title_edit_that_fails_leaves_the_right_bytes_and_a_rerun_finishes_it() {
        let world = set_up();
        world.github.fail(|args, _| {
            (args.get(1).map(String::as_str) == Some("edit")
                && args.iter().any(|arg| arg == "feed-alpha"))
            .then(|| "HTTP 503".to_string())
        });
        refused(world.publish(GUARD));
        world.github.clear_fail();
        assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
        assert_eq!(world.github.title("feed-alpha"), "feed-alpha");
        world.publish(GUARD).expect("run again");
        assert_eq!(
            world.github.title("feed-alpha"),
            "Alpha update feed, pinned"
        );
        assert_eq!(world.check(GUARD), Vec::<String>::new());
    }
}

mod a_pin_waits_for_its_bytes {
    use super::*;

    #[test]
    fn a_pin_is_not_titled_while_its_bytes_cannot_be_confirmed() {
        let world = set_up();
        // Once the old feed's swap is done, GitHub's API cannot be asked for any file.
        let mut swapped = false;
        world.github.fail(move |args, _| {
            if args.get(1).map(String::as_str) == Some("delete-asset")
                && args.iter().any(|arg| arg == "feed-alpha")
            {
                swapped = true;
            }
            (swapped && args.first().map(String::as_str) == Some("api"))
                .then(|| "HTTP 503".to_string())
        });
        refused(world.publish(GUARD));
        world.github.clear_fail();
        assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
        assert_eq!(world.github.title("feed-alpha"), "feed-alpha");
        world.publish(GUARD).expect("run again");
        assert_eq!(
            world.github.title("feed-alpha"),
            "Alpha update feed, pinned"
        );
    }
}

mod a_rerun_never_moves_a_feed_backward {
    use super::*;

    #[test]
    fn under_a_404_on_the_feed_the_rerun_fails_and_the_feed_keeps_the_newer_release() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.publish(AFTER_GUARD).expect("the alpha after it");
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(AFTER_GUARD));
        // T-2123's finding 7: the guarded publisher's own rerun, with feed2-alpha 404.
        world
            .github
            .fail_api_read("feed2-alpha", "latest.json", "HTTP 404: Not Found");
        let why = refused(world.publish(GUARD));
        assert!(why.contains("feed2-alpha cannot be read"), "{why}");
        world.github.clear_fail();
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(AFTER_GUARD));
    }

    #[test]
    fn without_the_404_the_rerun_leaves_the_newer_feed_and_the_frozen_one_as_they_are() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        let frozen = world.bytes("feed-alpha");
        world.publish(AFTER_GUARD).expect("the alpha after it");
        let done = world.publish(GUARD).expect("the bridge again");
        let done: Vec<String> = done
            .feeds
            .iter()
            .map(|(feed, did)| format!("{feed} {did}"))
            .collect();
        assert_eq!(
            done,
            [
                format!("feed2-alpha superseded by {AFTER_GUARD}"),
                "feed-alpha kept".to_string()
            ]
        );
        assert_eq!(world.bytes("feed-alpha"), frozen);
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(AFTER_GUARD));
    }

    #[test]
    fn a_feed_serving_this_release_with_other_bytes_refuses_the_run() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.github.put(
            "feed2-alpha",
            "latest.json",
            latest_json(world.github.base(), GUARD, "rebuilt: other notes"),
        );
        let why = refused(world.publish(GUARD));
        assert!(why.contains("other bytes"), "{why}");
    }
}

mod the_archive_url_is_checked_before_a_feed_moves {
    use super::*;

    #[test]
    fn a_latest_json_naming_another_archive_refuses_the_release_before_anything_is_written() {
        let world = set_up();
        let start = mark(&world);
        // The release's own latest.json names an archive the publisher did not build, and the
        // signed sums cover it all the same.
        let url = format!("{}/v{GUARD}/Other.app.tar.gz", world.github.base());
        world.tamper_latest(GUARD, |text| with_archive_url(&text, &url));
        let why = refused(world.publish(GUARD));
        assert!(why.contains("names"), "{why}");
        assert!(why.contains("for the Mac"), "{why}");
        assert!(!world.github.has(&format!("v{GUARD}")));
        assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(ALPHA_BEFORE));
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
    }
}

mod what_each_kind_of_release_moves_and_needs {
    use super::*;

    fn did(published: &cf_publish::publish::Published) -> Vec<String> {
        published
            .feeds
            .iter()
            .map(|(feed, done)| format!("{feed} {done}"))
            .collect()
    }

    #[test]
    fn alphas_bridge_moves_the_new_alpha_feed_and_freezes_the_old_one() {
        let world = set_up();
        let done = world.publish(GUARD).expect("alpha's bridge");
        assert_eq!(did(&done), ["feed2-alpha replaced", "feed-alpha replaced"]);
        assert_eq!(world.served("feed-stable").as_deref(), Some(STABLE_BEFORE));
        assert_eq!(
            world.served("update-alpha").as_deref(),
            Some("3.0.0-alpha.81")
        );
    }

    #[test]
    fn an_alpha_after_it_moves_the_new_alpha_feed_alone_and_needs_the_frozen_feed_at_the_bridge() {
        let world = set_up();
        let start = mark(&world);
        // Refused until feed-alpha serves Alpha's bridge byte for byte.
        let why = refused(world.publish(AFTER_GUARD));
        assert!(why.contains("Alpha's bridge"), "{why}");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
        world.publish(GUARD).expect("alpha's bridge");
        let calls = world.github.calls().len();
        let done = world.publish(AFTER_GUARD).expect("the alpha after it");
        assert_eq!(did(&done), ["feed2-alpha replaced"]);
        assert!(
            changes(&mentioning(&world.github.calls()[calls..], "feed-alpha")).is_empty(),
            "a later alpha touched the frozen feed"
        );
    }

    #[test]
    fn stables_bridge_moves_the_new_stable_feed_and_freezes_the_old_one_and_no_alpha_feed() {
        let world = set_up();
        let alpha = (world.bytes("feed-alpha"), world.bytes("feed2-alpha"));
        let done = world.publish(STABLE_GUARD).expect("stable's bridge");
        assert_eq!(
            did(&done),
            ["feed2-stable replaced", "feed-stable replaced"]
        );
        assert_eq!(
            alpha,
            (world.bytes("feed-alpha"), world.bytes("feed2-alpha"))
        );
        assert_eq!(
            world.github.title("feed-stable"),
            "Stable update feed, pinned"
        );
    }

    #[test]
    fn a_stable_after_the_bridges_needs_both_frozen_feeds_at_their_bridges() {
        let world = set_up();
        let why = refused(world.publish(AFTER_STABLE_GUARD));
        assert!(why.contains("Stable's bridge"), "{why}");
        assert!(why.contains("Alpha's bridge"), "{why}");
        // Stable's bridge alone is not enough: Alpha's is out first, either way round.
        world.publish(STABLE_GUARD).expect("stable's bridge");
        let why = refused(world.publish(AFTER_STABLE_GUARD));
        assert!(why.contains("Alpha's bridge"), "{why}");
        assert!(!why.contains("Stable's bridge"), "{why}");
        world.publish(GUARD).expect("alpha's bridge");
        let done = world.publish(AFTER_STABLE_GUARD).expect("the stable after");
        assert_eq!(
            did(&done),
            ["feed2-stable replaced", "feed2-alpha replaced"]
        );
        assert_eq!(world.check(AFTER_STABLE_GUARD), Vec::<String>::new());
    }

    #[test]
    fn the_two_bridges_ship_in_either_order_though_stables_is_older_in_version_order() {
        for stable_first in [true, false] {
            let world = set_up();
            let order = if stable_first {
                [STABLE_GUARD, GUARD]
            } else {
                [GUARD, STABLE_GUARD]
            };
            for version in order {
                world.publish(version).expect("a bridge");
                assert_eq!(world.check(version), Vec::<String>::new());
            }
            assert_eq!(world.served("feed-stable").as_deref(), Some(STABLE_GUARD));
            assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
        }
    }

    #[test]
    fn nothing_is_written_to_a_feed_frozen_at_its_bridge() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.publish(STABLE_GUARD).expect("stable's bridge");
        let calls = world.github.calls().len();
        world.publish(AFTER_GUARD).expect("alpha after");
        world.publish(AFTER_STABLE_GUARD).expect("stable after");
        let later = &world.github.calls()[calls..];
        for frozen in ["feed-alpha", "feed-stable", "update-alpha", "update-stable"] {
            assert_eq!(
                changes(&mentioning(later, frozen)),
                Vec::<Vec<String>>::new(),
                "{frozen} was written"
            );
        }
    }

    #[test]
    fn a_release_before_the_first_bridge_and_the_first_bridge_itself_are_refused() {
        let world = set_up();
        let start = mark(&world);
        let why = refused(world.publish("3.0.0-alpha.80"));
        assert!(why.contains("comes before the bridge"), "{why}");
        let why = refused(world.publish("3.0.0-alpha.81"));
        assert!(why.contains("never written"), "{why}");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
    }
}

mod the_minimum_a_feed_may_carry {
    use super::*;

    #[test]
    fn a_bridge_that_declares_15_4_is_refused_and_moves_nothing() {
        for (bridge, feeds) in [
            (GUARD, ["feed-alpha", "feed2-alpha"]),
            (STABLE_GUARD, ["feed-stable", "feed2-stable"]),
        ] {
            let world = set_up();
            let start = mark(&world);
            world.declares(bridge, "15.4");
            let why = refused(world.publish(bridge));
            assert!(why.contains("declares macOS 15.4, above 13.5"), "{why}");
            assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
            assert!(!world.github.has(&format!("v{bridge}")));
            for feed in feeds {
                assert!(world.served(feed).is_some());
            }
        }
    }

    #[test]
    fn a_release_after_a_bridge_may_declare_15_4() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.publish(AFTER_GUARD).expect("15.4 after the bridge");
        world.publish(STABLE_GUARD).expect("stable's bridge");
        world.publish(AFTER_STABLE_GUARD).expect("a stable at 15.4");
        for frozen in ["update-alpha", "feed-alpha", "feed-stable"] {
            assert!(
                world
                    .declared_by(frozen)
                    .is_none_or(|minimum| minimum == "13.5"),
                "{frozen}"
            );
        }
    }

    #[test]
    fn from_alphas_bridge_on_a_missing_or_unreadable_minimum_is_refused() {
        for version in [GUARD, STABLE_GUARD] {
            let world = set_up();
            let start = mark(&world);
            world.declares_nothing(version);
            let why = refused(world.publish(version));
            assert!(why.contains("declares no macOS minimum"), "{why}");
            assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
        }
        let world = set_up();
        world.declares(GUARD, "13.5.1.2");
        let why = refused(world.publish(GUARD));
        assert!(why.contains("cannot be read"), "{why}");
    }
}

mod the_manifest {
    use super::*;

    fn document(alpha: serde_json::Value, stable: serde_json::Value) -> serde_json::Value {
        json!({
            "feeds": { "alpha": "feed-alpha", "stable": "feed-stable" },
            "legacy": { "alpha": "update-alpha", "stable": "update-stable" },
            "bridge": { "version": "3.0.0-alpha.81", "legacy": ["alpha"] },
            "guard": {
                "feeds": { "alpha": "feed2-alpha", "stable": "feed2-stable" },
                "alpha": alpha,
                "stable": stable,
            },
            "highest_minimum_without_check": { "macos": "13.5" },
        })
    }

    #[test]
    fn each_channel_has_its_own_bridge_and_stables_may_be_older_than_alphas() {
        let manifest = Manifest::from_json(&document(
            json!({"version": "3.0.7-alpha.16"}),
            json!({"version": "3.0.6"}),
        ))
        .expect("accepted");
        let guard = manifest.guard.expect("a guard");
        assert!(guard.stable < guard.alpha);
    }

    #[test]
    fn a_channel_without_a_bridge_or_with_a_release_of_the_other_kind_is_refused() {
        for (alpha, stable) in [
            (json!({"version": "3.0.7-alpha.16"}), json!(null)),
            (json!(null), json!({"version": "3.0.6"})),
            (json!({"version": "3.0.7"}), json!({"version": "3.0.6"})),
            (
                json!({"version": "3.0.7-alpha.16"}),
                json!({"version": "3.0.6-alpha.1"}),
            ),
            (
                json!({"version": "3.0.0-alpha.80"}),
                json!({"version": "3.0.6"}),
            ),
        ] {
            assert!(Manifest::from_json(&document(alpha.clone(), stable.clone())).is_err());
        }
    }

    #[test]
    fn the_shipping_manifest_names_the_bridges_it_configures_and_the_rule_follows_them() {
        // Whatever the owner's choice of release, the shipping manifest's plan for each bridge is
        // read from it (T-2123, finding 9).
        let manifest = Manifest::embedded().expect("the shipping manifest");
        let guard = manifest.guard.as_ref().expect("a guard");
        let alpha = cf_publish::rule::feeds_moved(&guard.alpha, &manifest).unwrap();
        let stable = cf_publish::rule::feeds_moved(&guard.stable, &manifest).unwrap();
        assert_eq!(
            alpha,
            [
                guard.feeds.of(Channel::Alpha),
                manifest.feeds.of(Channel::Alpha)
            ]
        );
        assert_eq!(
            stable,
            [
                guard.feeds.of(Channel::Stable),
                manifest.feeds.of(Channel::Stable)
            ]
        );
        let after = cf_publish::testing::v("99.0.0");
        assert_eq!(
            cf_publish::rule::feeds_moved(&after, &manifest).unwrap(),
            [
                guard.feeds.of(Channel::Stable),
                guard.feeds.of(Channel::Alpha)
            ]
        );
    }

    #[test]
    fn a_world_under_another_pair_of_bridges_follows_them() {
        let world = today_with(rule_bridged("3.0.2-alpha.9", "3.0.1"));
        world.setup().expect("the setup");
        world
            .publish("3.0.2-alpha.9")
            .expect("a later alpha bridge");
        assert_eq!(world.served("feed-alpha").as_deref(), Some("3.0.2-alpha.9"));
    }
}

mod a_pre_bridge_app_on_the_new_alpha_feed {
    use super::*;

    #[test]
    fn a_stable_bridge_app_on_alpha_is_offered_the_alpha_the_setup_put_there_and_takes_it() {
        // T-2130's case: 3.0.6 on Alpha, before any alpha bridge: feed2-alpha serves alpha.15, the
        // bytes of feed-alpha at the setup. alpha.15 is newer than 3.0.6, has no minimum, runs on
        // any Mac the 3.0.6 does, and reads feed-alpha, which serves it: it stays there until the
        // alpha bridge goes out, which feed-alpha then serves.
        let world = set_up();
        world.publish(STABLE_GUARD).expect("stable's bridge");
        let client = Client {
            installed: STABLE_GUARD.to_string(),
            channel: Channel::Alpha,
            mac: "14.6",
        };
        let (taken, why) = world.walk(&client);
        assert_eq!(taken, [ALPHA_BEFORE]);
        assert_eq!(why, "current");
        world.publish(GUARD).expect("alpha's bridge");
        let (taken, _) = world.walk(&client);
        assert_eq!(taken, [GUARD]);
        // The owner's limit 34: after the alpha that needs 15.4, a Mac below it that took the
        // stable bridge and chose Alpha is offered nothing it can run.
        world.publish(AFTER_GUARD).expect("the alpha after it");
        let (taken, why) = world.walk(&client);
        assert!(taken.is_empty(), "{taken:?}");
        assert!(why.contains("refused"), "{why}");
    }
}

/// Round 2 (T-2135): what is decided is what GitHub's API holds for an asset, as its listing
/// identifies it; a public download is looked at last and decides nothing.
mod a_stale_download_decides_nothing {
    use super::*;
    use cf_publish::testing::Served;

    #[test]
    fn a_stale_public_read_of_a_feed_does_not_roll_it_back_or_pass_a_check_it_should_fail() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.publish(AFTER_GUARD).expect("the alpha after it");
        let stale = world.latest_of(ALPHA_BEFORE);
        // The first public read of feed2-alpha is an earlier release's bytes, served by a CDN.
        let mut served = 0;
        world
            .github
            .serve_with("/feed2-alpha/latest.json", move || {
                served += 1;
                (served == 1).then(|| Served::Body(stale.clone().into_bytes()))
            });
        let done = world.publish(GUARD).expect("the bridge again");
        assert_eq!(done.feeds[0].0, "feed2-alpha");
        assert_eq!(world.served("feed2-alpha").as_deref(), Some(AFTER_GUARD));
        assert_eq!(world.check(AFTER_GUARD), Vec::<String>::new());
    }

    #[test]
    fn a_feed_that_really_holds_a_later_release_is_not_titled_pinned_on_a_stale_read_of_the_bridge()
    {
        let world = set_up();
        world
            .github
            .put("feed-alpha", "latest.json", world.latest_of(AFTER_GUARD));
        // The public download says the bridge, as a CDN may; the API holds what is there.
        world
            .github
            .serve("/feed-alpha/latest.json", world.latest_of(GUARD));
        let why = refused(world.publish(GUARD));
        assert!(why.contains("frozen at"), "{why}");
        assert_eq!(world.github.title("feed-alpha"), "feed-alpha");
    }

    #[test]
    fn a_public_download_that_never_serves_what_github_holds_fails_the_run_after_the_work_is_done()
    {
        let world = set_up();
        world
            .github
            .serve("/feed2-alpha/latest.json", world.latest_of(ALPHA_BEFORE));
        let why = refused(world.publish(GUARD));
        assert!(why.contains("not downloaded as GitHub holds it"), "{why}");
        // The work is done and right: a rerun, once the download serves it, is green.
        world.github.unserve("/feed2-alpha/latest.json");
        world.publish(GUARD).expect("run again");
        assert_eq!(world.check(GUARD), Vec::<String>::new());
    }

    #[test]
    fn the_asset_replaced_is_the_one_the_plan_read() {
        let world = set_up();
        let handle = world.github.handle();
        let other = latest_json(
            world.github.base(),
            ALPHA_BEFORE,
            "replaced by another writer",
        );
        // Another writer replaces feed-alpha's latest.json after the plan read it, as the swap starts.
        world.github.fail(move |args, _| {
            if args.get(1).map(String::as_str) == Some("upload")
                && args.iter().any(|arg| arg == "latest.next.json")
                && args.iter().any(|arg| arg == "feed-alpha")
            {
                handle.put("feed-alpha", "latest.json", &other);
            }
            None
        });
        let why = refused(world.publish(GUARD));
        assert!(why.contains("is not the asset the plan read"), "{why}");
        world.github.clear_fail();
        assert!(world
            .github
            .names("feed-alpha")
            .unwrap()
            .iter()
            .all(|name| name == "latest.json"));
    }
}

mod both_new_endpoints_are_there_before_and_after_a_bridge {
    use super::*;

    #[test]
    fn a_bridge_is_refused_with_the_opposite_endpoint_missing_and_nothing_is_written() {
        for (bridge, missing) in [(GUARD, "feed2-stable"), (STABLE_GUARD, "feed2-alpha")] {
            let world = set_up();
            world.github.remove(missing, "latest.json");
            let start = mark(&world);
            let why = refused(world.publish(bridge));
            assert!(why.contains(&format!("{missing} cannot be read")), "{why}");
            assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
            assert!(!world.github.has(&format!("v{bridge}")));
        }
    }

    #[test]
    fn the_green_check_fails_when_a_new_endpoint_is_gone_after_the_publish() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        assert_eq!(world.check(GUARD), Vec::<String>::new());
        world.github.remove("feed2-stable", "latest.json");
        let problems = world.check(GUARD);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("feed2-stable cannot be read")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_setup_cut_half_way_is_completed_by_running_it_again() {
        let world = world();
        world.github.fail(|args, _| {
            (args.get(1).map(String::as_str) == Some("upload")
                && args.iter().any(|arg| arg == "feed2-stable"))
            .then(|| "HTTP 502".to_string())
        });
        world.setup().expect_err("cut");
        world.github.clear_fail();
        // The new Alpha is made, the new Stable empty: a bridge is refused.
        assert!(world.bytes("feed2-alpha").is_some() && world.bytes("feed2-stable").is_none());
        refused(world.publish(GUARD));
        let done = world.setup().expect("the setup again");
        assert_eq!(
            done.iter()
                .map(|(_, did)| did.to_string())
                .collect::<Vec<_>>(),
            ["kept", "filled"]
        );
        assert_eq!(world.bytes("feed2-stable"), world.bytes("feed-stable"));
        world.publish(GUARD).expect("alpha's bridge");
    }

    #[test]
    fn a_lookup_that_finds_nothing_for_a_feed_that_is_there_makes_nothing() {
        let world = world();
        cf_publish::testing::worlds::feed(
            &world.github,
            "feed2-stable",
            latest_json(world.github.base(), "3.0.9", "other"),
        );
        // The listing says "not found" for it once; the other lookup finds it.
        world.github.fail(|args, _| {
            (args.get(1).map(String::as_str) == Some("view")
                && args.iter().any(|arg| arg == "feed2-stable"))
            .then(|| "release not found".to_string())
        });
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("not known whether it exists"), "{why}");
        assert!(!world.github.has("feed2-alpha"));
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_draft_destination_is_refused_for_no_app_sees_it() {
        let world = world();
        world.github.release(
            "feed2-stable",
            cf_publish::testing::Spec::new().draft().prerelease(),
        );
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("is a draft"), "{why}");
        assert!(!world.github.has("feed2-alpha"));
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
    }
}

mod check_before_filling_and_before_any_write {
    use super::*;

    #[test]
    fn a_partly_public_release_with_a_differing_asset_is_refused_before_anything_is_added() {
        let world = set_up();
        let tag = format!("v{GUARD}");
        world.github.release(
            &tag,
            cf_publish::testing::Spec::new()
                .prerelease()
                .assets([("latest.json", "{\"not\":\"the one built\"}")]),
        );
        let start = mark(&world);
        let why = refused(world.publish(GUARD));
        assert!(why.contains("latest.json is not the one built"), "{why}");
        assert_eq!(world.github.names(&tag).unwrap(), ["latest.json"]);
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
    }

    #[test]
    fn an_unused_legacy_feed_that_cannot_be_read_stops_the_run_before_any_feed_moves() {
        let world = set_up();
        let start = mark(&world);
        world.github.fail(|args, _| {
            args.iter()
                .any(|arg| arg == "update-stable")
                .then(|| "HTTP 503".to_string())
        });
        let why = refused(world.publish(GUARD));
        assert!(why.contains("update-stable"), "{why}");
        world.github.clear_fail();
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
        assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
    }
}

mod only_usable_metadata_moves_a_feed {
    use super::*;

    #[test]
    fn a_candidate_with_no_signature_for_the_platform_is_refused_and_nothing_moves() {
        let world = set_up();
        let start = mark(&world);
        world.tamper_latest(GUARD, |text| {
            text.replace(&format!(",\"signature\":\"signature of {GUARD}\\n\""), "")
        });
        let why = refused(world.publish(GUARD));
        assert!(why.contains("has no signature"), "{why}");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_signature_that_is_not_the_one_of_the_archive_built_is_refused() {
        let world = set_up();
        world.tamper_latest(GUARD, |text| {
            text.replace("signature of", "another signature of")
        });
        let why = refused(world.publish(GUARD));
        assert!(why.contains("not the one of the archive built"), "{why}");
    }

    #[test]
    fn a_later_release_on_a_feed_is_left_only_when_its_bytes_are_its_own_releases() {
        let world = set_up();
        world.publish(GUARD).expect("alpha's bridge");
        world.publish(AFTER_GUARD).expect("the alpha after it");
        // Rolling metadata replaced by a bare version property, which is not alpha.4's own bytes.
        world.github.put(
            "feed2-alpha",
            "latest.json",
            format!("{{\"version\":\"{AFTER_GUARD}\"}}"),
        );
        let start = mark(&world);
        let why = refused(world.publish(GUARD));
        assert!(why.contains("not the latest.json of"), "{why}");
        assert_eq!(written(&world, start), Vec::<Vec<String>>::new());
    }

    #[test]
    fn the_setup_refuses_to_copy_a_source_the_apps_cannot_use() {
        let world = world();
        world.github.put(
            "feed-alpha",
            "latest.json",
            format!("{{\"version\":\"{ALPHA_BEFORE}\"}}"),
        );
        let why = world.setup().expect_err("refused").to_string();
        assert!(why.contains("the apps cannot use"), "{why}");
        assert!(!world.github.has("feed2-alpha"));
        assert_eq!(changes(&world.github.calls()), Vec::<Vec<String>>::new());
    }
}

mod every_planned_feed_is_checked {
    use super::*;

    #[test]
    fn a_frozen_feed_a_bridge_ahead_is_checked_too_and_removing_it_fails_the_check() {
        // alpha.4 is the bridge: alpha.3 is moved to both Alpha feeds, the old one frozen later.
        let world = today_with(rule_bridged(AFTER_GUARD, STABLE_GUARD));
        world.declares(AFTER_GUARD, "15.4");
        world.setup().expect("the setup");
        world.publish(GUARD).expect("the alpha before the bridge");
        assert_eq!(world.check(GUARD), Vec::<String>::new());
        world.github.remove("feed-alpha", "latest.json");
        let problems = world.check(GUARD);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("feed-alpha")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_frozen_feed_past_its_bridge_fails_the_check() {
        let world = today_with(rule_bridged(AFTER_GUARD, STABLE_GUARD));
        world.setup().expect("the setup");
        world.publish(GUARD).expect("the alpha before the bridge");
        world.github.put(
            "feed-alpha",
            "latest.json",
            world.latest_of("3.0.2-alpha.9"),
        );
        let problems = world.check(GUARD);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("feed-alpha")),
            "{problems:?}"
        );
    }
}
