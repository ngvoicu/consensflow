//! How a decision reads, and what the proof holds: bytes by identity through the API alone, the
//! listing that shows drafts, and the five public addresses read as an app reads them.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use cf_publish::digest::sha256_hex;
use cf_publish::offer::{offer, Source};
use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::{
    archive_name, latest_json, v, Event, Spec, AFTER_GUARD, ALPHA_BEFORE, GUARD, STABLE_BEFORE,
};
use cf_publish::version::Channel;

fn raw(path: &str) -> String {
    format!("/ngvoicu/consensflow/refs/heads/{BRANCH}/{path}")
}

/// A world past its setup, with the bridge published (and not yet offered).
fn started() -> World {
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.init().expect("init");
    world.publish(GUARD).expect("publish the bridge");
    world
}

fn public_reads(world: &World) -> usize {
    world
        .github
        .events()
        .iter()
        .filter(|event| matches!(event, Event::Public(_)))
        .count()
}

#[test]
fn a_file_that_is_not_text_reads_byte_for_byte_by_its_id_with_or_without_a_listed_digest() {
    let world = today();
    // Every byte value, as a binary archive holds them: a lossy text decoding changes the length.
    let bytes: Vec<u8> = (0..4_000u32).map(|n| (n % 256) as u8).collect();
    world
        .github
        .release("v9.9.9", Spec::new().assets([("x.bin", bytes.clone())]));
    for hidden in [false, true] {
        world.github.hide_all_digests(hidden);
        world.with_means(|means| {
            let releases = means.api.releases().expect("listing");
            let asset = releases
                .of("v9.9.9")
                .unwrap()
                .expect("there")
                .asset("x.bin")
                .unwrap()
                .clone();
            assert_eq!(asset.digest.is_none(), hidden);
            assert_eq!(means.api.bytes(&asset).expect("read by id"), bytes);
            assert_eq!(
                means.api.identity(&asset).expect("identity"),
                sha256_hex(&bytes)
            );
        });
    }
}

#[test]
fn a_blob_of_the_branch_is_held_to_its_id() {
    let world = started();
    world.with_means(|means| {
        let commit = means.api.branch(BRANCH).unwrap().expect("the branch");
        let (tree, parents) = means.api.commit(&commit).unwrap();
        assert!(parents.is_empty(), "the root commit has no parent");
        let files = means.api.tree(&tree).unwrap();
        let id = files.get("alpha/latest.json").expect("the alpha feed");
        assert_eq!(
            means.api.blob(id).unwrap(),
            world.new_feed(Channel::Alpha).unwrap()
        );
        // A blob that does not hash to the id it is asked for under is refused.
        world.github.corrupt_blob(id, b"{}");
        let refused = means
            .api
            .blob(id)
            .expect_err("bytes that are not the blob's");
        assert!(refused.message().contains("do not hash"), "{refused}");
    });
}

#[test]
fn the_plan_of_a_refused_offer_writes_nothing_and_reads_no_public_address() {
    let world = started();
    // The bridge is offered; the release after it is refused: the old feed is not frozen.
    world.offer(GUARD).expect("offer the bridge");
    world.publish(AFTER_GUARD).expect("publish");
    let (before_mutations, before_reads) = (world.github.mutation_count(), public_reads(&world));
    let refused = world
        .offer(AFTER_GUARD)
        .expect_err("the old feed is not frozen");
    assert!(refused.message().contains("is not frozen"), "{refused}");
    assert_eq!(world.github.mutation_count(), before_mutations);
    assert_eq!(public_reads(&world), before_reads);
}

#[test]
fn the_plan_of_an_offer_that_goes_through_reads_the_api_alone() {
    let world = started();
    let (before_mutations, before_reads) = (world.github.mutation_count(), public_reads(&world));
    let planned = world
        .with_means(|means| offer(means, &format!("v{GUARD}"), &Source::Published, true, false))
        .expect("a dry run");
    assert_eq!(planned.plan.writes(), [Channel::Alpha]);
    assert_eq!(world.github.mutation_count(), before_mutations);
    assert_eq!(public_reads(&world), before_reads);
}

