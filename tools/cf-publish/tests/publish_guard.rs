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
use cf_publish::manifest::Manifest;
use cf_publish::publish::{publish_release, Means, Publication, Published};
use cf_publish::rule::{feeds_moved, plan_feeds, role_of, Role};
use cf_publish::testing::worlds::{crossed, feed};
use cf_publish::testing::{
    built_files, built_files_declaring, folder_of, latest_json, published_assets, quick,
    rule_guarded, rule_guarded_with, v, Files, Github, Spec, TempDir, AFTER_GUARD, BRIDGE, GUARD,
    LATER, NEWER, OLD_LAYOUT,
};

const LATEST: &str = "latest.json";

/// GitHub as it is before the guard: the bridge crossed (update-alpha serves it), and feed-alpha
/// serving a release between the bridge and the guard.
struct World {
    github: Github,
    manifest: Manifest,
    /// What each release's latest.json declares as its macOS minimum, 13.5 where not said.
    declared: RefCell<BTreeMap<String, Option<String>>>,
    built: RefCell<BTreeMap<String, (Files, TempDir)>>,
}

/// The stable release the apps read before the guard.
const STABLE_BEFORE: &str = "3.0.5";

fn world() -> World {
    world_with(rule_guarded())
}

/// The world of [`world`] with feed-stable serving the stable release the apps read today.
fn world_with(manifest: Manifest) -> World {
    let crossed = crossed();
    feed(
        &crossed.github,
        "feed-alpha",
        latest_json(crossed.github.base(), LATER, "notes"),
    );
    feed(
        &crossed.github,
        "feed-stable",
        latest_json(crossed.github.base(), STABLE_BEFORE, "stable notes"),
    );
    World {
        github: crossed.github,
        manifest,
        declared: RefCell::default(),
        built: RefCell::default(),
    }
}

impl World {
    /// The minimum release `version` declares, or none: set before it is built.
    fn declares(&self, version: &str, minimum: Option<&str>) {
        self.declared
            .borrow_mut()
            .insert(version.to_string(), minimum.map(str::to_string));
    }

