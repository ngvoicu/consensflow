//! A proof's expectations come only from what the run planned, built and verified: nothing it
//! reads over the network while it proves chooses what is checked (T-2244's finding 43, and the
//! same fault looked for in every other proof). `release publish`'s cases, the real command
//! among them, are in `release_steps`.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::{
    archive_bytes, archive_name, latest_json, with_archive_url, Served, ALPHA_BEFORE, BRIDGE,
    DOWNLOADS, GUARD,
};
use cf_publish::version::Channel;

fn refusal(result: Result<impl std::fmt::Debug, cf_publish::failure::Failure>) -> String {
    result.expect_err("a refusal").to_string()
}

fn other_bytes(version: &str) -> Vec<u8> {
    let mut other = archive_bytes(version);
    let last = other.len() - 1;
    other[last] ^= 1;
    other
}

/// A world whose release `GUARD` is published and ready to be offered.
fn published() -> World {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world
}

/// Makes `change` at the first call that has `trigger` in it, after its effect.
fn after_the_call(world: &World, trigger: &'static str, change: impl Fn() + Send + 'static) {
    let mut done = false;
    world.github.fail_after(move |args, _| {
        if !done && args.join(" ").contains(trigger) {
            done = true;
            change();
        }
        None
    });
}

#[test]
fn an_offer_holds_its_release_to_the_archive_its_plan_verified_not_to_what_is_listed_later() {
    let world = published();
    let (tag, name) = (format!("v{GUARD}"), archive_name(GUARD));
    let handle = world.github.handle();
    let (moved_tag, moved_name) = (tag.clone(), name.clone());
    // The archive replaced right after the feed is written, and served as listed.
    after_the_call(
        &world,
        "--method PATCH repos/ngvoicu/consensflow/git/refs",
        move || {
            handle.put(&moved_tag, &moved_name, other_bytes(GUARD));
        },
    );
    let said = refusal(world.offer(GUARD));
    assert!(said.contains(&name), "{said}");
}

#[test]
fn an_offer_holds_the_feeds_it_wrote_to_the_document_it_planned() {
    let world = published();
    let handle = world.github.handle();
    // Another writer moves the feed to a later release after the move.
    let later = world.latest(cf_publish::testing::AFTER_GUARD).into_bytes();
    world
        .publish(cf_publish::testing::AFTER_GUARD)
        .expect("publish");
    // While the proof reads the archive, after the feeds were read: another writer moves the
    // feed on to a later release.
    let mut done = false;
    world.github.fail_reads(move |path, _| {
        if !done && path.ends_with(".app.tar.gz") {
            done = true;
            handle.other_writer(BRANCH, &[("alpha/latest.json", later.as_slice())]);
        }
        None
    });
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("alpha/latest.json"), "{said}");
}

#[test]
fn a_freeze_holds_the_old_feed_to_the_bridge_it_planned_not_to_whatever_it_then_names() {
    let world = published();
    world.offer(GUARD).expect("offer");
    let handle = world.github.handle();
    // The earlier release's document put back after the closing rename: a state the invariant
    // takes, and not the one this freeze made.
    let earlier = world
        .github
        .asset("feed-alpha", "latest.json")
        .expect("a document");
    after_the_call(
        &world,
        "release delete-asset --repo ngvoicu/consensflow feed-alpha latest.previous.json",
        move || {
            handle.put("feed-alpha", "latest.json", &earlier);
        },
    );
    let said = refusal(world.freeze(Channel::Alpha));
    assert!(said.contains("feed-alpha"), "{said}");
}

#[test]
fn an_init_holds_its_sources_to_the_archives_it_verified() {
    let world = today();
    let tag = format!("v{ALPHA_BEFORE}");
    let name = archive_name(ALPHA_BEFORE);
    let handle = world.github.handle();
    let (moved_tag, moved_name) = (tag, name.clone());
    after_the_call(
        &world,
        "--method POST repos/ngvoicu/consensflow/git/refs",
        move || {
            handle.put(&moved_tag, &moved_name, other_bytes(ALPHA_BEFORE));
        },
    );
    let said = refusal(world.init());
    assert!(said.contains(&name), "{said}");
}

/// The document a feed serves names another release's archive: it does not choose what is
/// downloaded, and the proof says it names an archive that is not its release's. `update-alpha`
/// is held by no new feed, so only the proof looks at what its document names.
#[test]
fn a_feeds_document_does_not_choose_the_archive_that_is_proved() {
    let world = published();
    world.offer(GUARD).expect("offer");
    let tag = format!("v{BRIDGE}");
    let other = format!("{DOWNLOADS}/v{ALPHA_BEFORE}/{}", archive_name(ALPHA_BEFORE));
    // The release's document and the old feed both name it, a consistent state; the release's
    // own archive downloads as nothing.
    let latest = with_archive_url(&latest_json(BRIDGE, "notes"), &other);
    world.github.put(&tag, "latest.json", &latest);
    world.github.put("update-alpha", "latest.json", &latest);
    world.github.serve(
        &format!("/{tag}/{}", archive_name(BRIDGE)),
        Served::Status(503),
    );
    let said = refusal(world.prove(None));
    assert!(said.contains(&other), "{said}");
}

/// A retained release's document naming another file of its release is refused, even where that
/// file verifies: the file a proof holds is the release's own archive.
#[test]
fn a_retained_document_does_not_choose_which_file_of_its_release_is_verified() {
    let world = today();
    let tag = format!("v{ALPHA_BEFORE}");
    let other = format!("ConsensFlow_{ALPHA_BEFORE}_other.app.tar.gz");
    world
        .github
        .set_asset(&tag, &other, archive_bytes(ALPHA_BEFORE));
    world.github.set_asset(
        &tag,
        &format!("{other}.sig"),
        cf_publish::testing::signing::sign(&archive_bytes(ALPHA_BEFORE), &other),
    );
    let named = with_archive_url(
        &latest_json(ALPHA_BEFORE, "notes"),
        &format!("{DOWNLOADS}/{tag}/{other}"),
    );
    let signed = named.replace(
        &cf_publish::testing::archive_signature(ALPHA_BEFORE),
        &cf_publish::testing::signing::sign(&archive_bytes(ALPHA_BEFORE), &other),
    );
    world.github.put(&tag, "latest.json", &signed);
    world.github.put("feed-alpha", "latest.json", &signed);
    world
        .github
        .put(&tag, &archive_name(ALPHA_BEFORE), b"not an archive");
    let writes = world.github.mutation_count();
    let said = refusal(world.init());
    assert!(
        said.contains(&other) && said.contains("not the archive of that release"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

/// The identities are read again after the public reads, also where the run's own expectation is
/// what is compared: a public that goes on serving the verified bytes hides no replacement.
#[test]
fn an_archive_replaced_while_the_public_still_serves_the_verified_bytes_fails_the_offer() {
    let world = published();
    let (tag, name) = (format!("v{GUARD}"), archive_name(GUARD));
    world.github.serve(
        &format!("/{tag}/{name}"),
        Served::Body(archive_bytes(GUARD)),
    );
    let handle = world.github.handle();
    let (moved_tag, moved_name) = (tag, name.clone());
    let mut done = false;
    world.github.fail_reads(move |path, _| {
        if !done && path.ends_with(&moved_name) {
            done = true;
            handle.put(&moved_tag, &moved_name, other_bytes(GUARD));
        }
        None
    });
    let said = refusal(world.offer(GUARD));
    assert!(said.contains(&name), "{said}");
}
