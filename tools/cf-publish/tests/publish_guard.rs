//! The guard: the first release that checks a system's minimum before it downloads an update.
//! It is published to the feed the apps after it read and to the feed the apps before it read,
//! which it pins; every later release is published to the new feed only, and refused until the old
//! feed serves the guard. So an app that reads the old feed reaches the guard before anything
//! else, whatever its system.

// A failure in a test is the test's answer, in its helpers too.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use cf_publish::checks::{check_feeds, check_prerequisites};
use cf_publish::failure::Failure;
use cf_publish::publish::{publish_release, Means, Publication, Published};
use cf_publish::rule::{feeds_moved, plan_feeds, role_of, Role};
use cf_publish::testing::worlds::{crossed, feed};
use cf_publish::testing::{
    built_files, folder_of, latest_json, published_assets, quick, rule_guarded, v, Files, Github,
    Spec, TempDir, AFTER_GUARD, BRIDGE, GUARD, LATER, NEWER, OLD_LAYOUT,
};

const LATEST: &str = "latest.json";

/// GitHub as it is before the guard: the bridge crossed (update-alpha serves it), and feed-alpha
/// serving a release between the bridge and the guard.
struct World {
    github: Github,
    built: RefCell<BTreeMap<String, (Files, TempDir)>>,
}

fn world() -> World {
    let crossed = crossed();
    feed(
        &crossed.github,
        "feed-alpha",
        latest_json(crossed.github.base(), LATER, "notes"),
    );
    World {
        github: crossed.github,
        built: RefCell::default(),
    }
}

impl World {
    fn folder(&self, version: &str) -> std::path::PathBuf {
        let mut built = self.built.borrow_mut();
        let (_, dir) = built.entry(version.to_string()).or_insert_with(|| {
            let files = built_files(self.github.base(), version);
            let dir = folder_of(&files);
            (files, dir)
        });
        dir.path().to_path_buf()
    }

    fn latest(&self, version: &str) -> String {
        self.folder(version);
        self.built.borrow()[version].0.text(LATEST)
    }

    fn publish(&self, version: &str) -> Result<Published, Failure> {
        let dir = self.folder(version);
        let manifest = rule_guarded();
        let tag = format!("v{version}");
        let publication = Publication {
            dir: &dir,
            tag: &tag,
            base: self.github.base(),
            repo: self.github.repo(),
            manifest: &manifest,
            patience: quick(),
            key: cf_publish::testing::signing::test_key(),
        };
        let members = |_: &Path| Ok(OLD_LAYOUT.iter().map(|name| (*name).to_string()).collect());
        let log = |_: &str| {};
        let means = Means {
            gh: &self.github,
            members: &members,
            log: &log,
        };
        publish_release(&publication, &means)
    }

    fn check(&self, version: &str) -> Vec<String> {
        let dir = self.folder(version);
        check_feeds(
            &dir,
            &v(version),
            self.github.base(),
            &rule_guarded(),
            quick(),
        )
        .unwrap()
    }
}

fn did(published: &Published) -> Vec<String> {
    published
        .feeds
        .iter()
        .map(|(feed, done)| format!("{feed} {done}"))
        .collect()
}

mod the_rule {
    use super::*;

    #[test]
    fn names_what_a_release_is_to_the_guard_and_refuses_one_before_it() {
        let manifest = rule_guarded();
        assert_eq!(role_of(&v(GUARD), &manifest).unwrap(), Role::Guard);
        assert_eq!(role_of(&v(AFTER_GUARD), &manifest).unwrap(), Role::Later);
        assert_eq!(role_of(&v("3.1.0"), &manifest).unwrap(), Role::Later);
        for before in [BRIDGE, LATER, NEWER, "3.0.0-alpha.89"] {
            let refused = role_of(&v(before), &manifest).unwrap_err().to_string();
            assert!(
                refused.contains("comes before the guard 3.0.0-alpha.90"),
                "{refused}"
            );
        }
    }

    #[test]
    fn moves_the_guard_to_the_new_feed_and_to_the_feed_it_pins() {
        let manifest = rule_guarded();
        assert_eq!(
            feeds_moved(&v(GUARD), &manifest).unwrap(),
            ["feed2-alpha", "feed-alpha"]
        );
    }

    #[test]
    fn moves_a_later_alpha_to_the_new_feed_only() {
        let manifest = rule_guarded();
        assert_eq!(
            feeds_moved(&v(AFTER_GUARD), &manifest).unwrap(),
            ["feed2-alpha"]
        );
    }

    #[test]
    fn moves_a_later_stable_release_to_both_new_feeds_and_the_stable_feed_that_is_not_pinned_yet() {
        let manifest = rule_guarded();
        assert_eq!(
            feeds_moved(&v("3.1.0"), &manifest).unwrap(),
            ["feed2-alpha", "feed2-stable", "feed-stable"]
        );
    }

