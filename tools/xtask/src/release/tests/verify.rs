//! `release verify`, run on a checkout with real remotes and a GitHub that is a
//! script that hosts a release: the files `gh release download` gives, and the
//! feeds, which the publisher's prover holds. Nothing here reaches GitHub.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use super::fake::{
    archive_name, archive_sig, good_release, latest, sha256, sign_sums, signature_of, write, Fake,
    World, ALPHA_FEED, KEY_ID, OTHER_KEY,
};
use super::{prove_line, refusal, words, PROVED};
use crate::release::{verify, Error};

const VERSION: &str = "3.0.6-alpha.1";
const TAG: &str = "v3.0.6-alpha.1";

/// A checkout at the alpha, tagged and pushed, and a GitHub that holds its release
/// as it should be and offers it on the Alpha feed.
fn published() -> (World, Fake) {
    let world = World::new(VERSION);
    world.released(VERSION);
    let mut fake = Fake::new(&world, VERSION, "3.0.5");
    fake.releases.insert(TAG.to_owned(), good_release(VERSION));
    (world, fake)
}

fn verified(world: &World, fake: &mut Fake, version: &str) -> (Result<String, Error>, String) {
    world.run(fake, |release| verify::release(release, version))
}

/// The trusted comment of the stand-in archive's signature.
fn trusted_comment(version: &str) -> String {
    let text = String::from_utf8(STANDARD.decode(archive_sig(version).trim()).unwrap()).unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("trusted comment: "))
        .unwrap()
        .to_owned()
}

/// What a release that is as it should be says of itself, its feeds proved.
fn good_report(version: &str) -> String {
    let listed = good_release(version).len() - 2;
    let archive = archive_name(version);
    format!(
        "release verify: v{version} on ngvoicu/consensflow\n  \
         SHA256SUMS lists {listed} files, each in the release and hashing as listed\n  \
         SHA256SUMS.sig signs SHA256SUMS under the key v{version}'s tauri.conf.json pins, \
         as ConsensFlow_{version}_SHA256SUMS\n  \
         {archive} is signed by the key v{version}'s tauri.conf.json pins (minisign public key: {KEY_ID}): \
         the file and its trusted comment hold, \"{}\"\n  \
         a copy of {archive} with one byte changed is refused\n  \
         cf-publish feeds prove --tag v{version}: {PROVED}\n",
        trusted_comment(version)
    )
}

/// What a refusal says of a release with `problems`.
fn does_not_verify(problems: &[String]) -> String {
    let plural = if problems.len() == 1 { "" } else { "s" };
    let lines: String = problems
        .iter()
        .map(|problem| format!("\n- {problem}"))
        .collect();
    format!(
        "{TAG} does not verify, {} problem{plural}:{lines}",
        problems.len()
    )
}

fn files_of(fake: &mut Fake) -> &mut super::fake::Files {
    fake.releases.get_mut(TAG).unwrap()
}

#[test]
fn a_release_that_is_as_it_should_be_passes_and_says_what_it_checked() {
    let (world, mut fake) = published();
    let (outcome, _) = verified(&world, &mut fake, VERSION);
    assert_eq!(outcome.unwrap(), good_report(VERSION));
}

#[test]
fn a_plain_version_is_proved_on_both_feeds() {
    let world = World::new("3.0.6");
    world.released("3.0.6");
    let mut fake = Fake::new(&world, "3.0.6", "3.0.6");
    fake.releases
        .insert("v3.0.6".to_owned(), good_release("3.0.6"));
    let (outcome, _) = verified(&world, &mut fake, "3.0.6");
    assert_eq!(outcome.unwrap(), good_report("3.0.6"));
    // The Alpha feed behind it is a problem the prover finds, as the Stable one would be.
    fake.feeds.insert(ALPHA_FEED.to_owned(), latest("3.0.5"));
    let said = refusal(verified(&world, &mut fake, "3.0.6").0);
    assert_eq!(
        said,
        "v3.0.6 does not verify, 1 problem:\n- cf-publish feeds prove --tag v3.0.6 does not hold: the feeds \
         do not hold:\n- alpha/latest.json names 3.0.5, which is earlier than 3.0.6: it is not offered yet"
    );
}

