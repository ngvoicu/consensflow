//! `feeds offer` and `feeds init`: what each refuses before it writes, what it keeps and leaves,
//! and how it reads its own outcome from the ref.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use cf_publish::init::{init, Inited};
use cf_publish::offer::{offer, Action, Source};
use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::{
    latest_json, When, AFTER_GUARD, AFTER_STABLE_GUARD, ALPHA_BEFORE, GUARD, STABLE_BEFORE,
    STABLE_GUARD,
};
use cf_publish::version::Channel;

fn started() -> World {
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.declares(AFTER_STABLE_GUARD, "15.4");
    world.init().expect("init");
    world
}

fn refusal(result: Result<impl std::fmt::Debug, cf_publish::failure::Failure>) -> String {
    result.expect_err("a refusal").to_string()
}

// ---- init ----

#[test]
fn init_refuses_without_the_ruleset_and_writes_nothing() {
    let world = today();
    world.github.protect(BRANCH, false);
    let said = refusal(world.init());
    assert!(said.contains("is not protected"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
    assert_eq!(world.github.branch_at(BRANCH), None);
}

#[test]
fn init_refuses_a_source_the_app_would_refuse() {
    let world = today();
    // An old feed whose release holds a document with no pub_date: the new feed would start there.
    let bad =
        latest_json(ALPHA_BEFORE, "notes").replace("\"pub_date\":\"2026-10-06T12:00:00Z\",", "");
    world.github.set_asset("feed-alpha", "latest.json", &bad);
    world
        .github
        .set_asset(&format!("v{ALPHA_BEFORE}"), "latest.json", &bad);
    let said = refusal(world.init());
    assert!(said.contains("pub_date"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn init_refuses_a_source_that_is_not_what_its_old_feed_serves() {
    let world = today();
    // The old feed serves another document than the release it was told to start from.
    world.github.set_asset(
        "feed-alpha",
        "latest.json",
        latest_json(ALPHA_BEFORE, "other notes"),
    );
    let said = refusal(world.init());
    assert!(said.contains("is not what feed-alpha serves"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn init_makes_the_branch_in_one_ref_creation_and_a_second_run_writes_nothing() {
    let world = today();
    world.init().expect("init");
    let first = world.github.mutations();
    assert_eq!(first.get("branch made"), Some(&1));
    assert_eq!(first.get("commit"), Some(&1));
    assert_eq!(first.get("tree"), Some(&1));
    assert_eq!(
        first.get("blob"),
        Some(&3),
        "two feeds and the README: {first:?}"
    );
    let before = world.github.mutation_count();
    assert_eq!(world.init().expect("again"), Inited::Already);
    assert_eq!(world.github.mutation_count(), before);
    let paths = world.github.paths_on(BRANCH);
    assert_eq!(
        paths,
        ["README.md", "alpha/latest.json", "stable/latest.json"]
    );
}

#[test]
fn init_refuses_a_branch_that_holds_other_files() {
    let world = today();
    world.init().expect("init");
    world
        .github
        .other_writer(BRANCH, &[("alpha/latest.json", b"{}")]);
    let said = refusal(world.init());
    assert!(said.contains("holds other files"), "{said}");
}

#[test]
fn a_dry_run_of_init_writes_nothing() {
    let world = today();
    let done = world
        .with_means(|means| {
            init(
                means,
                &format!("v{ALPHA_BEFORE}"),
                &format!("v{STABLE_BEFORE}"),
                true,
            )
        })
        .expect("the plan");
    assert!(matches!(done, Inited::Made(_)));
    assert_eq!(world.github.mutation_count(), 0);
    assert_eq!(world.github.branch_at(BRANCH), None);
}

// ---- offer ----

#[test]
fn an_offer_makes_one_commit_whose_parent_is_the_commit_the_plan_read() {
    let world = started();
    world.publish(GUARD).expect("publish");
    let before = world.github.branch_at(BRANCH).expect("the branch");
    let done = world.offer(GUARD).expect("offer");
    assert_eq!(done.plan.commit, before);
    let now = world.github.branch_at(BRANCH).expect("the branch");
    assert_ne!(now, before);
    assert_eq!(done.commit.as_deref(), Some(now.as_str()));
    // Exactly the calls of one move: a file, a tree, a commit, one ref update; no ref creation.
    let calls = world.github.mutations();
    assert_eq!(calls.get("branch update"), Some(&1), "{calls:?}");
    assert_eq!(
        calls.get("branch made"),
        Some(&1),
        "only the setup made it: {calls:?}"
    );
    let history = world.github.history(BRANCH);
    assert_eq!(history.len(), 2, "the root and one move");
    // The other channel's file is untouched.
    assert_eq!(
        history[0].get("stable/latest.json"),
        history[1].get("stable/latest.json")
    );
}

#[test]
fn a_release_that_is_kept_or_left_makes_no_git_call_at_all() {
    let world = started();
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    let before = world.github.mutations();
    let again = world.offer(GUARD).expect("the same release again");
    assert!(again
        .plan
        .moves
        .iter()
        .all(|(_, action)| *action == Action::Keep));
    assert_eq!(again.commit, None);
    assert_eq!(world.github.mutations(), before);
    // A release that is older than what the feed names is left, and nothing is written.
    world.freeze(Channel::Alpha).expect("freeze");
    world.publish(AFTER_GUARD).expect("publish");
    world.offer(AFTER_GUARD).expect("offer");
    let before = world.github.mutations();
    let left = world.offer(GUARD).expect("an older release run again");
    assert!(left.plan.moves.iter().all(
        |(_, action)| matches!(action, Action::Leave(later) if later.as_str() == AFTER_GUARD)
    ));
    assert_eq!(world.github.mutations(), before);
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(AFTER_GUARD)
    );
}

#[test]
fn an_offer_refuses_a_release_that_is_not_public_and_whole() {
    let world = started();
    // Not there at all.
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("there is no release"), "{said}");
    // A draft.
    world.publish(GUARD).expect("publish");
    world.github.remove(&format!("v{GUARD}"), "SHA256SUMS");
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("holds no SHA256SUMS"), "{said}");
    assert_eq!(world.github.mutations().get("branch update"), None);
}

#[test]
fn an_offer_refuses_sums_that_are_not_signed_by_the_update_key() {
    let world = started();
    world.publish(GUARD).expect("publish");
    let tag = format!("v{GUARD}");
    let mut sums = world.github.asset(&tag, "SHA256SUMS").expect("sums");
    sums.extend_from_slice(b"\n");
    world.github.put(&tag, "SHA256SUMS", sums);
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("SHA256SUMS.sig does not hold"), "{said}");
    assert_eq!(world.github.mutations().get("branch update"), None);
}

#[test]
fn an_offer_above_a_bridge_refuses_while_the_old_feed_is_not_frozen_and_goes_through_after() {
    let world = started();
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    world.publish(AFTER_GUARD).expect("publish");
    let said = refusal(world.offer(AFTER_GUARD));
    assert!(said.contains("feed-alpha is not frozen"), "{said}");
    world.freeze(Channel::Alpha).expect("freeze");
    world.offer(AFTER_GUARD).expect("now");
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(AFTER_GUARD)
    );
}

#[test]
fn a_release_at_or_below_a_bridge_may_not_declare_more_than_13_5() {
    let world = today();
    world.init().expect("init");
    // The publisher refuses such a document (same judge); the release is written as GitHub could
    // hold it, so that what the offer does with it is what is proved.
    cf_publish::testing::bridges::released(
        &world.github,
        GUARD,
        &cf_publish::testing::built_files_declaring(GUARD, Some("15.4")),
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("above 13.5"), "{said}");
    assert_eq!(world.github.mutations().get("branch update"), None);
}

#[test]
fn the_publisher_refuses_what_the_offer_refuses_about_the_minimum() {
    for (what, minimum, said) in [
        ("above the ceiling", Some("15.4"), "above 13.5"),
        (
            "none, from the bridge on",
            None,
            "declares no macOS minimum",
        ),
    ] {
        let world = today();
        world.init().expect("init");
        match minimum {
            Some(minimum) => world.declares(GUARD, minimum),
            None => world.declares_nothing(GUARD),
        }
        let writes = world.github.mutation_count();
        let refused = world.publish(GUARD).expect_err(what).to_string();
        assert!(refused.contains(said), "{what}: {refused}");
        assert_eq!(world.github.mutation_count(), writes, "{what}: wrote");
    }
}

#[test]
fn a_bridge_that_declares_nothing_is_refused_and_a_release_below_it_may() {
    let world = today();
    world.init().expect("init");
    cf_publish::testing::bridges::released(
        &world.github,
        GUARD,
        &cf_publish::testing::built_files_declaring(GUARD, None),
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("declares no macOS minimum"), "{said}");
}

#[test]
fn a_stable_is_offered_on_both_channels_and_only_once_both_old_feeds_are_frozen() {
    let world = started();
    for version in [GUARD, STABLE_GUARD] {
        world.publish(version).expect("publish");
        world.offer(version).expect("offer");
    }
    world.freeze(Channel::Stable).expect("freeze");
    world.publish(AFTER_STABLE_GUARD).expect("publish");
    // feed-alpha is not frozen: the stable serves Alpha too, so it waits.
    let said = refusal(world.offer(AFTER_STABLE_GUARD));
    assert!(said.contains("feed-alpha is not frozen"), "{said}");
    world.freeze(Channel::Alpha).expect("freeze");
    world.offer(AFTER_STABLE_GUARD).expect("offer");
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(AFTER_STABLE_GUARD)
    );
    assert_eq!(
        world.served_new(Channel::Stable).as_deref(),
        Some(AFTER_STABLE_GUARD)
    );
    assert_eq!(world.github.history(BRANCH).len(), 4, "one commit a move");
}

#[test]
fn the_ruleset_is_asked_for_and_without_it_nothing_is_written() {
    let world = started();
    world.publish(GUARD).expect("publish");
    world.github.protect(BRANCH, false);
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("is not protected"), "{said}");
    assert_eq!(world.github.mutations().get("branch update"), None);
}

#[test]
fn another_writer_between_the_plan_and_the_write_stops_the_offer_and_the_branch_is_theirs() {
    let world = started();
    world.publish(GUARD).expect("publish");
    let doc = latest_json(ALPHA_BEFORE, "notes");
    // At the call that makes the commit, another run moves the branch first.
    world.github.arm(
        "another run's commit",
        When::Call("--method POST repos/ngvoicu/consensflow/git/commits".to_string()),
        move |github| {
            github.other_writer(BRANCH, &[("README.md", doc.as_bytes())]);
        },
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("another run wrote"), "{said}");
    // Nothing of ours is on the branch, and its feeds are as they were.
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(ALPHA_BEFORE)
    );
}

