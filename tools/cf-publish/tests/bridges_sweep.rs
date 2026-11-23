//! The sweep: the setup, then Stable's bridge before, between and after Alpha's bridge and the
//! alpha that raises the minimum, then the stable that raises it, each in its own order; and in
//! each order a fault at every remote call in turn (a failed `gh` call, which is a write, a title
//! edit or a read of GitHub's; a 503 and a 404 on the downloads), and then the step run again on
//! the same files. The loopback GitHub is the publisher's own test kit.
//!
//! After every step, the faulted one, its rerun and each that follows:
//! - no feed serves an older release than it did, and none that had a latest.json lost it;
//! - a feed frozen at its bridge never changes once it serves it, and `update-alpha` never changes;
//! - no feed the apps without the check read declares a macOS minimum above 13.5;
//! - a step that ended green left every feed it moves serving exactly its bytes (or a later
//!   release), and both new feeds exist;
//! - every start the table names, on its default channel, ends at the newest release its Mac can run.
//!
//! The faults of the sweep are a failure of one `gh` call, and a 503 or a 404 on a run of six
//! downloads (a blip is read past; a run of six is longer than any reader waits).

// A failure in a test is the test's answer.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use std::collections::BTreeMap;

use cf_publish::testing::bridges::{today, Bridges, FEEDS};
use cf_publish::testing::{Served, AFTER_GUARD, AFTER_STABLE_GUARD, GUARD, STABLE_GUARD};
use cf_publish::version::Version;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Setup,
    Publish(&'static str),
}

/// What a fault is, at the call `at` of a step.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// The `gh` call fails, and is not carried out.
    Gh(usize),
    /// The `gh` call is carried out on GitHub's side and its reply is lost: it fails to the
    /// caller, and happened (an upload, a rename, the title edit).
    GhAfter(usize),
    /// Two `gh` calls in a row fail, and are not carried out: a rename and its compensation.
    GhPair(usize),
    /// Six downloads in a row answer 200 with an earlier release's bytes, as a CDN serves them
    /// stale: at preflight, at verification, and at the last look at the public downloads.
    Stale(usize),
    /// The downloads from the read `at` on answer this status, six in a row.
    Read(usize, u16),
}

fn order_of(stable_bridge_after: usize) -> Vec<Step> {
    // The two alphas keep their order, Stable's bridge goes in at `stable_bridge_after` of them.
    let mut steps = vec![Step::Setup];
    let alphas = [GUARD, AFTER_GUARD];
    for (index, alpha) in alphas.iter().enumerate() {
        if index == stable_bridge_after {
            steps.push(Step::Publish(STABLE_GUARD));
        }
        steps.push(Step::Publish(alpha));
    }
    if stable_bridge_after >= alphas.len() {
        steps.push(Step::Publish(STABLE_GUARD));
    }
    steps.push(Step::Publish(AFTER_STABLE_GUARD));
    steps
}

fn world() -> Bridges {
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.declares(AFTER_STABLE_GUARD, "15.4");
    world
}

fn run(world: &Bridges, step: Step) -> Result<(), String> {
    match step {
        Step::Setup => world.setup().map(|_| ()),
        Step::Publish(version) => world.publish(version).map(|_| ()),
    }
    .map_err(|failure| failure.to_string())
}

/// What is held true of the feeds between steps.
struct Watch {
    seen: BTreeMap<String, Option<Version>>,
    /// The bytes a frozen feed served the moment it served its bridge.
    frozen: BTreeMap<String, Vec<u8>>,
    first_bridge: Option<Vec<u8>>,
    published: Vec<String>,
}

impl Watch {
    fn new(world: &Bridges) -> Self {
        Self {
            seen: FEEDS
                .iter()
                .map(|feed| {
                    (
                        (*feed).to_string(),
                        world.served(feed).map(|text| cf_publish::testing::v(&text)),
                    )
                })
                .collect(),
            frozen: BTreeMap::new(),
            first_bridge: world.bytes("update-alpha"),
            published: Vec::new(),
        }
    }

