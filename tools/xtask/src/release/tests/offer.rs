//! `release offer`, the offer alone of a release tagged by hand (3.0.6), run on a checkout
//! with real remotes and GitHub as a script.

use super::fake::{good_release, latest, Fake, World, ALPHA_FEED, STABLE_FEED};
use super::{offer_line, offer_next, prove_line, red_run, refusal};
use crate::release::{offer, Error};

const PLAIN: &str = "3.0.6";

/// A checkout at `version`, tagged by hand and pushed, its release published by its tag's
/// run, CI green on main, and the new feeds at `alpha` and `stable`.
fn published(version: &str, alpha: &str, stable: &str) -> (World, Fake) {
    let world = World::new(version);
    world.released(version);
    let mut fake = Fake::with_ci_on(&world, &world.head(), alpha, stable);
    fake.releases
        .insert(format!("v{version}"), good_release(version));
    (world, fake)
}

fn offered(world: &World, fake: &mut Fake, version: &str) -> (Result<String, Error>, String) {
    world.run(fake, |release| offer::release(release, version))
}

#[test]
fn a_release_tagged_by_hand_is_offered_by_main_s_feeds_run_on_its_ci_green_commit_then_proved() {
    let (world, mut fake) = published(PLAIN, "3.0.6-alpha.1", "3.0.5");
    let head = world.head();
    let (outcome, said) = offered(&world, &mut fake, PLAIN);
    // CI's run is 1000, the Feeds run 1001.
    assert_eq!(
        outcome.unwrap(),
        format!(
            "offered v{PLAIN}: feeds run 1001 offered it from main at {short} on feeds:alpha/latest.json \
             and feeds:stable/latest.json, and the feeds prove\n",
            short = &head[..8]
        )
    );
    // Main recorded as upstream has it, CI asked of that commit, the Feeds run asked for on main
    // and watched to its end, then the prover with the tag: in that order.
    let tag = format!("v{PLAIN}");
    let main = fake.when("git ls-remote upstream refs/heads/main").unwrap();
    let ci = fake
        .when(&format!(
            "gh api repos/ngvoicu/consensflow/actions/workflows/ci.yml/runs?head_sha={head}&"
        ))
        .unwrap();
    let dispatched = fake.when(&offer_line(&tag)).unwrap();
    let looked_for = fake
        .last("gh run list --repo ngvoicu/consensflow --workflow feeds.yml --commit ")
        .unwrap();
    let ended = fake.last("gh run view 1001 ").unwrap();
    let proved = fake.when(&prove_line(Some(&tag))).unwrap();
    assert!(
        main < ci
            && ci < dispatched
            && dispatched < looked_for
            && looked_for < ended
            && ended < proved,
        "{:#?}",
        fake.lines()
    );
    assert_eq!(fake.ran.len(), proved + 1, "{:#?}", fake.lines());
    // The run is of main's commit, and offered the release on both channels.
    let offers = fake.runs_of("feeds.yml", "workflow_dispatch");
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].commit, head);
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some(PLAIN));
    assert_eq!(fake.serves(STABLE_FEED).as_deref(), Some(PLAIN));
    // Nothing of the release itself is touched: no tag, no push, no other run.
    assert!(
        fake.lines().iter().all(|line| !line.starts_with("git push")
            && !line.starts_with("git tag")
            && !line.starts_with("gh workflow run release.yml")
            && !line.starts_with("gh release")),
        "{:#?}",
        fake.lines()
    );
    for line in [
        format!(
            "offer: v{PLAIN} from main at {}, as upstream has it",
            &head[..8]
        ),
        "feeds run 1001: success".to_owned(),
    ] {
        assert!(said.contains(&line), "{line}: {said}");
    }
}

#[test]
fn an_offer_made_before_is_asked_again_and_proved_with_the_feeds_as_they_are() {
    // The feeds name the release already (a run that stopped after its Feeds run, say).
    let (world, mut fake) = published(PLAIN, PLAIN, PLAIN);
    let alpha = fake.feeds[ALPHA_FEED].clone();
    let stable = fake.feeds[STABLE_FEED].clone();
    offered(&world, &mut fake, PLAIN).0.unwrap();
    assert_eq!(fake.feeds[ALPHA_FEED], alpha);
    assert_eq!(fake.feeds[STABLE_FEED], stable);
    assert_eq!(fake.runs_of("feeds.yml", "workflow_dispatch").len(), 1);
}

