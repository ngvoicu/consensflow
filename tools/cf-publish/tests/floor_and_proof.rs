//! T-2194's findings 24, 26 and 28, as the publisher answers them:
//!
//! - the macOS a Mac archive needs is read from its own bytes (the `Info.plist`'s keys and every
//!   executable's own minimum), and a document that declares less is refused before any write;
//! - the proof asks three ways (no `Accept-Encoding`, `identity`, `gzip`), reads each archive a
//!   document names at the address the document gives, and reads the API's identities again;
//! - a retained release is held to the archive its document names, and every download is there and
//!   is not empty.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use cf_publish::testing::bridges::{released, today, World, BRANCH};
use cf_publish::testing::{
    archive_bytes, archive_name, archive_needing, archive_with, built_files_of, installer_name,
    latest_json, with_archive_url, Served, AFTER_GUARD, AFTER_STABLE_GUARD, ALPHA_BEFORE,
    DOWNLOADS, GUARD, STABLE_GUARD,
};
use cf_publish::version::Channel;

fn raw(path: &str) -> String {
    format!("/ngvoicu/consensflow/refs/heads/{BRANCH}/{path}")
}

fn refusal(result: Result<impl std::fmt::Debug, cf_publish::failure::Failure>) -> String {
    result.expect_err("a refusal").to_string()
}

// ---- finding 24: what the archive needs, from its own bytes ----

