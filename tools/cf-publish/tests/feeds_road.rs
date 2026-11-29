//! The road end to end, clean: the setup, a release published, offered, proved, a bridge frozen,
//! and the next release after it. The faults are the sweep's; this holds that the operations do
//! what the design says when nothing goes wrong, and says what they wrote.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::testing::bridges::{today, BRANCH};
use cf_publish::testing::{
    AFTER_GUARD, AFTER_STABLE_GUARD, ALPHA_BEFORE, GUARD, STABLE_BEFORE, STABLE_GUARD,
};
use cf_publish::version::Channel;

#[test]
fn init_makes_both_endpoints_in_one_call_and_serves_what_the_old_feeds_serve() {
    let world = today();
    assert_eq!(world.github.branch_at(BRANCH), None);
    world.init().expect("init");
    let calls = world.github.mutations();
    assert_eq!(calls.get("branch made"), Some(&1), "{calls:?}");
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(ALPHA_BEFORE)
    );
    assert_eq!(
        world.served_new(Channel::Stable).as_deref(),
        Some(STABLE_BEFORE)
    );
    assert_eq!(world.new_feed(Channel::Alpha), world.bytes("feed-alpha"));
    assert_eq!(world.new_feed(Channel::Stable), world.bytes("feed-stable"));
    assert_eq!(world.broken().unwrap(), Vec::<String>::new());
}

#[test]
fn a_release_is_published_offered_and_a_bridge_frozen_in_order() {
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.init().expect("init");
    let published = world.publish(GUARD).expect("publish the bridge");
    assert_eq!(published.release.to_string(), "created");
    // Publishing moved no feed: not the old ones, not the branch.
    assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(ALPHA_BEFORE)
    );
    world.offer(GUARD).expect("offer the bridge");
    assert_eq!(world.served_new(Channel::Alpha).as_deref(), Some(GUARD));
    assert_eq!(
        world.served_new(Channel::Stable).as_deref(),
        Some(STABLE_BEFORE)
    );
    // The old feed still serves what it did until the freeze.
    assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
    assert_eq!(
        world.github.names("feed-alpha"),
        Some(vec!["latest.json".to_string()])
    );
    assert!(world.github.title("feed-alpha").contains("pinned"));
    world.prove(Some(GUARD)).expect("prove");
    // After the bridge: offered on the new feed alone.
    world.publish(AFTER_GUARD).expect("publish");
    world.offer(AFTER_GUARD).expect("offer");
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(AFTER_GUARD)
    );
    assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
    assert_eq!(world.broken().unwrap(), Vec::<String>::new());
    // A stable is offered on both channels, once both bridges are frozen.
    world.publish(STABLE_GUARD).expect("publish");
    world.offer(STABLE_GUARD).expect("offer");
    world.freeze(Channel::Stable).expect("freeze");
    world.publish(AFTER_STABLE_GUARD).expect("publish");
    world.offer(AFTER_STABLE_GUARD).expect("offer");
    assert_eq!(
        world.served_new(Channel::Stable).as_deref(),
        Some(AFTER_STABLE_GUARD)
    );
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(AFTER_STABLE_GUARD)
    );
    // One commit a move, the history the record of what each feed served.
    let history = world.github.history(BRANCH);
    assert!(history.len() >= 5, "{}", history.len());
}