#[test]
fn a_file_with_a_byte_changed_since_sha256sums_was_written_fails_naming_both_hashes() {
    let (world, mut fake) = published();
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    let listed = sha256(&files_of(&mut fake)[&dmg]);
    files_of(&mut fake).get_mut(&dmg).unwrap()[0] ^= 1;
    let got = sha256(&files_of(&mut fake)[&dmg]);
    assert_ne!(got, listed);
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[format!(
            "{dmg} hashes to {got}, and SHA256SUMS lists {listed}"
        )])
    );
}

#[test]
fn an_archive_with_a_byte_changed_fails_its_hash_and_its_signature() {
    let (world, mut fake) = published();
    let archive = archive_name(VERSION);
    let listed = sha256(&files_of(&mut fake)[&archive]);
    files_of(&mut fake).get_mut(&archive).unwrap()[0] ^= 1;
    let got = sha256(&files_of(&mut fake)[&archive]);
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[
            format!("{archive} hashes to {got}, and SHA256SUMS lists {listed}"),
            format!(
                "{archive} does not verify against the key {TAG}'s tauri.conf.json pins: \
                 The signature verification failed"
            ),
        ])
    );
}

#[test]
fn an_archive_signed_by_another_key_than_the_one_the_tag_pins_fails() {
    let world = World::new(VERSION);
    world.pin(VERSION, OTHER_KEY.trim());
    world.released(VERSION);
    let mut fake = Fake::new(&world, VERSION, "3.0.5");
    fake.releases.insert(TAG.to_owned(), good_release(VERSION));
    let archive = archive_name(VERSION);
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[
            "SHA256SUMS.sig does not hold: it does not sign SHA256SUMS under the update key \
             (The signature was created with a different key than the one provided)"
                .to_owned(),
            format!(
                "{archive} does not verify against the key {TAG}'s tauri.conf.json pins: \
                 The signature was created with a different key than the one provided"
            ),
        ])
    );
}

#[test]
fn the_key_is_the_one_the_tag_pins_not_the_one_the_checkout_pins_now() {
    let (world, mut fake) = published();
    // main moved on and pins another key; the release is of the tag.
    world.pin(VERSION, OTHER_KEY.trim());
    let (outcome, _) = verified(&world, &mut fake, VERSION);
    assert_eq!(outcome.unwrap(), good_report(VERSION));
}

#[test]
fn a_signature_whose_trusted_comment_was_changed_fails() {
    let (world, mut fake) = published();
    let archive = archive_name(VERSION);
    let text = String::from_utf8(STANDARD.decode(archive_sig(VERSION).trim()).unwrap()).unwrap();
    let forged = text.replace(&format!("file:{archive}"), "file:another.bin");
    assert_ne!(forged, text);
    let sig = STANDARD.encode(forged);
    let files = files_of(&mut fake);
    files.insert(format!("{archive}.sig"), sig.clone().into_bytes());
    // Everything else is consistent with the new .sig: the sums, and the release's entry.
    let entry = latest(VERSION).replace(archive_sig(VERSION).trim(), &sig);
    files.insert("latest.json".to_owned(), entry.into_bytes());
    sign_sums(files, VERSION);
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[format!(
            "{archive} does not verify against the key {TAG}'s tauri.conf.json pins: \
             The signature verification failed"
        )])
    );
}

#[test]
fn a_file_sha256sums_lists_that_the_release_lacks_fails() {
    let (world, mut fake) = published();
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    files_of(&mut fake).remove(&dmg);
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[format!(
            "{dmg} is listed in SHA256SUMS and is not in the release"
        )])
    );
}

#[test]
fn a_file_the_release_holds_that_sha256sums_does_not_list_fails() {
    let (world, mut fake) = published();
    files_of(&mut fake).insert("extra.bin".to_owned(), b"nothing lists this".to_vec());
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        does_not_verify(&[
            "extra.bin is in the release and SHA256SUMS does not list it".to_owned()
        ])
    );
}