#[test]
fn a_wrong_archive_behind_a_correct_public_copy_is_refused_before_anything_is_written() {
    let world = started();
    let tag = format!("v{GUARD}");
    let name = archive_name(GUARD);
    let right = world.github.asset(&tag, &name).expect("the archive");
    let mut wrong = right.clone();
    let last = wrong.len() - 1;
    wrong[last] ^= 0xff;
    assert_eq!(wrong.len(), right.len());
    world.github.put(&tag, &name, &wrong);
    // The public download still serves the bytes that were right.
    world.github.serve(
        &format!("/{tag}/{name}"),
        cf_publish::testing::Served::Body(right),
    );
    let (before_mutations, before_reads) = (world.github.mutation_count(), public_reads(&world));
    let refused = world
        .offer(GUARD)
        .expect_err("the archive on the API is not the signed one");
    assert!(
        refused.message().contains("does not verify")
            || refused.message().contains("is not the file"),
        "{refused}"
    );
    assert_eq!(world.github.mutation_count(), before_mutations);
    assert_eq!(public_reads(&world), before_reads);
}

#[test]
fn a_public_old_feed_that_serves_a_later_release_fails_the_proof() {
    let world = started();
    world.offer(GUARD).expect("offer");
    world.freeze(Channel::Alpha).expect("freeze");
    world.prove(Some(GUARD)).expect("proved");
    // The public address of the frozen feed now serves a later release, with a normal-looking document.
    world
        .github
        .serve("/feed-alpha/latest.json", latest_json(AFTER_GUARD, "notes"));
    let failed = world
        .prove(None)
        .expect_err("the public serves another file than the API holds");
    let text = failed.message();
    assert!(
        text.contains("/feed-alpha/latest.json") && text.contains(AFTER_GUARD),
        "{text}"
    );
}

#[test]
fn a_new_feed_that_names_a_later_version_with_other_bytes_than_that_release_fails_the_state() {
    let world = started();
    world.offer(GUARD).expect("offer");
    // A document that names a release nobody published.
    world.github.other_writer(
        BRANCH,
        &[(
            "alpha/latest.json",
            latest_json("3.0.2-alpha.9", "notes").as_bytes(),
        )],
    );
    let broken = world.broken().expect("read");
    assert!(
        broken
            .iter()
            .any(|problem| problem.contains("3.0.2-alpha.9")
                && problem.contains("not a public release")),
        "{broken:?}"
    );
    // A document that names a published release, with other bytes than that release's.
    let altered = world
        .latest(GUARD)
        .replace("\"notes\":\"notes\"", "\"notes\":\"other\"");
    assert_ne!(altered, world.latest(GUARD));
    world
        .github
        .other_writer(BRANCH, &[("alpha/latest.json", altered.as_bytes())]);
    let broken = world.broken().expect("read");
    assert!(
        broken
            .iter()
            .any(|problem| problem.contains("another file by that name")),
        "{broken:?}"
    );
    assert!(world.prove(None).is_err(), "and nothing is proved");
}

#[test]
fn a_404_on_either_new_endpoint_fails_the_proof_and_so_every_operation() {
    for channel in Channel::ALL {
        let world = started();
        let path = world.manifest.path(channel).to_string();
        world.github.serve(&raw(&path), 404u16);
        let failed = world.prove(None).expect_err("a 404 on a new endpoint");
        assert!(failed.message().contains(&path), "{failed}");
        // An operation ends with the proof: it fails too, though it wrote what it was asked to.
        let offered = world
            .offer(GUARD)
            .expect_err("the proof after the offer fails");
        assert!(offered.message().contains(&path), "{offered}");
    }
}

#[test]
fn a_raw_endpoint_that_serves_the_earlier_file_for_a_while_is_waited_for_and_then_proved() {
    let world = started();
    world.github.raw_lag(1);
    // The first reads of each address (plain and gzip) serve the earlier file; the patience of the
    // tests is two reads, so the proof reaches the new one.
    world
        .offer(GUARD)
        .expect("offered and proved past a cache that lagged one read");
    // For good, it is a failure that names the address, what it served and what the API holds.
    let world = started();
    world.github.raw_lag(1_000);
    world
        .offer(GUARD)
        .expect_err("an endpoint that never catches up");
}

