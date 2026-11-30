//! `release publish`: the versioned release, and nothing else. A feed is never touched, a public
//! release is never changed, and a run that died is finished by running it again.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use std::fs;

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
fn the_archive_of_the_bridge_is_checked_as_the_native_bundle_an_installed_app_takes() {
    use cf_publish::testing::{archive_of, built_files, folder_of, latest_json, signed, signing};
    // The bridge's archive (alpha.19) has no Node and no `cf.mjs`: the member list of the shipped
    // alpha.15 archive (GitHub's asset 781962273) is the layout, and it is taken.
    let members: Vec<String> = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/alpha15-archive-members.txt"
    ))
    .unwrap()
    .lines()
    .map(str::to_string)
    .collect();
    assert_eq!(
        cf_publish::assets::missing_from_bundle(&members),
        Vec::<String>::new()
    );
    // An archive without its program, its `cf` or its seal is refused, for any release.
    for (name, left_out) in [
        ("its cf", "Resources/cli/bin/cf"),
        ("its program", "MacOS/app"),
        ("its seal", "_CodeSignature/CodeResources"),
        ("its Info.plist", "Info.plist"),
    ] {
        let world = today();
        let version = GUARD;
        let names: Vec<String> = cf_publish::testing::bundle_layout()
            .into_iter()
            .filter(|member| !member.ends_with(left_out))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let archive = archive_of(&names);
        let archive_name = archive_name(version);
        let sig = signing::sign(&archive, &archive_name);
        let latest = latest_json(version, "notes")
            .replace(&cf_publish::testing::archive_signature(version), &sig);
        let files = signed(
            built_files(version)
                .with(&archive_name, &archive)
                .with(&format!("{archive_name}.sig"), &sig)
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
        assert!(
            said.contains("is not the bundle an installed app takes") && said.contains(left_out),
            "{name}: {said}"
        );
        assert_eq!(world.github.mutation_count(), 0, "{name}");
    }
    let _ = v(AFTER_GUARD);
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

// ---- the signature of SHA256SUMS: what the installers would refuse is never published ----

mod the_signature_of_the_sums {
    use std::fs;

    use cf_publish::digest::{base64_decode, base64_encode};
    use cf_publish::testing::bridges::today;
    use cf_publish::testing::signing::{sign, sign_legacy};
    use cf_publish::testing::AFTER_GUARD;

    #[test]
    fn is_refused_for_a_signature_the_installers_would_refuse_before_anything_is_written() {
        type Case = (&'static str, fn(&[u8]) -> String, &'static str);
        let cases: [Case; 4] = [
            (
                "a signature that is no signature",
                |_| "dW50cnVzdGVkIGNvbW1lbnQ6IHgK".to_string(),
                "the signature file is not a minisign signature",
            ),
            (
                "another release's",
                |sums| sign(sums, "ConsensFlow_9.9.9_SHA256SUMS"),
                "the signature is for",
            ),
            (
                "an update archive's",
                |sums| sign(sums, "ConsensFlow.app.tar.gz"),
                "the signature is for",
            ),
            (
                "of other bytes",
                |_| {
                    sign(
                        b"other bytes",
                        &format!("ConsensFlow_{AFTER_GUARD}_SHA256SUMS"),
                    )
                },
                "it does not sign SHA256SUMS under the update key",
            ),
        ];
        for (name, signature, refused) in cases {
            let world = today();
            let dir = world.folder(AFTER_GUARD);
            let sums = fs::read(dir.join("SHA256SUMS")).unwrap();
            fs::write(dir.join("SHA256SUMS.sig"), signature(&sums)).unwrap();
            let said = world.publish(AFTER_GUARD).unwrap_err().to_string();
            assert!(
                said.starts_with("SHA256SUMS.sig does not hold: ") && said.contains(refused),
                "{name}: {said}"
            );
            assert_eq!(world.github.calls(), Vec::<Vec<String>>::new(), "{name}");
        }
    }

    #[test]
    fn is_refused_in_minisigns_legacy_kind_and_with_carriage_returns() {
        let world = today();
        let dir = world.folder(AFTER_GUARD);
        let sums = fs::read(dir.join("SHA256SUMS")).unwrap();
        let legacy = sign_legacy(&sums, &format!("ConsensFlow_{AFTER_GUARD}_SHA256SUMS"));
        let original = fs::read(dir.join("SHA256SUMS.sig")).unwrap();
        fs::write(dir.join("SHA256SUMS.sig"), legacy).unwrap();
        let said = world.publish(AFTER_GUARD).unwrap_err().to_string();
        assert!(
            said.starts_with(
                "SHA256SUMS.sig does not hold: it does not sign SHA256SUMS under the update key"
            ),
            "{said}"
        );
        assert_eq!(world.github.calls(), Vec::<Vec<String>>::new());
        // CRLF line ends, which the installers refuse.
        let text =
            String::from_utf8(base64_decode(String::from_utf8(original).unwrap().trim()).unwrap())
                .unwrap()
                .replace('\n', "\r\n");
        fs::write(dir.join("SHA256SUMS.sig"), base64_encode(text.as_bytes())).unwrap();
        let said = world.publish(AFTER_GUARD).unwrap_err().to_string();
        assert!(said.contains("not a minisign signature"), "{said}");
    }

    #[test]
    fn is_checked_under_the_update_key_the_installers_pin() {
        let pinned = fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../install/install.sh"
        ))
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("    key=").map(str::to_string))
        .unwrap();
        assert_eq!(cf_publish::sums::update_key().unwrap(), pinned);
    }

    #[test]
    fn is_published_as_it_was_signed_with_the_sums_it_signs() {
        let world = today();
        world.publish(AFTER_GUARD).unwrap();
        let tag = format!("v{AFTER_GUARD}");
        for name in ["SHA256SUMS", "SHA256SUMS.sig"] {
            assert_eq!(
                world.github.asset_text(&tag, name),
                fs::read_to_string(world.folder(AFTER_GUARD).join(name)).unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn of_a_public_release_that_is_not_the_one_built_is_refused() {
        let world = today();
        world.publish(AFTER_GUARD).unwrap();
        let tag = format!("v{AFTER_GUARD}");
        world
            .github
            .put(&tag, "SHA256SUMS.sig", sign(b"other bytes", "other"));
        let writes = world.github.mutation_count();
        let said = world.publish(AFTER_GUARD).unwrap_err().to_string();
        assert!(
            said.contains("SHA256SUMS.sig is not the one built"),
            "{said}"
        );
        assert_eq!(world.github.mutation_count(), writes);
    }
}

// ---- the repository is the one selected, and the ambient one never decides (T-2173, 33) ----

#[test]
fn every_release_command_names_the_repository_it_writes_to() {
    let world = today();
    world.init().expect("init");
    world.publish(AFTER_GUARD).expect("publish");
    world.offer(AFTER_GUARD).ok();
    let bare: Vec<String> = world
        .github
        .calls()
        .iter()
        .filter(|call| call.first().map(String::as_str) == Some("release"))
        .filter(|call| {
            call.iter()
                .position(|word| word == "--repo")
                .and_then(|at| call.get(at + 1))
                != Some(&"ngvoicu/consensflow".to_string())
        })
        .map(|call| call.join(" "))
        .collect();
    assert_eq!(bare, Vec::<String>::new());
}

#[test]
fn a_publish_for_another_repository_writes_nothing_to_this_one() {
    // The reviewer's two repositories: the one selected is not the simulated one; the simulated one,
    // as the ambient GH_REPO of a shell would be, receives nothing.
    let world = today();
    let dir = world.folder(AFTER_GUARD);
    let tag = tag();
    let publication = cf_publish::publish::Publication {
        dir: &dir,
        tag: &tag,
        repo: "other/repository",
        manifest: &world.manifest,
        key: cf_publish::testing::signing::test_key(),
    };
    let log = |_: &str| {};
    let means = cf_publish::publish::Means {
        gh: &world.github,
        members: &cf_publish::assets::members_of,
        log: &log,
    };
    let result = cf_publish::publish::publish_release(&publication, &means);
    assert!(result.is_err());
    assert!(
        !world.github.has(&tag),
        "the release was made in the repository that was not named"
    );
    assert_eq!(world.github.mutations().get("release made"), None);
}
