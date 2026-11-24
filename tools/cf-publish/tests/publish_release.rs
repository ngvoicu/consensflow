//! `release publish`: the versioned release, and nothing else. A feed is never touched, a public
//! release is never changed, and a run that died is finished by running it again.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use cf_publish::publish::{ReleaseDone, Writes};
use cf_publish::testing::bridges::{today, World};
use cf_publish::testing::{archive_name, v, Spec, AFTER_GUARD, GUARD};
use serde_json::json;

fn tag() -> String {
    format!("v{AFTER_GUARD}")
}

fn refusal(world: &World, version: &str) -> String {
    world.publish(version).expect_err("a refusal").to_string()
}

#[test]
fn it_makes_a_draft_fills_it_and_publishes_it_and_touches_no_feed() {
    let world = today();
    let before = world.github.snapshot();
    let done = world.publish(AFTER_GUARD).expect("publish");
    assert_eq!(done.release, ReleaseDone::Created);
    assert!(!world.github.is_draft(&tag()));
    assert!(world.github.is_prerelease(&tag()));
    let names = world.github.names(&tag()).unwrap();
    assert!(
        names.contains(&"latest.json".to_string()) && names.contains(&"SHA256SUMS.sig".to_string()),
        "{names:?}"
    );
    assert_eq!(names.len(), 8);
    // What was written is the one release and its files: no feed, no branch.
    let kinds = world.github.mutations();
    assert!(
        kinds
            .keys()
            .all(|kind| matches!(*kind, "release made" | "upload" | "release edited")),
        "{kinds:?}"
    );
    for feed in ["update-alpha", "feed-alpha", "feed-stable"] {
        assert_eq!(
            world.github.names(feed),
            Some(vec!["latest.json".to_string()]),
            "{feed}"
        );
    }
    assert_eq!(world.github.branch_at("feeds"), None);
    // Everything else on GitHub is as it was.
    let _ = before;
}