#[test]
fn a_release_whose_signed_sums_hold_a_row_that_is_no_hash_and_name_fails_naming_the_row() {
    let (world, mut fake) = published();
    let files = files_of(&mut fake);
    let mut sums = String::from_utf8(files["SHA256SUMS"].clone()).unwrap();
    let rows = sums.lines().count();
    sums += "garbage\n";
    files.insert("SHA256SUMS".to_owned(), sums.clone().into_bytes());
    files.insert("SHA256SUMS.sig".to_owned(), signature_of(&sums, VERSION));
    assert_eq!(
        refusal(verified(&world, &mut fake, VERSION).0),
        does_not_verify(&[format!(
            "SHA256SUMS row {} is not \"<sha-256>  <name>\": \"garbage\"",
            rows + 1
        )])
    );
}

/// The refusal of the release whose SHA256SUMS rows `edit` changed (and signed
/// again, so the list's signature holds), the rows it then has, and the row of
/// the DMG among them, counted from one.
fn resigned(edit: &dyn Fn(Vec<String>) -> Vec<String>) -> (String, Vec<String>, usize) {
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    let (world, mut fake) = published();
    let files = files_of(&mut fake);
    let sums = String::from_utf8(files["SHA256SUMS"].clone()).unwrap();
    let rows = edit(sums.lines().map(str::to_owned).collect());
    let at = rows.iter().position(|row| row.ends_with(&dmg)).unwrap() + 1;
    let sums: String = rows.iter().map(|row| format!("{row}\n")).collect();
    files.insert("SHA256SUMS".to_owned(), sums.clone().into_bytes());
    files.insert("SHA256SUMS.sig".to_owned(), signature_of(&sums, VERSION));
    (refusal(verified(&world, &mut fake, VERSION).0), rows, at)
}

#[test]
fn a_release_whose_signed_sums_list_a_hash_in_capitals_fails_naming_the_row() {
    // The installers read lowercase hex alone, so the DMG's row in capitals is
    // a DMG they would not install.
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    let (refused, rows, at) = resigned(&|rows| {
        rows.into_iter()
            .map(|row| {
                if row.ends_with(&dmg) {
                    format!("{}{}", row[..64].to_ascii_uppercase(), &row[64..])
                } else {
                    row
                }
            })
            .collect()
    });
    assert_eq!(
        refused,
        does_not_verify(&[format!(
            "SHA256SUMS row {at} is not \"<sha-256>  <name>\": {:?}",
            rows[at - 1]
        )])
    );
}

#[test]
fn a_release_whose_signed_sums_list_a_name_twice_fails_naming_the_row() {
    // The installers refuse a name listed twice, even with the same hash.
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    let (refused, rows, _) = resigned(&|mut rows| {
        let again = rows.iter().find(|row| row.ends_with(&dmg)).unwrap().clone();
        rows.push(again);
        rows
    });
    assert_eq!(
        refused,
        does_not_verify(&[format!("SHA256SUMS row {} lists {dmg} again", rows.len())])
    );
}

/// The trusted comment a stand-in `.sig` (the base64 of its text) says.
fn trusted_comment_of(sig: &[u8]) -> String {
    let text = String::from_utf8(STANDARD.decode(sig).unwrap()).unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("trusted comment: "))
        .unwrap()
        .to_owned()
}

#[test]
fn a_release_without_the_signature_of_its_sha256sums_fails() {
    let (world, mut fake) = published();
    files_of(&mut fake).remove("SHA256SUMS.sig");
    assert_eq!(
        refusal(verified(&world, &mut fake, VERSION).0),
        does_not_verify(&[
            "SHA256SUMS.sig is not in the release, and the installers need it".to_owned()
        ])
    );
}