#[test]
fn the_listing_is_read_page_by_page_drafts_included() {
    let world = today();
    world
        .github
        .release("v9.0.0", Spec::new().draft().assets([("a", "x")]));
    world.github.page_size(2);
    world.with_means(|means| {
        let releases = means.api.releases().expect("every page");
        assert!(releases.all.len() >= 8, "{}", releases.all.len());
        let draft = releases
            .of("v9.0.0")
            .unwrap()
            .expect("a draft is in the listing");
        assert!(draft.draft);
        assert!(releases.public("v9.0.0").unwrap().is_none());
    });
}

#[test]
fn a_listing_that_fails_is_an_error_and_never_an_absent_release() {
    let world = today();
    world.github.page_size(2);
    world.github.fail_page(2);
    world.with_means(|means| assert!(means.api.releases().is_err()));
    // A publish asked while the listing fails makes no release.
    let failed = world.publish(GUARD).expect_err("the listing fails");
    assert!(failed.message().contains("listing"), "{failed}");
    assert_eq!(world.github.mutation_count(), 0);
    assert!(!world.github.has(&format!("v{GUARD}")));
}

#[test]
fn two_releases_of_one_tag_in_the_listing_decide_nothing() {
    let world = today();
    let bridge_tag = format!("v{GUARD}");
    world.github.release(&bridge_tag, Spec::new().draft());
    world.with_means(|means| {
        let mut releases = means.api.releases().unwrap();
        let twin = releases.all[0].clone();
        let mut again = twin.clone();
        again.id += 1;
        releases.all.push(again);
        assert!(releases.of(&twin.tag).is_err());
    });
    let _ = (v(GUARD), ALPHA_BEFORE, STABLE_BEFORE);
}

// ---- a proof that cannot pass on other bytes (T-2173, 26) ----

#[test]
fn each_encoding_is_asked_for_exactly_and_a_host_that_varies_on_the_header_is_caught() {
    let world = started();
    let path = raw("alpha/latest.json");
    // A host that serves the older document to an exact `gzip` and the current one to the rest
    // (the real raw host varies on Accept-Encoding).
    world
        .github
        .serve_to_encoding(&path, "gzip", latest_json(ALPHA_BEFORE, "notes"));
    let said = world
        .offer(GUARD)
        .expect_err("the exact gzip request is served the older document");
    assert!(
        said.message().contains("(gzip)") && said.message().contains(&path),
        "{said}"
    );
    let asked: Vec<Option<String>> = world.github.encodings();
    assert!(asked.contains(&Some("gzip".to_string())), "{asked:?}");
    assert!(asked.contains(&Some("identity".to_string())), "{asked:?}");
    assert!(
        asked
            .iter()
            .flatten()
            .all(|header| header == "gzip" || header == "identity"),
        "no other list of encodings is sent: {asked:?}"
    );
}

#[test]
fn a_state_that_moves_during_the_proof_is_proved_again_and_not_certified_on_the_old_one() {
    let world = started();
    world.offer(GUARD).expect("offer");
    world.freeze(Channel::Alpha).expect("freeze");
    world.publish(AFTER_GUARD).expect("publish");
    let old = world.latest(GUARD);
    let next = world.latest(AFTER_GUARD);
    // The public address keeps serving the document it served, as a cache does.
    world.github.serve(&raw("alpha/latest.json"), old);
    let handle = world.github.handle();
    let moved = std::sync::atomic::AtomicBool::new(false);
    world.github.fail_reads(move |path, _| {
        if path.ends_with("alpha/latest.json")
            && !moved.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            // Another run offers the next release, a valid fast-forward, during the first read.
            handle.other_writer(BRANCH, &[("alpha/latest.json", next.as_bytes())]);
        }
        None
    });
    let said = world
        .prove(None)
        .expect_err("what the public serves is not what the API holds now");
    assert!(said.message().contains("alpha/latest.json"), "{said}");
}