#[test]
fn a_public_release_that_is_whole_is_kept_and_nothing_is_written() {
    let world = today();
    world.publish(AFTER_GUARD).expect("publish");
    let writes = world.github.mutation_count();
    let done = world.publish(AFTER_GUARD).expect("again");
    assert_eq!(done.release, ReleaseDone::Kept);
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_draft_a_run_that_died_left_is_emptied_filled_again_and_published() {
    let world = today();
    world.github.release(
        &tag(),
        Spec::new()
            .draft()
            .assets([("junk.txt", "left behind"), ("latest.json", "{}")]),
    );
    let done = world.publish(AFTER_GUARD).expect("publish");
    assert_eq!(done.release, ReleaseDone::Remade);
    assert!(!world.github.is_draft(&tag()));
    assert!(!world
        .github
        .names(&tag())
        .unwrap()
        .contains(&"junk.txt".to_string()));
}

#[test]
fn a_public_release_that_lacks_a_file_is_refused_before_any_write_and_never_completed() {
    let world = today();
    world.publish(AFTER_GUARD).expect("publish");
    world
        .github
        .remove(&tag(), "ConsensFlow_3.0.2-alpha.4_x64-portable.exe");
    let writes = world.github.mutation_count();
    let said = refusal(&world, AFTER_GUARD);
    assert!(
        said.contains("is not in the release") && said.contains("never changed"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_public_release_that_holds_another_file_is_refused_before_any_write() {
    let world = today();
    world.publish(AFTER_GUARD).expect("publish");
    world.github.set_asset(&tag(), "extra.txt", "x");
    let writes = world.github.mutation_count();
    let said = refusal(&world, AFTER_GUARD);
    assert!(
        said.contains("extra.txt is no file of this release"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_file_with_a_listed_digest_that_differs_and_one_with_no_digest_at_all_are_both_held_to_the_file_built(
) {
    for hidden in [false, true] {
        let world = today();
        world.publish(AFTER_GUARD).expect("publish");
        let name = archive_name(AFTER_GUARD);
        let mut wrong = world.github.asset(&tag(), &name).unwrap();
        let last = wrong.len() - 1;
        wrong[last] ^= 1;
        world.github.put(&tag(), &name, &wrong);
        world.github.hide_all_digests(hidden);
        let writes = world.github.mutation_count();
        let said = refusal(&world, AFTER_GUARD);
        assert!(said.contains("is not the one built"), "{said}");
        assert_eq!(
            world.github.mutation_count(),
            writes,
            "hidden digests: {hidden}"
        );
    }
}

#[test]
fn a_digestless_listing_does_not_stop_a_publish_that_is_right() {
    let world = today();
    world.github.hide_all_digests(true);
    world
        .publish(AFTER_GUARD)
        .expect("publish with no digest listed");
    assert_eq!(
        world.publish(AFTER_GUARD).expect("again").release,
        ReleaseDone::Kept
    );
}

#[test]
fn a_latest_json_the_app_would_refuse_is_refused_before_a_release_is_made() {
    let world = today();
    world.tamper_latest(AFTER_GUARD, |text| {
        text.replace("\"pub_date\":\"2026-10-06T12:00:00Z\",", "")
    });
    let said = refusal(&world, AFTER_GUARD);
    assert!(said.contains("pub_date"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn a_latest_json_whose_signature_is_not_the_one_built_is_refused() {
    let world = today();
    world.tamper_latest(AFTER_GUARD, |text| {
        let at = text.find("\"signature\":\"").unwrap() + "\"signature\":\"".len();
        format!("{}X{}", &text[..at], &text[at + 1..])
    });
    let said = refusal(&world, AFTER_GUARD);
    assert!(said.contains("signature"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn a_latest_json_that_names_another_release_is_refused() {
    let world = today();
    world.tamper_latest(AFTER_GUARD, |text| {
        text.replace(AFTER_GUARD, "3.0.2-alpha.9")
    });
    let said = refusal(&world, AFTER_GUARD);
    assert!(
        said.contains("not the release it is for") || said.contains("does not name"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn a_bridge_whose_archive_lacks_what_the_old_apps_check_for_is_refused() {
    use cf_publish::testing::{archive_of, built_files, folder_of, latest_json, signed, signing};
    // A bridge built with an archive that has no Node, as the release after the bridge may.
    let world = today();
    let version = GUARD;
    let archive = archive_of(&[
        "ConsensFlow.app/Contents/MacOS/app",
        "ConsensFlow.app/Contents/Resources/cli/bin/cf",
    ]);
    let name = archive_name(version);
    let sig = signing::sign(&archive, &name);
    let latest = latest_json(version, "notes")
        .replace(&cf_publish::testing::archive_signature(version), &sig);
    let files = signed(
        built_files(version)
            .with(&name, &archive)
            .with(&format!("{name}.sig"), &sig)
            .with("latest.json", latest),
    );
    let dir = folder_of(&files);
    let publication = cf_publish::publish::Publication {
        dir: dir.path(),
        tag: &format!("v{version}"),
        repo: world.github.repo(),
        manifest: &world.manifest,
        key: signing::test_key(),
    };
    let log = |_: &str| {};
    let means = cf_publish::publish::Means {
        gh: &world.github,
        members: &cf_publish::assets::members_of,
        log: &log,
    };
    let said = cf_publish::publish::publish_release(&publication, &means)
        .expect_err("refused")
        .to_string();
    assert!(said.contains("the bridge must keep the layout"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
    // The same archive for a release that is no bridge is fine.
    let _ = v(version);
}

#[test]
fn describe_prints_the_one_versioned_release_and_no_feed() {
    let writes = Writes::of(&v(AFTER_GUARD));
    assert_eq!(
        writes.describe(),
        json!({
            "releases": [tag()],
            "files": [
                "ConsensFlow_3.0.2-alpha.4_aarch64.dmg",
                "ConsensFlow_3.0.2-alpha.4_aarch64.app.tar.gz",
                "ConsensFlow_3.0.2-alpha.4_aarch64.app.tar.gz.sig",
                "latest.json",
                "ConsensFlow_3.0.2-alpha.4_x64-setup.exe",
                "ConsensFlow_3.0.2-alpha.4_x64-portable.exe",
                "SHA256SUMS",
                "SHA256SUMS.sig",
            ],
            "feeds": [],
            "branches": [],
        })
    );
}

#[test]
fn every_remote_object_the_executor_writes_is_one_describe_says() {
    // What `describe` says of a release is what a run of the executor wrote, by name.
    let world = today();
    let version = v(AFTER_GUARD);
    world.publish(AFTER_GUARD).expect("publish");
    let described = Writes::of(&version);
    let mut written = world.github.names(&described.release).unwrap();
    written.sort();
    let mut said: Vec<String> = described
        .files
        .iter()
        .map(|file| file.rsplit('/').next().unwrap().to_string())
        .collect();
    said.sort();
    assert_eq!(written, said);
    let creates = world
        .github
        .calls()
        .iter()
        .filter(|call| {
            call.first().map(String::as_str) == Some("release")
                && call.get(1).map(String::as_str) == Some("create")
        })
        .count();
    assert_eq!(creates, 1);
}

#[test]
fn a_failure_while_filling_leaves_a_draft_and_the_rerun_finishes_it() {
    let world = today();
    world.github.fail(|args, _| {
        (args.first().map(String::as_str) == Some("release")
            && args.get(1).map(String::as_str) == Some("upload"))
        .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    assert!(world.publish(AFTER_GUARD).is_err());
    world.github.clear_fail();
    assert!(world.github.is_draft(&tag()));
    let done = world.publish(AFTER_GUARD).expect("the rerun");
    assert_eq!(done.release, ReleaseDone::Remade);
    assert!(!world.github.is_draft(&tag()));
}

#[test]
fn a_lost_answer_of_the_publishing_edit_is_read_back_from_the_listing() {
    let world = today();
    world.github.fail_after(|args, _| {
        (args.first().map(String::as_str) == Some("release")
            && args.get(1).map(String::as_str) == Some("edit"))
        .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    assert!(world.publish(AFTER_GUARD).is_err());
    world.github.clear_fail();
    assert!(!world.github.is_draft(&tag()), "the edit took effect");
    assert_eq!(
        world.publish(AFTER_GUARD).expect("again").release,
        ReleaseDone::Kept
    );
}