#[test]
fn a_signature_of_the_sums_that_does_not_hold_fails() {
    let name = format!("ConsensFlow_{VERSION}_SHA256SUMS");
    // One of the sums, but bound to another release's name.
    let wrong_name = signature_of(
        &String::from_utf8(good_release(VERSION)["SHA256SUMS"].clone()).unwrap(),
        "3.0.5",
    );
    let named = format!(
        "the signature is for {:?}, not {name}",
        trusted_comment_of(&wrong_name)
    );
    for (sig, why) in [
        // A well formed signature, but of what is not the release's sums.
        (
            signature_of("another SHA256SUMS\n", VERSION),
            "it does not sign SHA256SUMS under the update key (The signature verification failed)"
                .to_owned(),
        ),
        (wrong_name, named),
        // Nothing a signature is.
        (
            b"no signature\n".to_vec(),
            "the signature file is not a minisign signature".to_owned(),
        ),
    ] {
        let (world, mut fake) = published();
        files_of(&mut fake).insert("SHA256SUMS.sig".to_owned(), sig);
        assert_eq!(
            refusal(verified(&world, &mut fake, VERSION).0),
            does_not_verify(&[format!("SHA256SUMS.sig does not hold: {why}")])
        );
    }
}

#[test]
fn a_release_without_its_sha256sums_cannot_be_checked_at_all() {
    let (world, mut fake) = published();
    files_of(&mut fake).remove("SHA256SUMS");
    assert_eq!(
        refusal(verified(&world, &mut fake, VERSION).0),
        format!("{TAG}'s release has no SHA256SUMS, so no file of it can be checked")
    );
}

#[test]
fn an_update_archive_or_signature_the_release_lacks_fails_for_the_update_needs_both() {
    for (lacks, other) in [
        (
            format!("{}.sig", archive_name(VERSION)),
            archive_name(VERSION),
        ),
        (
            archive_name(VERSION),
            format!("{}.sig", archive_name(VERSION)),
        ),
    ] {
        let (world, mut fake) = published();
        let files = files_of(&mut fake);
        files.remove(&lacks);
        sign_sums(files, VERSION);
        // The feed's entry still names it; the sums are consistent with what is left.
        let said = refusal(verified(&world, &mut fake, VERSION).0);
        assert!(
            said.contains(&format!(
                "- {lacks} is not in the release, and the update needs it"
            )),
            "{said}"
        );
        assert!(
            !said.contains(&format!("{other} is not in the release")),
            "{said}"
        );
    }
}

#[test]
fn the_feeds_are_the_provers_and_no_public_address_is_read_here() {
    let (world, mut fake) = published();
    verified(&world, &mut fake, VERSION).0.unwrap();
    // One proof, with the tag, after the release's files; nothing else reads a feed.
    let lines = fake.lines();
    let proofs: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("cf-publish"))
        .collect();
    let held = held_path(&world, &proofs);
    assert_eq!(proofs.len(), 1, "{lines:#?}");
    let downloaded = fake.when(&format!("gh release download {TAG} ")).unwrap();
    assert!(downloaded < fake.when(&prove_line(Some(TAG))).unwrap());
    // The list is the name and SHA-256 of every file verify downloaded and checked, and the
    // folder it was in is gone afterwards.
    let listed: String = fake.releases[TAG]
        .iter()
        .map(|(name, bytes)| format!("{}  {name}\n", super::fake::sha256(bytes)))
        .collect();
    let given = fake
        .held
        .borrow()
        .clone()
        .expect("the prover was given a list");
    let sorted = |text: &str| {
        let mut rows: Vec<&str> = text.lines().collect();
        rows.sort_by_key(|row| row.split_once("  ").map(|(_, name)| name));
        rows.join("\n")
    };
    assert_eq!(sorted(&given), sorted(&listed));
    assert!(!held.exists(), "the list is removed with the proof");
    assert!(
        lines
            .iter()
            .all(|line| !line.starts_with("curl") && !line.contains("/contents/")),
        "{lines:#?}"
    );
}

/// The list a proof line names: after `--held`, under the checkout's verify folder, and the proof's
/// own words before it.
fn held_path(world: &World, proofs: &[&String]) -> std::path::PathBuf {
    let (words, list) = proofs[0]
        .split_once(" --held ")
        .expect("a proof with a list");
    assert_eq!(words, prove_line(Some(TAG)));
    let list = std::path::PathBuf::from(list);
    assert_eq!(
        list.parent().unwrap(),
        world.root.join("app/src-tauri/target/verify")
    );
    list
}