    /// Holds the world to what is true between any two steps; `after` says where it is.
    fn hold(&mut self, world: &Bridges, after: &str) {
        for feed in FEEDS {
            let now = world.served(feed).map(|text| cf_publish::testing::v(&text));
            let before = self.seen.get(feed).cloned().flatten();
            match (&before, &now) {
                (Some(before), Some(now)) => assert!(
                    now >= before,
                    "{after}: {feed} went backward, from {before} to {now}"
                ),
                (Some(before), None) => {
                    panic!("{after}: {feed} served {before} and serves nothing now")
                }
                _ => {}
            }
            self.seen.insert(feed.to_string(), now);
        }
        assert_eq!(
            world.bytes("update-alpha"),
            self.first_bridge,
            "{after}: update-alpha changed"
        );
        for (feed, bridge) in [("feed-alpha", GUARD), ("feed-stable", STABLE_GUARD)] {
            if let Some(bytes) = self.frozen.get(feed) {
                assert_eq!(
                    world.bytes(feed).as_ref(),
                    Some(bytes),
                    "{after}: {feed} changed after it served {bridge}"
                );
            } else if world.served(feed).as_deref() == Some(bridge) {
                self.frozen
                    .insert(feed.to_string(), world.bytes(feed).expect("served"));
            }
        }
        for feed in ["update-alpha", "feed-alpha", "feed-stable"] {
            if let Some(minimum) = world.declared_by(feed) {
                let wanted = cf_publish::manifest::numbers(&minimum).expect("a minimum");
                assert!(
                    wanted <= vec![13, 5],
                    "{after}: {feed} declares macOS {minimum}, above 13.5"
                );
            }
        }
    }

    /// What a green step leaves: the feeds it moves serve its bytes or a later release, the
    /// check passes, both new feeds exist, and every start reaches what its Mac can run.
    fn green(&mut self, world: &Bridges, step: Step, after: &str) {
        self.hold(world, after);
        if let Step::Publish(version) = step {
            if !self.published.iter().any(|done| done == version) {
                self.published.push(version.to_string());
            }
            assert_eq!(
                world.check(version),
                Vec::<String>::new(),
                "{after}: the check"
            );
        }
        for feed in ["feed2-alpha", "feed2-stable"] {
            assert!(
                world.bytes(feed).is_some(),
                "{after}: {feed} does not exist"
            );
        }
        if let Step::Publish(version) = step {
            // Every feed the release moves, and both new feeds, are looked at by the check: one
            // taken away before it is a problem it reports.
            let mut feeds: Vec<String> =
                cf_publish::rule::rules_for(&cf_publish::testing::v(version), &world.manifest)
                    .expect("a rule")
                    .feeds();
            feeds.extend(["feed2-alpha".to_string(), "feed2-stable".to_string()]);
            feeds.sort();
            feeds.dedup();
            for feed in feeds {
                let held = world.bytes(&feed).expect("a feed");
                world.github.remove(&feed, "latest.json");
                assert_ne!(
                    world.check(version),
                    Vec::<String>::new(),
                    "{after}: {feed} was taken away and the check found nothing"
                );
                world.github.set_asset(&feed, "latest.json", held);
            }
            assert_eq!(
                world.check(version),
                Vec::<String>::new(),
                "{after}: restored"
            );
        }
        for client in world.clients(&self.published) {
            let (taken, why) = world.walk(&client);
            let end = taken
                .last()
                .cloned()
                .unwrap_or_else(|| client.installed.clone());
            let wanted = world.newest_runnable(&client, &self.published);
            assert_eq!(
                end, wanted,
                "{after}: {client:?} took {taken:?} and stopped ({why}); the newest its Mac can run is {wanted}"
            );
        }
    }
}

/// Runs `steps` clean up to `until`, holding the world after each.
fn prefix(world: &Bridges, watch: &mut Watch, steps: &[Step], until: usize) {
    for (index, step) in steps[..until].iter().enumerate() {
        run(world, *step).unwrap_or_else(|why| panic!("step {index} {step:?}: {why}"));
        watch.green(world, *step, &format!("{step:?} (step {index})"));
    }
}

/// The remote calls step `index` of `steps` makes when nothing fails: `gh` calls and downloads.
fn calls_of(steps: &[Step], index: usize) -> (usize, usize) {
    let world = world();
    let mut watch = Watch::new(&world);
    prefix(&world, &mut watch, steps, index);
    let before = world.github.counts();
    run(&world, steps[index]).expect("a clean run");
    let after = world.github.counts();
    (after.0 - before.0, after.1 - before.1)
}