#[test]
fn a_program_that_needs_more_than_the_document_declares_is_refused_before_any_write() {
    let world = today();
    // The generic key, the configuration and the document all say 13.5; the program says 26.0.
    world.archive_is(GUARD, archive_needing(GUARD, "13.5", &[], Some("26.0")));
    let said = refusal(world.publish(GUARD));
    assert!(
        said.contains("needs macOS 26.0")
            && said.contains("ConsensFlow.app/Contents/MacOS/app")
            && said.contains("declares 13.5"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn every_release_of_the_sweeps_road_refuses_a_program_that_needs_more_than_it_declares() {
    for version in [GUARD, AFTER_GUARD, STABLE_GUARD, AFTER_STABLE_GUARD] {
        let world = today();
        world.declares(AFTER_GUARD, "15.4");
        world.declares(AFTER_STABLE_GUARD, "15.4");
        let declared = world.minimum_of(version);
        world.archive_is(
            version,
            archive_needing(version, &declared, &[], Some("26.0")),
        );
        let said = refusal(world.publish(version));
        assert!(said.contains("needs macOS 26.0"), "{version}: {said}");
        assert_eq!(world.github.mutation_count(), 0, "{version}");
    }
}

#[test]
fn an_architecture_entry_of_the_plist_counts_as_the_archives_minimum() {
    let world = today();
    world.archive_is(
        GUARD,
        archive_needing(GUARD, "13.5", &[("arm64", "15.4")], None),
    );
    let said = refusal(world.publish(GUARD));
    assert!(
        said.contains("needs macOS 15.4")
            && said.contains("LSMinimumSystemVersionByArchitecture arm64"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn a_plist_that_cannot_be_read_is_refused_not_taken_for_no_minimum() {
    let world = today();
    let mut names = cf_publish::testing::bundle_layout();
    names.push(format!(
        "ConsensFlow.app/Contents/Resources/release-{GUARD}"
    ));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    world.archive_is(
        GUARD,
        archive_with(
            &names,
            &[("ConsensFlow.app/Contents/Info.plist", b"bplist00".to_vec())],
        ),
    );
    let said = refusal(world.publish(GUARD));
    assert!(said.contains("cannot be read"), "{said}");
    assert_eq!(world.github.mutation_count(), 0);
}

#[test]
fn a_document_that_declares_what_the_archive_needs_is_published_and_a_higher_one_too() {
    let world = today();
    world.declares(AFTER_GUARD, "26.0");
    world.archive_is(
        AFTER_GUARD,
        archive_needing(AFTER_GUARD, "26.0", &[("arm64", "26.0")], Some("26.0")),
    );
    world
        .publish(AFTER_GUARD)
        .expect("26.0 declared, 26.0 needed");
    let higher = today();
    higher.declares(AFTER_GUARD, "26.0");
    higher.archive_is(
        AFTER_GUARD,
        archive_needing(AFTER_GUARD, "13.5", &[], Some("15.4")),
    );
    higher
        .publish(AFTER_GUARD)
        .expect("a document may declare more than the archive needs");
}

#[test]
fn the_offer_refuses_a_published_release_whose_program_needs_more_than_its_document_says() {
    let world = today();
    world.init().expect("init");
    let files = built_files_of(
        GUARD,
        Some("13.5"),
        Some(archive_needing(GUARD, "13.5", &[], Some("26.0"))),
    );
    released(&world.github, GUARD, &files);
    let writes = world.github.mutation_count();
    let said = refusal(world.offer(GUARD));
    assert!(said.contains("needs macOS 26.0"), "{said}");
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_freeze_checks_the_bridges_files_and_sums_again_before_it_writes() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    // After a good offer, a Windows file of the bridge is replaced by other bytes.
    let tag = format!("v{GUARD}");
    world
        .github
        .put(&tag, &installer_name(GUARD), b"not the installer");
    let writes = world.github.mutation_count();
    let said = refusal(world.freeze(Channel::Alpha));
    assert!(said.contains(&installer_name(GUARD)), "{said}");
    assert_eq!(world.github.mutation_count(), writes, "nothing is written");
}

// ---- finding 26: every way of asking, every archive ----

#[test]
fn a_request_with_no_accept_encoding_is_proved_too() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    let path = raw("alpha/latest.json");
    // A host that serves the older document to a request that sends no `Accept-Encoding`.
    world
        .github
        .serve_to_encoding(&path, "", latest_json(ALPHA_BEFORE, "notes"));
    let said = refusal(world.offer(GUARD));
    assert!(
        said.contains("(no Accept-Encoding)") && said.contains(&path),
        "{said}"
    );
    let asked = world.github.encodings();
    assert!(asked.contains(&None), "{asked:?}");
    assert!(asked.contains(&Some("identity".to_string())), "{asked:?}");
    assert!(asked.contains(&Some("gzip".to_string())), "{asked:?}");
}

#[test]
fn an_archive_that_changes_in_the_api_while_it_is_read_is_proved_again() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    let tag = format!("v{GUARD}");
    let name = archive_name(GUARD);
    let old = archive_bytes(GUARD);
    let mut other = old.clone();
    let last = other.len() - 1;
    other[last] ^= 1;
    // The public keeps serving the old bytes (a cache) while the API changes during the first
    // public read of the archive: what was proved is not what is held now.
    let path = format!("/{tag}/{name}");
    world.github.serve(&path, Served::Body(old));
    let handle = world.github.handle();
    let moved = std::sync::atomic::AtomicBool::new(false);
    let target = other.clone();
    let (moving_tag, moving_name) = (tag.clone(), name.clone());
    let ending = name.clone();
    world.github.fail_reads(move |read, _| {
        if read.ends_with(&ending) && !moved.swap(true, std::sync::atomic::Ordering::SeqCst) {
            handle.put(&moving_tag, &moving_name, &target);
        }
        None
    });
    let said = refusal(world.prove(None));
    assert!(said.contains(&path) || said.contains(&name), "{said}");
    let _ = other;
}

#[test]
fn a_tags_publication_proves_its_own_archive_at_the_address_its_document_gives() {
    let world = today();
    world.init().expect("init");
    let tag = format!("v{GUARD}");
    let name = archive_name(GUARD);
    let mut other = archive_bytes(GUARD);
    let last = other.len() - 1;
    other[last] ^= 1;
    // The CDN serves other bytes than the API holds for the new archive.
    world
        .github
        .serve(&format!("/{tag}/{name}"), Served::Body(other));
    let said = refusal(world.publish_and_prove(GUARD));
    assert!(
        said.contains(&name) && said.contains("downloads as"),
        "{said}"
    );
}

#[test]
fn the_archive_is_read_at_the_address_the_document_names_not_at_a_canonical_file_name() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    // The document of the Alpha feed names another archive of the same release.
    let tag = format!("v{GUARD}");
    let other = format!("ConsensFlow_{GUARD}_other.app.tar.gz");
    let good = archive_bytes(GUARD);
    world.github.set_asset(&tag, &other, &good);
    let latest = with_archive_url(&world.latest(GUARD), &format!("{DOWNLOADS}/{tag}/{other}"));
    // The release's document and the Alpha feed both name that archive (the feed is the release's
    // file, whole): the public serves bytes for that address that differ from what the API holds.
    world.github.set_asset(&tag, "latest.json", &latest);
    world
        .github
        .other_writer(BRANCH, &[("alpha/latest.json", latest.as_bytes())]);
    let mut wrong = good.clone();
    let last = wrong.len() - 1;
    wrong[last] ^= 1;
    world
        .github
        .serve(&format!("/{tag}/{other}"), Served::Body(wrong));
    let said = refusal(world.prove(None));
    assert!(said.contains(&other), "{said}");
}

// ---- finding 28: the retained release is held to the archive its document names ----

#[test]
fn a_retained_document_that_names_another_archive_of_the_same_release_is_held_to_that_one() {
    let world = today();
    let tag = format!("v{ALPHA_BEFORE}");
    let other = format!("ConsensFlow_{ALPHA_BEFORE}_other.app.tar.gz");
    // The release holds a second archive whose bytes do not verify under the document's signature;
    // the canonical one does. The document names the second.
    let mut wrong = archive_bytes(ALPHA_BEFORE);
    let last = wrong.len() - 1;
    wrong[last] ^= 1;
    world.github.set_asset(&tag, &other, &wrong);
    world.github.set_asset(
        &tag,
        &format!("{other}.sig"),
        cf_publish::testing::archive_signature(ALPHA_BEFORE),
    );
    let named = with_archive_url(
        &latest_json(ALPHA_BEFORE, "notes"),
        &format!("{DOWNLOADS}/{tag}/{other}"),
    );
    world.github.set_asset(&tag, "latest.json", &named);
    world.github.set_asset("feed-alpha", "latest.json", &named);
    let writes = world.github.mutation_count();
    let said = refusal(world.init());
    assert!(
        said.contains(&other) && said.contains("does not verify its bytes under the update key"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_zero_byte_download_of_a_retained_release_is_refused() {
    let world = today();
    let tag = format!("v{ALPHA_BEFORE}");
    world.github.put(&tag, &installer_name(ALPHA_BEFORE), b"");
    let writes = world.github.mutation_count();
    let said = refusal(world.init());
    assert!(
        said.contains(&installer_name(ALPHA_BEFORE)) && said.contains("is empty"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
    // And the proof of the archives says the same of an initialized world.
    let fresh: World = today();
    fresh.init().expect("init");
    fresh.github.put(&tag, &installer_name(ALPHA_BEFORE), b"");
    let said = refusal(fresh.prove_archives());
    assert!(said.contains("is empty"), "{said}");
}

// ---- T-2205: the stock alpha.81, the fixture cache, an empty dictionary ----

#[test]
fn the_stock_alpha_81_carries_the_member_names_of_the_real_archive_the_historical_cli_among_them() {
    let dir = cf_publish::testing::TempDir::new("alpha81");
    let file = dir.path().join("a.tar.gz");
    std::fs::write(&file, archive_bytes(cf_publish::testing::BRIDGE)).unwrap();
    let members = cf_publish::assets::members_of(&file).expect("members");
    for path in [
        "ConsensFlow.app/Contents/MacOS/node",
        "ConsensFlow.app/Contents/Resources/cli/package.json",
        "ConsensFlow.app/Contents/Resources/cli/bin/cf.mjs",
        "ConsensFlow.app/Contents/Resources/cli/hosts",
        "ConsensFlow.app/Contents/Resources/cli/src",
    ] {
        assert!(
            members
                .iter()
                .any(|member| member.trim_start_matches("./").trim_end_matches('/') == path),
            "{path} is not in the stock alpha.81: {} members",
            members.len()
        );
    }
    assert!(members.len() > 80, "{}", members.len());
}

#[test]
fn four_threads_asking_for_one_archive_get_one_archive_and_the_signature_that_is_its_own() {
    for round in 0..8 {
        let version = format!("7.0.0-alpha.{round}");
        let seen: Vec<(Vec<u8>, String)> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        (
                            archive_bytes(&version),
                            cf_publish::testing::archive_signature(&version),
                        )
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        for pair in &seen {
            assert_eq!(pair, &seen[0], "{version}");
        }
        // The signature is the one of the bytes every caller holds.
        assert_eq!(
            seen[0].1,
            cf_publish::testing::signing::sign(&seen[0].0, &archive_name(&version))
        );
    }
}

#[test]
fn an_empty_dictionary_of_architecture_overrides_does_not_stop_a_publication() {
    for empty in ["<dict/>", "<dict></dict>"] {
        let world = today();
        let mut names = cf_publish::testing::bundle_layout();
        names.push(format!(
            "ConsensFlow.app/Contents/Resources/release-{GUARD}"
        ));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>app</string><key>LSMinimumSystemVersion</key><string>13.5</string><key>LSMinimumSystemVersionByArchitecture</key>{empty}</dict></plist>\n"
        );
        world.archive_is(
            GUARD,
            archive_with(
                &names,
                &[("ConsensFlow.app/Contents/Info.plist", plist.into_bytes())],
            ),
        );
        world
            .publish(GUARD)
            .unwrap_or_else(|why| panic!("{empty}: {why}"));
    }
}

// ---- T-2214, 40: the consensflow extension is absent or complete ----

#[test]
fn an_empty_consensflow_or_an_empty_minimum_system_is_refused_with_no_write() {
    for half in [r#"{}"#, r#"{"minimum_system":{}}"#] {
        let world = today();
        world.declares_nothing(GUARD);
        world.folder(GUARD);
        world.tamper_latest(GUARD, |text| {
            let body = text.trim_end().strip_suffix('}').expect("a JSON object");
            format!("{body},\"consensflow\":{half}}}\n")
        });
        let said = refusal(world.publish(GUARD));
        assert!(said.contains("absent, or complete"), "{half}: {said}");
        assert_eq!(world.github.mutation_count(), 0, "{half}");
    }
}