/// T-2299's 58: two verifications in one checkout (two shells, two jobs) each hold their own list,
/// so one can never be handed the other's, and one's removal never fails the other's.
#[test]
fn each_verification_has_a_list_of_its_own() {
    let mut paths = Vec::new();
    for _ in 0..2 {
        let (world, mut fake) = published();
        verified(&world, &mut fake, VERSION).0.unwrap();
        let lines = fake.lines();
        let proofs: Vec<_> = lines
            .iter()
            .filter(|line| line.contains("cf-publish"))
            .collect();
        paths.push(held_path(&world, &proofs));
    }
    // Two runs of one checkout: the second's world is another folder, so compare the names.
    let names: Vec<_> = paths
        .iter()
        .map(|path| path.file_name().unwrap().to_owned())
        .collect();
    assert_ne!(names[0], names[1], "{names:?}");
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with(&format!("{TAG}."))
                && name.ends_with(".held")
                && name != format!("{TAG}.held"),
            "{name}"
        );
    }
}

#[test]
fn feeds_that_do_not_prove_fail_with_what_the_prover_said_beside_every_other_problem() {
    let served = "https://github.com/ngvoicu/consensflow/releases/download/feed-alpha/latest.json \
                  (identity) serves a document naming 3.0.4, and the API holds a document naming 3.0.5";
    let (world, mut fake) = published();
    fake.prove_fails = Some(served);
    let dmg = format!("ConsensFlow_{VERSION}_aarch64.dmg");
    files_of(&mut fake).remove(&dmg);
    assert_eq!(
        refusal(verified(&world, &mut fake, VERSION).0),
        does_not_verify(&[
            format!("{dmg} is listed in SHA256SUMS and is not in the release"),
            format!("cf-publish feeds prove --tag {TAG} does not hold: the feeds do not hold:\n- {served}"),
        ])
    );
}

#[test]
fn a_release_the_feeds_do_not_offer_yet_fails() {
    // The Alpha feed names an earlier release: the release is published and not offered.
    let (world, mut fake) = published();
    fake.feeds.insert(ALPHA_FEED.to_owned(), latest("3.0.5"));
    assert_eq!(
        refusal(verified(&world, &mut fake, VERSION).0),
        does_not_verify(&[format!(
            "cf-publish feeds prove --tag {TAG} does not hold: the feeds do not hold:\n- alpha/latest.json \
             names 3.0.5, which is earlier than {VERSION}: it is not offered yet"
        )])
    );
}

#[test]
fn a_tag_the_checkout_lacks_is_fetched_by_name_from_upstream() {
    let (world, mut fake) = published();
    super::fake::git(&world.root, &["tag", "-d", TAG]);
    let (outcome, _) = verified(&world, &mut fake, VERSION);
    assert_eq!(outcome.unwrap(), good_report(VERSION));
}

#[test]
fn a_tag_no_remote_has_is_refused_with_where_it_looked() {
    let world = World::new(VERSION);
    let mut fake = Fake::new(&world, VERSION, "3.0.5");
    fake.releases.insert(TAG.to_owned(), good_release(VERSION));
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert!(
        said.starts_with(&format!(
            "{TAG} is not in the checkout, and upstream does not have it either"
        )),
        "{said}"
    );
}

#[test]
fn a_version_github_has_no_release_for_is_refused_with_what_gh_said() {
    let world = World::new(VERSION);
    world.released(VERSION);
    let mut fake = Fake::new(&world, VERSION, "3.0.5");
    let said = refusal(verified(&world, &mut fake, VERSION).0);
    assert_eq!(
        said,
        format!("{TAG} has no release to download: `gh release download {TAG} --repo ngvoicu/consensflow --dir <the folder>` ended with status 1: release not found")
    );
}