    #[test]
    fn asks_nothing_of_the_guards_archive_that_the_apps_before_the_bridge_asked() {
        let manifest = rule_guarded();
        assert!(plan_feeds(
            &v(GUARD),
            &["ConsensFlow.app/Contents/MacOS/node".to_string()],
            &manifest
        )
        .is_ok());
    }
}

mod publishing {
    use super::*;

    #[test]
    fn the_guard_creates_the_new_feed_and_replaces_and_pins_the_old_one() {
        let world = world();
        let done = world.publish(GUARD).unwrap();
        assert_eq!(did(&done), ["feed2-alpha created", "feed-alpha replaced"]);
        let github = &world.github;
        assert_eq!(
            github.asset_text("feed2-alpha", LATEST),
            world.latest(GUARD)
        );
        assert_eq!(github.asset_text("feed-alpha", LATEST), world.latest(GUARD));
        assert_eq!(github.title("feed-alpha"), "Alpha update feed, pinned");
        assert!(
            github
                .notes("feed-alpha")
                .contains("the first release to read feed2-alpha"),
            "{}",
            github.notes("feed-alpha")
        );
        assert_eq!(world.check(GUARD), Vec::<String>::new());
    }

    #[test]
    fn a_later_release_moves_the_new_feed_and_leaves_the_pinned_one_at_the_guard() {
        let world = world();
        world.publish(GUARD).unwrap();
        let done = world.publish(AFTER_GUARD).unwrap();
        assert_eq!(did(&done), ["feed2-alpha replaced"]);
        let github = &world.github;
        assert_eq!(
            github.asset_text("feed2-alpha", LATEST),
            world.latest(AFTER_GUARD)
        );
        assert_eq!(github.asset_text("feed-alpha", LATEST), world.latest(GUARD));
        assert_eq!(world.check(AFTER_GUARD), Vec::<String>::new());
    }

    #[test]
    fn a_later_release_is_refused_before_the_guard_has_reached_the_old_feed() {
        let world = world();
        // The guard's release is public, and its feed-alpha was never moved.
        let files = built_files(world.github.base(), GUARD);
        world.github.release(
            &format!("v{GUARD}"),
            Spec::new().assets(published_assets(&files).iter()),
        );
        let refused = world.publish(AFTER_GUARD).unwrap_err().to_string();
        assert!(
            refused.contains("feed-alpha serves 3.0.0-alpha.82, not the guard 3.0.0-alpha.90"),
            "{refused}"
        );
        // Not even published: nothing can be held to it.
        let bare = self::world();
        let refused = bare.publish(AFTER_GUARD).unwrap_err().to_string();
        assert!(
            refused.contains("the guard's v3.0.0-alpha.90/latest.json cannot be read"),
            "{refused}"
        );
        // Nothing moved: the new feed was not made.
        assert!(world.github.names("feed2-alpha").is_none());
    }

    #[test]
    fn a_release_before_the_guard_is_refused_and_moves_nothing() {
        let world = world();
        let refused = world.publish(NEWER).unwrap_err().to_string();
        assert!(refused.contains("comes before the guard"), "{refused}");
        assert!(world.github.names("feed2-alpha").is_none());
    }

    #[test]
    fn the_check_finds_a_later_release_that_was_published_to_the_old_feed() {
        let world = world();
        world.publish(GUARD).unwrap();
        world.publish(AFTER_GUARD).unwrap();
        feed(&world.github, "feed-alpha", world.latest(AFTER_GUARD));
        let problems = world.check(AFTER_GUARD);
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("feed-alpha names the guard")
                    || p.starts_with("feed-alpha serves 3.0.0-alpha.91, not the guard")),
            "{problems:?}"
        );
    }

    #[test]
    fn the_prerequisites_of_a_later_release_ask_the_pinned_feed_for_the_guard_and_its_files() {
        let world = world();
        world.publish(GUARD).unwrap();
        assert_eq!(
            check_prerequisites(
                &v(AFTER_GUARD),
                world.github.base(),
                &rule_guarded(),
                quick()
            ),
            Vec::<String>::new()
        );
        feed(
            &world.github,
            "feed-alpha",
            latest_json(world.github.base(), LATER, "notes"),
        );
        let problems = check_prerequisites(
            &v(AFTER_GUARD),
            world.github.base(),
            &rule_guarded(),
            quick(),
        );
        assert_eq!(
            problems,
            ["feed-alpha serves 3.0.0-alpha.82, not the guard 3.0.0-alpha.90: the apps that read it do not reach the guard"]
        );
    }

    #[test]
    fn the_guard_still_needs_the_bridge_to_have_reached_the_oldest_feed() {
        let github = Github::start();
        let manifest = rule_guarded();
        feed(
            &github,
            "update-alpha",
            latest_json(github.base(), "3.0.0-alpha.80", "notes"),
        );
        let problems = check_prerequisites(&v(GUARD), github.base(), &manifest, quick());
        assert!(
            !problems.is_empty() && problems[0].contains("the bridge"),
            "{problems:?}"
        );
    }
}