#[test]
fn an_update_whose_answer_is_lost_but_took_effect_is_read_from_the_ref_and_is_done() {
    let world = started();
    world.publish(GUARD).expect("publish");
    world.github.fail_after(|args, _| {
        args.join(" ")
            .contains("--method PATCH repos/ngvoicu/consensflow/git/refs/heads/feeds")
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    world.offer(GUARD).expect("done, read from the ref");
    world.github.clear_fail();
    assert_eq!(world.served_new(Channel::Alpha).as_deref(), Some(GUARD));
    // Asked once: the ref showed the new commit.
    assert_eq!(world.github.mutations().get("branch update"), Some(&1));
}

#[test]
fn an_update_that_does_not_take_effect_is_asked_again_a_bounded_number_of_times() {
    let world = started();
    world.publish(GUARD).expect("publish");
    world.github.fail(|args, _| {
        args.join(" ")
            .contains("--method PATCH repos/ngvoicu/consensflow/git/refs/heads/feeds")
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    let said = refusal(world.offer(GUARD));
    world.github.clear_fail();
    assert!(
        said.contains("the feeds are as they were, both valid: run this again"),
        "{said}"
    );
    assert_eq!(
        world.github.mutations().get("branch update"),
        Some(&6),
        "one ask and five more"
    );
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(ALPHA_BEFORE)
    );
}

#[test]
fn an_update_whose_outcome_cannot_be_read_says_the_feed_is_the_old_or_the_new_and_to_run_again() {
    let world = started();
    world.publish(GUARD).expect("publish");
    let failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&failed);
    world.github.fail(move |args, _| {
        let call = args.join(" ");
        if call.contains("--method PATCH repos/ngvoicu/consensflow/git/refs/heads/feeds") {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            return Some("gh: Bad Gateway (HTTP 502)".to_string());
        }
        // From the failed update on, the ref cannot be read either.
        (seen.load(std::sync::atomic::Ordering::SeqCst)
            && call.contains("repos/ngvoicu/consensflow/git/ref/heads/feeds"))
        .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    let said = refusal(world.offer(GUARD));
    world.github.clear_fail();
    assert!(
        said.contains("the feeds serve the earlier or the new release, both valid: run this again"),
        "{said}"
    );
    // One run afterwards finishes it.
    world.offer(GUARD).expect("run again");
    assert_eq!(world.served_new(Channel::Alpha).as_deref(), Some(GUARD));
}

#[test]
fn a_dry_run_with_a_built_latest_json_reads_only_and_refuses_what_a_tag_would_be_refused_for() {
    let world = started();
    world.declares(GUARD, "15.4");
    let (writes, reads) = (world.github.mutation_count(), world.github.requests().len());
    let built = world.latest(GUARD);
    let said = refusal(world.with_means(|means| {
        offer(
            means,
            &format!("v{GUARD}"),
            &Source::Built(built.as_bytes()),
            true,
        )
    }));
    assert!(said.contains("above 13.5"), "{said}");
    assert_eq!(world.github.mutation_count(), writes);
    assert_eq!(
        world.github.requests().len(),
        reads,
        "no public address is read"
    );
    // A good one is planned and writes nothing.
    let good = cf_publish::testing::built_files_declaring(GUARD, Some("13.5")).text("latest.json");
    let planned = world
        .with_means(|means| {
            offer(
                means,
                &format!("v{GUARD}"),
                &Source::Built(good.as_bytes()),
                true,
            )
        })
        .expect("the plan");
    assert_eq!(planned.plan.writes(), [Channel::Alpha]);
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_forced_update_is_never_asked_for_so_another_writers_commit_is_never_lost() {
    let world = started();
    world.publish(GUARD).expect("publish");
    // Another run writes between the plan and the write, and the ruleset is gone meanwhile: only
    // an update that is not forced still refuses to take their commit away.
    world.github.arm(
        "another run's commit and the ruleset gone",
        When::Call("--method POST repos/ngvoicu/consensflow/git/commits".to_string()),
        |github| {
            github.other_writer(BRANCH, &[("README.md", b"another run was here\n")]);
            github.protect(BRANCH, false);
        },
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("another run wrote"), "{said}");
    let history = world.github.history(BRANCH);
    assert_eq!(
        history.last().unwrap().get("README.md").map(Vec::as_slice),
        Some(b"another run was here\n".as_slice()),
        "their commit is still the branch's head"
    );
}

#[test]
fn a_commit_is_made_on_the_commit_the_plan_read_not_on_what_the_branch_is_at_when_it_is_written() {
    let world = started();
    world.publish(GUARD).expect("publish");
    // Another run moves the branch while this one makes its tree, before it makes its commit.
    world.github.arm(
        "another run's commit",
        When::Call("--method POST repos/ngvoicu/consensflow/git/trees".to_string()),
        |github| {
            github.other_writer(BRANCH, &[("README.md", b"another run was here\n")]);
        },
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("another run wrote"), "{said}");
    assert_eq!(
        world.served_new(Channel::Alpha).as_deref(),
        Some(ALPHA_BEFORE)
    );
}

// ---- the one signature the maintenance release may lack (T-2173, 31) ----

mod the_release_cut_from_a_tree_that_signs_no_sums {
    use super::*;
    use cf_publish::testing::bridges::today_with;
    use cf_publish::testing::{
        built_files_declaring, installer_name, portable_name, published_assets,
        rule_unsigned_stable, Spec,
    };

    /// A world whose Stable bridge is cut from a tree that signs no sums, and its release as such a
    /// tree publishes it: every file and the sums, and no signature of them.
    fn world_with(edit: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> World {
        let world = today_with(rule_unsigned_stable());
        world.declares(AFTER_GUARD, "15.4");
        world.init().expect("init");
        let files = published_assets(&built_files_declaring(STABLE_GUARD, Some("13.5")));
        let mut assets: Vec<(String, Vec<u8>)> = files
            .iter()
            .filter(|(name, _)| *name != "SHA256SUMS.sig")
            .map(|(name, data)| (name.to_string(), data.to_vec()))
            .collect();
        edit(&mut assets);
        world
            .github
            .release(&format!("v{STABLE_GUARD}"), Spec::new().assets(assets));
        world
    }

    #[test]
    fn is_offered_without_the_signature_of_its_sums() {
        let world = world_with(|_| {});
        world.offer(STABLE_GUARD).expect("offered");
    }

    #[test]
    fn is_refused_with_a_signature_of_its_sums_that_does_not_hold() {
        let world = world_with(|assets| {
            assets.push(("SHA256SUMS.sig".to_string(), b"not a signature".to_vec()));
        });
        let said = world
            .offer(STABLE_GUARD)
            .expect_err("a present signature is checked");
        assert!(
            said.to_string().contains("SHA256SUMS.sig does not hold"),
            "{said}"
        );
    }

    #[test]
    fn is_refused_with_a_file_that_is_no_file_of_the_release() {
        let world = world_with(|assets| {
            assets.push(("extra.txt".to_string(), b"nobody built this".to_vec()));
        });
        let said = world
            .offer(STABLE_GUARD)
            .expect_err("a stray asset is refused");
        assert!(
            said.to_string()
                .contains("extra.txt, which is no file of it"),
            "{said}"
        );
    }

    #[test]
    fn is_refused_when_a_file_is_not_the_one_its_sums_list() {
        let world = world_with(|assets| {
            for (name, data) in assets.iter_mut() {
                if *name == portable_name(STABLE_GUARD) || *name == installer_name(STABLE_GUARD) {
                    *data = b"inert text".to_vec();
                }
            }
        });
        let said = refusal(world.offer(STABLE_GUARD));
        assert!(said.contains("is not the file SHA256SUMS lists"), "{said}");
    }

    #[test]
    fn is_refused_without_its_sums_at_all() {
        let world = world_with(|assets| assets.retain(|(name, _)| name != "SHA256SUMS"));
        let said = refusal(world.offer(STABLE_GUARD));
        assert!(said.contains("holds no SHA256SUMS"), "{said}");
    }
}