#[test]
fn it_only_reads_whatever_the_checkout_holds_and_leaves_nothing_behind() {
    let (world, mut fake) = published();
    // The checkout is on another branch with a change not committed: no matter.
    super::fake::git(&world.root, &["checkout", "-q", "-b", "wt/elsewhere"]);
    write(&world.root.join("README.md"), "an edit not committed\n");
    let before = super::fake::git(&world.root, &["status", "--porcelain"]);
    assert!(verified(&world, &mut fake, VERSION).0.is_ok());
    // A failing run too.
    files_of(&mut fake).get_mut(&archive_name(VERSION)).unwrap()[0] ^= 1;
    assert!(verified(&world, &mut fake, VERSION).0.is_err());
    assert_eq!(
        super::fake::git(&world.root, &["status", "--porcelain"]),
        before
    );
    assert!(!world.root.join("app/src-tauri/target/verify").exists());
    let ran = fake.lines();
    assert!(
        ran.iter().all(|line| !line.starts_with("git push")
            && !line.starts_with("git tag")
            && !line.starts_with("gh workflow")),
        "{ran:#?}"
    );
    for remote in [&world.origin, &world.upstream] {
        assert!(World::tagged(remote, TAG).is_some());
    }
}

#[test]
fn the_command_takes_the_version_alone() {
    // `release verify` and `release offer` take the same: one version.
    for verb in ["verify", "offer"] {
        assert_eq!(
            verify::version_of(&words("3.0.6-alpha.3"), verb).unwrap(),
            "3.0.6-alpha.3"
        );
        assert_eq!(verify::version_of(&words("3.0.6"), verb).unwrap(), "3.0.6");
        for (line, said) in [
            (
                "",
                format!("release {verb} takes the version to {verb}, X.Y.Z or X.Y.Z-alpha.N"),
            ),
            ("3.0.6 3.0.7", format!("release {verb} does not take 3.0.7")),
            (
                "3.0.6 --notes n.txt",
                format!("release {verb} does not take --notes"),
            ),
            (
                "--dry-run",
                format!("release {verb} does not take --dry-run"),
            ),
        ] {
            let Err(crate::dispatch::Failure::Usage(message)) =
                verify::version_of(&words(line), verb)
            else {
                panic!("{line}: taken");
            };
            assert_eq!(message, said, "{line}");
        }
        // What is no version is told as the release tool tells it.
        let Err(crate::dispatch::Failure::Usage(message)) =
            verify::version_of(&words("v3.0.6"), verb)
        else {
            panic!("taken");
        };
        assert_eq!(
            message,
            "the version is not a canonical semantic version: v3.0.6"
        );
    }
}

#[test]
fn every_release_needs_the_signature_of_its_sums_stables_bridge_among_them() {
    // The manifest names no release cut from a tree that signs no sums since Stable's bridge is
    // 3.0.7 (2026-12-09; no 3.0.6 is cut), so the exemption `feeds offer` shares is no release's:
    // 3.0.7, the bridge, needs the signature as every other release does, and has it.
    let world = World::new("3.0.7");
    world.released("3.0.7");
    let mut fake = Fake::new(&world, "3.0.7", "3.0.7");
    fake.releases
        .insert("v3.0.7".to_owned(), good_release("3.0.7"));
    let (outcome, _) = verified(&world, &mut fake, "3.0.7");
    let report = outcome.unwrap();
    assert!(
        !report.contains("cut from a tree that signs no sums"),
        "{report}"
    );
    let mut unsigned = good_release("3.0.7");
    unsigned.remove("SHA256SUMS.sig");
    fake.releases.insert("v3.0.7".to_owned(), unsigned);
    let (outcome, said) = verified(&world, &mut fake, "3.0.7");
    assert!(outcome.is_err(), "{said}");
    // And 3.0.6, which the manifest named until then, is held to it as well.
    let world = World::new("3.0.6");
    world.released("3.0.6");
    let mut fake = Fake::new(&world, "3.0.6", "3.0.6");
    let mut release = good_release("3.0.6");
    release.remove("SHA256SUMS.sig");
    fake.releases.insert("v3.0.6".to_owned(), release);
    assert!(verified(&world, &mut fake, "3.0.6").0.is_err());
    // Any other release must have it.
    let (world, mut fake) = published();
    files_of(&mut fake).remove("SHA256SUMS.sig");
    assert!(verified(&world, &mut fake, VERSION).0.is_err());
}