#[test]
fn the_stable_bridge_is_offered_then_its_freeze_is_said_and_never_started() {
    // 3.0.5 is the Stable bridge of the tests' manifest.
    let bridge = "3.0.5";
    let (world, mut fake) = published(bridge, "3.0.5-alpha.9", "3.0.4");
    let head = world.head();
    let (outcome, said) = offered(&world, &mut fake, bridge);
    let done = outcome.unwrap_or_else(|why| panic!("{why}: {said}"));
    assert_eq!(
        done,
        format!(
            "offered v{bridge}: feeds run 1001 offered it from main at {short} on feeds:alpha/latest.json \
             and feeds:stable/latest.json, and the feeds prove\n\
             {bridge} is the stable channel's bridge: feed-stable gets its last write now, by hand and \
             watched, and no release command starts it. Plan it first, `gh workflow run feeds.yml \
             --repo ngvoicu/consensflow --ref main -f operation=freeze -f channel=stable -f dry_run=true`, then start the freeze, `gh workflow run feeds.yml \
             --repo ngvoicu/consensflow --ref main -f operation=freeze -f channel=stable -f dry_run=false` (its run is \
             `cf-publish feeds freeze --channel stable`), and watch it to its end. If it stops with the feed \
             in its window, the first line of its failure is the one command that closes it, with the repository named: \
             run exactly that, then the freeze again; then `cargo xtask release verify {bridge}`\n",
            short = &head[..8]
        )
    );
    // The command stops after the proof: the freeze is asked for by no one but a person.
    assert_eq!(
        fake.lines().last(),
        Some(&prove_line(Some(&format!("v{bridge}"))))
    );
    assert!(
        fake.lines()
            .iter()
            .all(|line| !line.contains("operation=freeze")),
        "{:#?}",
        fake.lines()
    );
    assert_eq!(fake.serves(STABLE_FEED).as_deref(), Some(bridge));
}

#[test]
fn main_s_ci_that_ended_red_stops_the_offer_before_the_feeds_run_saying_the_release_is_published() {
    let world = World::new(PLAIN);
    world.released(PLAIN);
    let mut fake = Fake::new(&world, "3.0.6-alpha.1", "3.0.5");
    fake.conclusions.insert(("ci.yml", "push"), "failure");
    fake.start("ci.yml", &world.head(), "push");
    let said = refusal(offered(&world, &mut fake, PLAIN).0);
    assert_eq!(
        said,
        format!(
            "CI did not pass {} on both platforms: run 1000 ended failure; {}",
            &world.head()[..8],
            offer_next(PLAIN, Some(1000))
        )
    );
    assert!(fake.runs_of("feeds.yml", "workflow_dispatch").is_empty());
    assert_eq!(fake.serves(STABLE_FEED).as_deref(), Some("3.0.5"));
}

#[test]
fn a_feeds_run_that_ends_red_or_does_not_prove_says_to_offer_it_again() {
    let (world, mut fake) = published(PLAIN, "3.0.6-alpha.1", "3.0.5");
    fake.conclusions
        .insert(("feeds.yml", "workflow_dispatch"), "failure");
    assert_eq!(
        refusal(offered(&world, &mut fake, PLAIN).0),
        red_run(
            "feeds",
            1001,
            "failure",
            "job gate ended failure, job publisher ended failure, job run ended failure",
            &offer_next(PLAIN, Some(1001))
        )
    );
    // A green run whose feeds the prover finds behind.
    let (world, mut fake) = published(PLAIN, "3.0.6-alpha.1", PLAIN);
    fake.offers = false;
    assert_eq!(
        refusal(offered(&world, &mut fake, PLAIN).0),
        format!(
            "feeds run 1001 ended green, yet `cf-publish feeds prove --tag v{PLAIN}` does not hold: the feeds \
             do not hold:\n- alpha/latest.json names 3.0.6-alpha.1, which is earlier than {PLAIN}: it is not \
             offered yet\n{}",
            offer_next(PLAIN, Some(1001))
        )
    );
    // A gh that cannot start the run: what it said, then what is left to do.
    let (world, mut fake) = published(PLAIN, "3.0.6-alpha.1", "3.0.5");
    fake.dispatch_fails = true;
    let said = refusal(offered(&world, &mut fake, PLAIN).0);
    assert!(
        said.starts_with(&format!(
            "`{}` ended with status 1: HTTP 403",
            offer_line(&format!("v{PLAIN}"))
        )),
        "{said}"
    );
    assert!(said.ends_with(&offer_next(PLAIN, None)), "{said}");
    assert_eq!(fake.feeds[ALPHA_FEED], latest("3.0.6-alpha.1"));
}