/// Step `index` with `fault`, then the same step run again on the same files, then the rest.
fn faulted(steps: &[Step], index: usize, fault: Fault) {
    let world = world();
    let mut watch = Watch::new(&world);
    prefix(&world, &mut watch, steps, index);
    let step = steps[index];
    let name = format!("{step:?} with {fault:?}");
    match fault {
        Fault::Gh(at) => {
            let (calls, _) = world.github.counts();
            world
                .github
                .fail(move |_, call| (call == calls + at).then(|| "HTTP 503".to_string()));
        }
        Fault::GhAfter(at) => {
            let (calls, _) = world.github.counts();
            world
                .github
                .fail_after(move |_, call| (call == calls + at).then(|| "HTTP 502".to_string()));
        }
        Fault::GhPair(at) => {
            let (calls, _) = world.github.counts();
            world.github.fail(move |_, call| {
                (call == calls + at || call == calls + at + 1).then(|| "HTTP 503".to_string())
            });
        }
        Fault::Stale(at) => {
            let stale = cf_publish::testing::latest_json(
                world.github.base(),
                cf_publish::testing::bridges::ALPHA_BEFORE,
                "notes",
            )
            .into_bytes();
            world.github.fail_reads(move |_, read| {
                (at..at + 6)
                    .contains(&read)
                    .then(|| Served::Body(stale.clone()))
            });
        }
        Fault::Read(at, status) => {
            world.github.fail_reads(move |_, read| {
                (at..at + 6)
                    .contains(&read)
                    .then_some(Served::Status(status))
            });
        }
    }
    let first = run(&world, step);
    world.github.clear_fail();
    world.github.clear_fail_reads();
    watch.hold(&world, &format!("{name}, which ended {first:?}"));
    if first.is_ok() {
        // A run that ended green is held to the publisher's own check at once.
        if let Step::Publish(version) = step {
            assert_eq!(
                world.check(version),
                Vec::<String>::new(),
                "{name}: green, and the check"
            );
        }
    }
    run(&world, step).unwrap_or_else(|why| panic!("{name}: run again on the same files: {why}"));
    watch.green(&world, step, &format!("{name}, run again"));
    // A rerun of a green step changes nothing.
    let held: Vec<_> = FEEDS.iter().map(|feed| world.bytes(feed)).collect();
    run(&world, step).unwrap_or_else(|why| panic!("{name}: run a third time: {why}"));
    assert_eq!(
        held,
        FEEDS
            .iter()
            .map(|feed| world.bytes(feed))
            .collect::<Vec<_>>(),
        "{name}: a green step run again changed a feed"
    );
    for (later, next) in steps.iter().enumerate().skip(index + 1) {
        run(&world, *next).unwrap_or_else(|why| panic!("{name}: step {later} {next:?}: {why}"));
        watch.green(&world, *next, &format!("{next:?} after {name}"));
    }
}

fn sweep(order: &[Step]) {
    let mut runs = 0;
    for index in 0..order.len() {
        let (calls, reads) = calls_of(order, index);
        runs += 3 * calls + 3 * reads;
        assert!(
            calls > 0 && reads > 0,
            "{:?} made no remote call",
            order[index]
        );
        for at in 0..calls {
            faulted(order, index, Fault::Gh(at));
            faulted(order, index, Fault::GhAfter(at));
            if at + 1 < calls {
                faulted(order, index, Fault::GhPair(at));
            }
        }
        for at in 0..reads {
            faulted(order, index, Fault::Read(at, 503));
            faulted(order, index, Fault::Read(at, 404));
            faulted(order, index, Fault::Stale(at));
        }
    }
    assert!(runs > 100, "the sweep ran {runs} faults");
}

#[test]
fn stable_bridge_before_both_alphas_every_fault_converges() {
    sweep(&order_of(0));
}

#[test]
fn stable_bridge_between_the_two_alphas_every_fault_converges() {
    sweep(&order_of(1));
}

#[test]
fn stable_bridge_after_both_alphas_every_fault_converges() {
    sweep(&order_of(2));
}

#[test]
fn the_orders_run_clean_and_every_start_reaches_what_its_mac_can_run() {
    for after in 0..3 {
        let steps = order_of(after);
        let world = world();
        let mut watch = Watch::new(&world);
        prefix(&world, &mut watch, &steps, steps.len());
    }
}