    fn folder(&self, version: &str) -> std::path::PathBuf {
        let mut built = self.built.borrow_mut();
        let (_, dir) = built.entry(version.to_string()).or_insert_with(|| {
            let minimum = self
                .declared
                .borrow()
                .get(version)
                .cloned()
                .unwrap_or_else(|| Some("13.5".to_string()));
            let files = built_files_declaring(self.github.base(), version, minimum.as_deref());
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
        let manifest = &self.manifest;
        let tag = format!("v{version}");
        let publication = Publication {
            dir: &dir,
            tag: &tag,
            base: self.github.base(),
            repo: self.github.repo(),
            manifest,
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
            &self.manifest,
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
        assert_eq!(
            did(&done),
            [
                "feed2-alpha created",
                "feed-alpha replaced",
                "feed2-stable created"
            ]
        );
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

mod the_minimum_the_apps_without_the_check_are_handed {
    use super::*;

    fn refused_with(world: &World, version: &str, says: &str) {
        let refused = world.publish(version).unwrap_err().to_string();
        assert!(refused.contains("nothing was moved"), "{refused}");
        assert!(refused.contains(says), "{refused} does not say {says}");
    }

    #[test]
    fn a_guard_that_declares_15_4_is_refused_and_moves_nothing() {
        let world = world();
        world.declares(GUARD, Some("15.4"));
        refused_with(
            &world,
            GUARD,
            "3.0.0-alpha.90 declares macOS 15.4, above 13.5, the highest minimum the apps that read feed-alpha have been handed",
        );
        assert!(world.github.names("feed2-alpha").is_none());
        assert!(world.github.names(&format!("v{GUARD}")).is_none());
        assert_eq!(
            world.github.asset_text("feed-alpha", LATEST),
            latest_json(world.github.base(), LATER, "notes"),
            "the pinned feed was not touched"
        );
    }

    #[test]
    fn the_guard_at_13_5_or_less_passes() {
        for minimum in ["13.5", "13.4.9", "12", "13.5.0"] {
            let world = world();
            world.declares(GUARD, Some(minimum));
            world.publish(GUARD).unwrap();
        }
    }

    #[test]
    fn a_later_stable_release_that_declares_15_4_is_refused_while_feed_stable_is_not_pinned() {
        let world = world();
        world.publish(GUARD).unwrap();
        world.declares("3.1.0", Some("15.4"));
        refused_with(
            &world,
            "3.1.0",
            "the apps that read feed-stable have been handed",
        );
        assert_eq!(
            world.github.asset_text("feed-stable", LATEST),
            latest_json(world.github.base(), STABLE_BEFORE, "stable notes")
        );
        // The same release at 13.5 passes.
        let again = self::world();
        again.publish(GUARD).unwrap();
        again.publish("3.1.0").unwrap();
    }

    #[test]
    fn a_later_alpha_may_declare_15_4_because_the_feed_it_moves_is_read_by_apps_with_the_check() {
        let world = world();
        world.publish(GUARD).unwrap();
        world.declares(AFTER_GUARD, Some("15.4"));
        world.publish(AFTER_GUARD).unwrap();
        assert_eq!(world.check(AFTER_GUARD), Vec::<String>::new());
    }

    #[test]
    fn a_release_from_the_guard_on_that_declares_no_minimum_is_refused() {
        let world = world();
        world.declares(GUARD, None);
        refused_with(&world, GUARD, "declares no macOS minimum");
        assert!(world.github.names("feed2-alpha").is_none());
        let later = self::world();
        later.publish(GUARD).unwrap();
        later.declares(AFTER_GUARD, None);
        refused_with(&later, AFTER_GUARD, "declares no macOS minimum");
        // Even a release whose feeds all belong to apps with the check.
        assert_eq!(
            later.github.asset_text("feed2-alpha", LATEST),
            later.latest(GUARD)
        );
    }

    #[test]
    fn a_minimum_that_cannot_be_read_is_refused() {
        let world = world();
        world.declares(GUARD, Some("fifteen"));
        refused_with(&world, GUARD, "cannot be read");
    }
}

mod the_stable_feed_the_guard_makes {
    use super::*;

    #[test]
    fn the_guard_makes_feed2_stable_serve_what_feed_stable_serves() {
        let world = world();
        world.publish(GUARD).unwrap();
        let old = world.github.asset_text("feed-stable", LATEST);
        assert_eq!(
            old,
            latest_json(world.github.base(), STABLE_BEFORE, "stable notes")
        );
        assert_eq!(world.github.asset_text("feed2-stable", LATEST), old);
        assert_eq!(world.github.names("feed2-stable").unwrap(), [LATEST]);
        assert_eq!(
            world.github.asset_text("feed-stable", LATEST),
            old,
            "feed-stable is not changed by it"
        );
    }

    #[test]
    fn a_run_again_leaves_a_feed2_stable_that_a_later_stable_release_moved() {
        let world = world();
        world.publish(GUARD).unwrap();
        world.publish("3.1.0").unwrap();
        let moved = world.github.asset_text("feed2-stable", LATEST);
        assert_eq!(moved, world.latest("3.1.0"));
        world.publish(GUARD).unwrap();
        assert_eq!(world.github.asset_text("feed2-stable", LATEST), moved);
    }

    #[test]
    fn where_feed_stable_serves_nothing_the_guard_makes_no_feed2_stable() {
        let crossed = crossed();
        feed(
            &crossed.github,
            "feed-alpha",
            latest_json(crossed.github.base(), LATER, "notes"),
        );
        let world = World {
            github: crossed.github,
            manifest: rule_guarded(),
            declared: RefCell::default(),
            built: RefCell::default(),
        };
        let done = world.publish(GUARD).unwrap();
        assert_eq!(did(&done), ["feed2-alpha created", "feed-alpha replaced"]);
        assert!(world.github.names("feed2-stable").is_none());
    }
}

mod a_stable_guard {
    use super::*;

    const STABLE_GUARD: &str = "3.0.7";
    const STABLE_AFTER: &str = "3.0.8";

    fn world() -> World {
        let world = world_with(rule_guarded_with(Some(STABLE_GUARD)));
        world.publish(GUARD).unwrap();
        world
    }

    #[test]
    fn moves_the_new_stable_feed_and_pins_feed_stable() {
        let world = world();
        let done = world.publish(STABLE_GUARD).unwrap();
        assert_eq!(
            did(&done),
            [
                "feed2-alpha replaced",
                "feed2-stable replaced",
                "feed-stable replaced"
            ]
        );
        let github = &world.github;
        assert_eq!(
            github.asset_text("feed-stable", LATEST),
            world.latest(STABLE_GUARD)
        );
        assert_eq!(
            github.asset_text("feed2-stable", LATEST),
            world.latest(STABLE_GUARD)
        );
        assert_eq!(github.title("feed-stable"), "Stable update feed, pinned");
        assert!(github
            .notes("feed-stable")
            .contains("the first release to read feed2-stable"));
        assert_eq!(
            github.asset_text("feed-alpha", LATEST),
            world.latest(GUARD),
            "alpha's pin is not moved by it"
        );
        assert_eq!(world.check(STABLE_GUARD), Vec::<String>::new());
    }

    #[test]
    fn a_later_stable_release_is_refused_until_feed_stable_serves_the_guards_own_latest_json_then_moves_the_new_feeds_only(
    ) {
        let world = world();
        // The stable guard's release is public and its feed-stable was never moved.
        let files = built_files_declaring(world.github.base(), STABLE_GUARD, Some("13.5"));
        world.github.release(
            &format!("v{STABLE_GUARD}"),
            Spec::new().assets(published_assets(&files).iter()),
        );
        let refused = world.publish(STABLE_AFTER).unwrap_err().to_string();
        assert!(
            refused.contains("feed-stable serves 3.0.5, not the Stable guard 3.0.7"),
            "{refused}"
        );
        assert_eq!(world.github.names("v3.0.8").map(|n| n.len()), None);
        let guard_world = self::world();
        guard_world.publish(STABLE_GUARD).unwrap();
        let done = guard_world.publish(STABLE_AFTER).unwrap();
        assert_eq!(
            did(&done),
            ["feed2-alpha replaced", "feed2-stable replaced"]
        );
        assert_eq!(
            guard_world.github.asset_text("feed-stable", LATEST),
            guard_world.latest(STABLE_GUARD),
            "feed-stable stays at the guard"
        );
        assert_eq!(
            guard_world.github.asset_text("feed2-stable", LATEST),
            guard_world.latest(STABLE_AFTER)
        );
        assert_eq!(guard_world.check(STABLE_AFTER), Vec::<String>::new());
    }

    #[test]
    fn a_later_stable_release_may_declare_15_4_once_feed_stable_is_pinned_and_not_before() {
        // Pinned: it passes.
        let world = world();
        world.publish(STABLE_GUARD).unwrap();
        world.declares(STABLE_AFTER, Some("15.4"));
        world.publish(STABLE_AFTER).unwrap();
        // Not pinned (no Stable guard in the manifest): the same release is refused.
        let unpinned = super::world();
        unpinned.publish(GUARD).unwrap();
        unpinned.declares(STABLE_AFTER, Some("15.4"));
        let refused = unpinned.publish(STABLE_AFTER).unwrap_err().to_string();
        assert!(
            refused.contains("declares macOS 15.4, above 13.5"),
            "{refused}"
        );
    }

    #[test]
    fn the_stable_guard_itself_may_not_declare_15_4() {
        let world = world();
        world.declares(STABLE_GUARD, Some("15.4"));
        let refused = world.publish(STABLE_GUARD).unwrap_err().to_string();
        assert!(
            refused.contains("the apps that read feed-stable have been handed"),
            "{refused}"
        );
    }

    #[test]
    fn a_stable_release_before_the_guard_is_refused() {
        let world = world();
        let refused = world.publish("3.0.6").unwrap_err().to_string();
        assert!(
            refused.contains("comes before Stable's guard 3.0.7"),
            "{refused}"
        );
    }
}
