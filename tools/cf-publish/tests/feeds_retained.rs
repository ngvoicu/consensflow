//! The releases the old feeds name are what the old apps still install, and `init` starts the new
//! feeds from two of them: each is held to what a client needs of it before anything is written,
//! and `prove --archives` holds them again (T-2173, 28).

#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::{
    archive_name, installer_name, latest_json, ALPHA_BEFORE, BRIDGE, STABLE_BEFORE,
};

fn refused(world: &World) -> String {
    let writes = world.github.mutation_count();
    let said = world.init().expect_err("init is refused").to_string();
    assert_eq!(world.github.mutation_count(), writes, "nothing is written");
    assert_eq!(world.github.branch_at(BRANCH), None);
    said
}

#[test]
fn a_source_whose_signature_is_not_its_archives_is_refused_though_feed_and_release_agree() {
    let world = today();
    let bad = latest_json(ALPHA_BEFORE, "notes").replace(
        &cf_publish::testing::archive_signature(ALPHA_BEFORE),
        "dW50cnVzdGVkIGNvbW1lbnQ6IGFub3RoZXI=",
    );
    world.github.set_asset("feed-alpha", "latest.json", &bad);
    world
        .github
        .set_asset(&format!("v{ALPHA_BEFORE}"), "latest.json", &bad);
    let said = refused(&world);
    assert!(said.contains("signature is not the text of"), "{said}");
}

#[test]
fn a_retained_document_without_a_pub_date_is_refused() {
    let world = today();
    let bad = latest_json(BRIDGE, "notes").replace("\"pub_date\":\"2026-10-06T12:00:00Z\",", "");
    world.github.set_asset("update-alpha", "latest.json", &bad);
    world
        .github
        .set_asset(&format!("v{BRIDGE}"), "latest.json", &bad);
    let said = refused(&world);
    assert!(said.contains("pub_date"), "{said}");
}

#[test]
fn a_retained_archive_replaced_by_other_bytes_and_missing_downloads_are_refused() {
    let world = today();
    let tag = format!("v{BRIDGE}");
    let name = archive_name(BRIDGE);
    let mut other = world.github.asset(&tag, &name).unwrap();
    let last = other.len() - 1;
    other[last] ^= 1;
    world.github.put(&tag, &name, &other);
    world.github.remove(&tag, &installer_name(BRIDGE));
    let said = refused(&world);
    assert!(
        said.contains("does not verify its bytes under the update key"),
        "{said}"
    );
    assert!(said.contains(&installer_name(BRIDGE)), "{said}");
}

#[test]
fn the_proof_of_the_archives_holds_the_retained_releases_again() {
    let world = today();
    world.init().expect("init");
    world.prove_archives().expect("healthy retained releases");
    let tag = format!("v{STABLE_BEFORE}");
    world.github.remove(&tag, &installer_name(STABLE_BEFORE));
    let said = world.prove_archives().expect_err("a download is gone");
    assert!(
        said.message().contains(&installer_name(STABLE_BEFORE)),
        "{said}"
    );
}
