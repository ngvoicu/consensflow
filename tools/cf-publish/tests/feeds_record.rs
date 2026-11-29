//! What a proof holds (T-2256's findings 47 to 54, and the amended rules): a command certifies
//! only what it read, and holds everything it read to its last read. The changes are armed by name
//! with an event the run reaches, and the kit fails a test whose change never fired.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::digest::sha256_hex;
use cf_publish::failure::Failure;
use cf_publish::prove::{prove, Held};
use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::{
    archive_bytes, archive_name, built_files, intel_macho_needing, latest_json, published_assets,
    signing, with_archive_url, Handle, Spec, When, AFTER_GUARD, ALPHA_BEFORE, BRIDGE, DOWNLOADS,
    GUARD, STABLE_BEFORE, STABLE_GUARD,
};
use cf_publish::valid::signature_problems;
use cf_publish::version::Channel;

/// The commands that end in a proof. A freeze proves twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Init,
    Offer,
    Freeze,
    Prove,
    ProveTag,
}

const ALL_OPS: [Op; 5] = [Op::Init, Op::Offer, Op::Freeze, Op::Prove, Op::ProveTag];

impl Op {
    /// How many proofs it ends in: each has its own last read.
    fn proofs(self) -> usize {
        if self == Op::Freeze {
            2
        } else {
            1
        }
    }

    /// The release the command is about.
    fn own(self) -> &'static str {
        if self == Op::Init {
            ALPHA_BEFORE
        } else {
            GUARD
        }
    }

    /// A world in which the command is the next thing to do.
    fn setup(self) -> World {
        let world = today();
        if self != Op::Init {
            world.init().expect("init");
            world.publish(GUARD).expect("publish");
        }
        if matches!(self, Op::Freeze | Op::Prove | Op::ProveTag) {
            world.offer(GUARD).expect("offer");
        }
        world
    }

    fn run(self, world: &World) -> Result<(), String> {
        match self {
            Op::Init => world.init().map(|_| ()),
            Op::Offer => world.offer(GUARD).map(|_| ()),
            Op::Freeze => world.freeze(Channel::Alpha).map(|_| ()),
            Op::Prove => world.prove(None).map(|_| ()),
            Op::ProveTag => world.prove(Some(GUARD)).map(|_| ()),
        }
        .map_err(|failure| failure.to_string())
    }
}

/// Another document of `version`, valid for it: its notes say something else.
fn other_document(world: &World, version: &str) -> Vec<u8> {
    let held = world
        .github
        .asset(&format!("v{version}"), "latest.json")
        .expect("a document");
    let mut document: serde_json::Value = serde_json::from_slice(&held).expect("JSON");
    document["notes"] = serde_json::json!("other release notes");
    serde_json::to_vec(&document).expect("JSON")
}

/// The archive of `version` with one byte changed: its signature rejects it.
fn other_archive(world: &World, version: &str) -> Vec<u8> {
    let mut bytes = archive_bytes(version);
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    let signature = world
        .github
        .asset(
            &format!("v{version}"),
            &format!("{}.sig", archive_name(version)),
        )
        .expect("a signature");
    assert!(
        !signature_problems(
            signing::test_key(),
            &signature,
            &bytes,
            &archive_name(version)
        )
        .is_empty(),
        "the changed archive is one its signature rejects"
    );
    bytes
}

/// Replaces the file `name` of `version` (a new asset id), at the last read of every command
/// listed, and expects each to fail, naming the file.
fn each_last_read_fails(
    ops: &[Op],
    version: impl Fn(Op) -> &'static str,
    name: impl Fn(&str) -> String,
    with: impl Fn(&World, &str) -> Vec<u8>,
) {
    let mut held = Vec::new();
    for &op in ops {
        for nth in 1..=op.proofs() {
            let world = op.setup();
            let version = version(op);
            let (tag, file) = (format!("v{version}"), name(version));
            let bytes = with(&world, version);
            world
                .github
                .arm("replaced at the last read", When::CallAfterReads(nth), {
                    let (tag, file) = (tag.clone(), file.clone());
                    move |github| github.set_asset(&tag, &file, bytes)
                });
            match op.run(&world) {
                Ok(()) => held.push(format!("{op:?}, proof {nth}: certified")),
                Err(said) if said.contains(&file) => {}
                Err(said) => {
                    held.push(format!("{op:?}, proof {nth}: does not name {file}: {said}"))
                }
            }
        }
    }
    assert!(held.is_empty(), "{held:#?}");
}

/// Finding 47.
#[test]
fn a_versioned_latest_json_changed_at_the_last_read_fails_every_command() {
    each_last_read_fails(
        &ALL_OPS,
        Op::own,
        |_| "latest.json".to_string(),
        other_document,
    );
}

/// Finding 48: the Stable archive, which no Alpha command is about.
#[test]
fn an_unrelated_releases_archive_replaced_at_the_last_read_fails_every_command() {
    each_last_read_fails(
        &[Op::Offer, Op::Freeze, Op::Prove, Op::ProveTag],
        |_| STABLE_BEFORE,
        archive_name,
        other_archive,
    );
}

/// Finding 49: the archive a writing command verified, replaced and put back (a new asset id, the
/// same bytes) before its next read.
#[test]
fn a_verified_archive_replaced_and_put_back_fails_the_command_at_once() {
    let mut held = Vec::new();
    for op in [Op::Init, Op::Offer, Op::Freeze] {
        for nth in 1..=op.proofs() {
            let world = op.setup();
            let version = op.own();
            let (tag, file) = (format!("v{version}"), archive_name(version));
            let other = other_archive(&world, version);
            let original = archive_bytes(version);
            world
                .github
                .arm("replaced and put back", When::CallAfterReads(nth), {
                    let (tag, file) = (tag.clone(), file.clone());
                    move |github| {
                        github.set_asset(&tag, &file, other);
                        github.set_asset(&tag, &file, original);
                    }
                });
            if op.run(&world).is_ok() {
                held.push(format!("{op:?}, proof {nth}"));
            }
        }
    }
    assert!(held.is_empty(), "certified over a change: {held:?}");
}

/// Finding 47, the second way: an older tag offered again, its versioned document replaced after
/// the plan verified it, before any address is read.
#[test]
fn an_older_tags_document_replaced_after_its_plan_fails_the_offer() {
    const OLD: &str = "3.0.2-alpha.2";
    let world = today();
    world.init().expect("init");
    for version in [OLD, GUARD] {
        world.publish(version).expect("publish");
        world.offer(version).expect("offer");
    }
    let tag = format!("v{OLD}");
    let other = other_document(&world, OLD);
    world
        .github
        .arm("the older document", When::PublicRead(1), {
            let tag = tag.clone();
            move |github| github.set_asset(&tag, "latest.json", other)
        });
    let said = world.offer(OLD).expect_err("a change").to_string();
    assert!(
        said.contains(&tag) && said.contains("latest.json"),
        "{said}"
    );
}

/// Finding 47, third: a retained signature replaced before the last read, by plain `feeds prove`.
#[test]
fn a_retained_signature_replaced_at_the_last_read_fails_the_plain_proof() {
    let world = today();
    world.init().expect("init");
    let tag = format!("v{ALPHA_BEFORE}");
    let file = format!("{}.sig", archive_name(ALPHA_BEFORE));
    let older = world
        .github
        .asset(
            &format!("v{BRIDGE}"),
            &format!("{}.sig", archive_name(BRIDGE)),
        )
        .expect("a signature");
    world.github.arm("the signature", When::CallAfterReads(1), {
        let (tag, file) = (tag.clone(), file.clone());
        move |github| github.set_asset(&tag, &file, older)
    });
    let said = world.prove(None).expect_err("a change").to_string();
    assert!(said.contains(&file), "{said}");
}

/// Finding 53: the listing lists no digest, and the archive is replaced under the same asset id
/// right after the command first read it (an event GitHub cannot produce; the record still ends a
/// run that reads such bytes twice).
#[test]
fn an_archive_with_no_listed_digest_replaced_after_its_first_read_fails_every_command() {
    let mut held = Vec::new();
    for op in ALL_OPS {
        let world = op.setup();
        let version = op.own();
        let (tag, file) = (format!("v{version}"), archive_name(version));
        world.github.hide_all_digests(true);
        let id = world.github.asset_id(&tag, &file).expect("an archive");
        let other = other_archive(&world, version);
        world.github.arm(
            "the archive, under its id",
            When::AfterCall(format!("releases/assets/{id}")),
            {
                let (tag, file) = (tag.clone(), file.clone());
                move |github| github.put(&tag, &file, other)
            },
        );
        match op.run(&world) {
            Ok(()) => held.push(format!("{op:?}: certified")),
            Err(said) if said.contains(&file) => {}
            Err(said) => held.push(format!("{op:?}: does not name {file}: {said}")),
        }
    }
    assert!(held.is_empty(), "{held:#?}");
}

/// What must not fail: another tag's Release run makes and fills its release while each command
/// runs; nobody looked that release up.
#[test]
fn another_tags_publication_during_a_command_fails_nothing() {
    let files = built_files(AFTER_GUARD);
    let assets = published_assets(&files);
    for op in [Op::Offer, Op::Freeze, Op::Prove, Op::ProveTag] {
        let world = op.setup();
        let assets = assets.clone();
        world
            .github
            .arm("another tag", When::PublicRead(1), move |github| {
                github.release(
                    &format!("v{AFTER_GUARD}"),
                    Spec::new().prerelease().assets(assets.iter()),
                );
            });
        op.run(&world)
            .unwrap_or_else(|said| panic!("{op:?}: a release nobody looked up failed it: {said}"));
    }
}

/// Finding 51: the offer's dry run says "would be offered" of the document it was given, so it
/// judges it by the one rule: the release's own archive and no other.
#[test]
fn the_dry_run_refuses_a_document_for_another_architectures_file() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    let other = format!("{DOWNLOADS}/v{GUARD}/ConsensFlow_{GUARD}_x86_64.app.tar.gz");
    let latest = with_archive_url(&world.latest(GUARD), &other);
    let said = world
        .would_offer(GUARD, latest.as_bytes())
        .expect_err("a document the tag refuses")
        .to_string();
    assert!(said.contains(&other), "{said}");
    // The control: the release's own document would be offered.
    world
        .would_offer(GUARD, world.latest(GUARD).as_bytes())
        .expect("the release's own document");
}

/// The archive of `version` with an Intel program in it, under the name of the arm64 build.
fn intel_archive(version: &str) -> Vec<u8> {
    let layout = cf_publish::testing::bundle_layout();
    let marker = format!("ConsensFlow.app/Contents/Resources/release-{version}");
    let mut names: Vec<&str> = layout.iter().map(String::as_str).collect();
    names.push(&marker);
    cf_publish::testing::archive_with(
        &names,
        &[(
            "ConsensFlow.app/Contents/MacOS/app",
            intel_macho_needing("13.5"),
        )],
    )
}

/// Finding 54: an Intel build under the arm64 name is refused at the tag, before any write.
#[test]
fn an_intel_build_under_the_arm64_name_is_not_published() {
    let world = today();
    world.archive_is(GUARD, intel_archive(GUARD));
    let writes = world.github.mutation_count();
    let said = world
        .publish(GUARD)
        .expect_err("an Intel build")
        .to_string();
    assert!(
        said.contains("MacOS/app") && said.contains("arm64"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

/// And by the proof of a release a feed names, whatever else holds: the one judge.
#[test]
fn an_intel_build_a_feed_names_fails_the_proof() {
    let world = today();
    world.init().expect("init");
    let tag = format!("v{ALPHA_BEFORE}");
    let name = archive_name(ALPHA_BEFORE);
    let intel = intel_archive(ALPHA_BEFORE);
    let signature = signing::sign(&intel, &name);
    let latest = world
        .github
        .asset(&tag, "latest.json")
        .map(|bytes| String::from_utf8(bytes).expect("text"))
        .expect("a document")
        .replace(
            &cf_publish::testing::archive_signature(ALPHA_BEFORE),
            &signature,
        );
    world.github.put(&tag, &name, &intel);
    world
        .github
        .put(&tag, &format!("{name}.sig"), signature.as_bytes());
    world.github.put(&tag, "latest.json", &latest);
    world.github.put("feed-alpha", "latest.json", &latest);
    let path = world.manifest.path(Channel::Alpha).to_string();
    world.github.other_writer(
        cf_publish::testing::bridges::BRANCH,
        &[(&path, latest.as_bytes())],
    );
    let said = world.prove(None).expect_err("an Intel build").to_string();
    assert!(
        said.contains("MacOS/app") && said.contains("arm64"),
        "{said}"
    );
}

// ---- the last read, kind by kind -----------------------------------------------------------

/// The library's proof, made once against one record: what the command's loop would try again,
/// this fails.
fn proved_once(world: &World) -> Result<(), Failure> {
    world.with_means(|means| prove(means.api, means.manifest, means.public, None, None).map(|_| ()))
}

/// A change at the last read that only the read of one kind of entry can catch.
fn caught_by_the_last_read(
    what: &str,
    hidden_digests: bool,
    change: impl Fn(&Handle) + Send + 'static,
) {
    let world = Op::Prove.setup();
    world.github.hide_all_digests(hidden_digests);
    proved_once(&world).expect("the control holds");
    world
        .github
        .arm(what, When::CallAfterReads(1), move |github| change(github));
    let failure = proved_once(&world).expect_err("a change at the last read");
    assert!(failure.is_moved(), "{what}: {failure}");
    assert!(failure.message().contains(what), "{what}: {failure}");
}

#[test]
fn the_last_read_reads_the_branch_again() {
    caught_by_the_last_read("the branch feeds", false, |github| {
        github.other_writer(BRANCH, &[]);
    });
}

#[test]
fn the_last_read_reads_the_commit_again() {
    caught_by_the_last_read("the commit", false, |github| {
        let head = github.branch_at(BRANCH).expect("the branch");
        github.rewrite_commit(&head);
    });
}

#[test]
fn the_last_read_reads_the_tree_again() {
    caught_by_the_last_read("the tree", false, |github| {
        let head = github.branch_at(BRANCH).expect("the branch");
        github.rewrite_tree_of(&head);
    });
}

/// A name looked up and found absent is held as absent: no file of it was ever read, so nothing
/// but the lookup can catch it.
#[test]
fn the_last_read_looks_up_a_name_found_absent_again() {
    caught_by_the_last_read("the release update-stable", false, |github| {
        github.release("update-stable", Spec::new());
    });
}

#[test]
fn the_last_read_reads_the_rules_again() {
    caught_by_the_last_read("the rules of the branch", false, |github| {
        github.protect(BRANCH, false)
    });
}

#[test]
fn the_last_read_looks_each_release_up_again() {
    caught_by_the_last_read("the release v3.0.0", false, |github| {
        github.set_asset("v3.0.0", "latest.json", latest_json(STABLE_BEFORE, "other"));
    });
}

/// A file whose row lists no digest is held by nothing but its bytes: same id, same size.
#[test]
fn the_last_read_reads_a_file_with_no_listed_digest_again() {
    let name = archive_name(STABLE_BEFORE);
    let world = Op::Prove.setup();
    let other = other_archive(&world, STABLE_BEFORE);
    caught_by_the_last_read(
        &format!("{name} of v{STABLE_BEFORE}"),
        true,
        move |github| {
            github.put(&format!("v{STABLE_BEFORE}"), &name, other.clone());
        },
    );
}

// ---- a record that moved is spent ----------------------------------------------------------

#[test]
fn a_record_that_moved_answers_nothing_more() {
    let world = Op::Offer.setup();
    let tag = format!("v{GUARD}");
    world.with_means(|means| {
        let api = means.api;
        let releases = api.releases().expect("a listing");
        releases.of(&tag).expect("looked up");
        world
            .github
            .set_asset(&tag, "latest.json", latest_json(GUARD, "other"));
        let moved = api
            .releases()
            .expect("a listing")
            .of(&tag)
            .expect_err("it moved");
        assert!(moved.is_moved(), "{moved}");
        let calls = world.github.counts().0;
        let spent = [
            api.releases().expect_err("no listing").is_moved(),
            api.branch(BRANCH).expect_err("no branch").is_moved(),
            api.rules(BRANCH).expect_err("no rules").is_moved(),
            api.create_blob(b"x").expect_err("no blob").is_moved(),
            api.move_branch(BRANCH, "x")
                .expect_err("no move")
                .is_moved(),
            api.release(&["edit", &tag, "--title", "x"], "editing")
                .expect_err("no edit")
                .is_moved(),
            api.last_read().expect_err("no last read").is_moved(),
        ];
        assert_eq!(spent, [true; 7]);
        assert_eq!(
            world.github.counts().0,
            calls,
            "nothing was asked of GitHub"
        );
    });
}

/// The one call a spent record never refuses: the closing rename of a window this run opened.
#[test]
fn a_spent_record_still_closes_a_window_this_run_opened() {
    let world = Op::Offer.setup();
    let tag = format!("v{GUARD}");
    world.with_means(|means| {
        let api = means.api;
        let releases = api.releases().expect("a listing");
        releases.of(&tag).expect("looked up");
        let feed = releases
            .of("feed-alpha")
            .expect("looked up")
            .expect("there")
            .clone();
        let old = feed.asset("latest.json").expect("a file").clone();
        // Not before the window: it is a write like any other.
        world
            .github
            .set_asset(&tag, "latest.json", latest_json(GUARD, "other"));
        api.releases()
            .expect("a listing")
            .of(&tag)
            .expect_err("it moved");
        assert!(api.rename(&old, "latest.json").is_err());
        assert!(api.rename(&old, "latest.previous.json").is_err());
    });
    world.with_means(|means| {
        let api = means.api;
        let releases = api.releases().expect("a listing");
        releases.of(&tag).expect("looked up");
        let feed = releases
            .of("feed-alpha")
            .expect("looked up")
            .expect("there")
            .clone();
        let old = feed.asset("latest.json").expect("a file").clone();
        api.rename(&old, "latest.previous.json").expect("aside");
        world
            .github
            .set_asset(&tag, "latest.json", latest_json(GUARD, "third"));
        api.releases()
            .expect("a listing")
            .of(&tag)
            .expect_err("it moved");
        let aside = world
            .github
            .asset_id("feed-alpha", "latest.previous.json")
            .expect("aside");
        assert_eq!(aside, old.id);
        api.rename(&old, "latest.json").expect("the window closes");
        assert!(world.github.asset("feed-alpha", "latest.json").is_some());
    });
}

// ---- dry runs and the writing commands' closing reads ---------------------------------------

/// "Would be offered" is said of a plan that still held: the last read comes after it.
#[test]
fn a_dry_run_ends_with_the_last_read() {
    let world = Op::Offer.setup();
    let tag = format!("v{GUARD}");
    let id = world
        .github
        .asset_id(&tag, &archive_name(GUARD))
        .expect("an archive");
    world.github.arm(
        "a file replaced after the plan read it",
        When::AfterCall(format!("releases/assets/{id}")),
        {
            let tag = tag.clone();
            move |github| {
                github.set_asset(
                    &tag,
                    &format!("ConsensFlow_{GUARD}_aarch64.dmg"),
                    b"another",
                )
            }
        },
    );
    let said = world
        .would_offer(GUARD, world.latest(GUARD).as_bytes())
        .map(|_| ())
        .and_then(|()| {
            world.with_means(|means| {
                cf_publish::offer::offer(means, &tag, &cf_publish::offer::Source::Published, true)
                    .map(|_| ())
            })
        })
        .expect_err("a change");
    assert!(said.is_moved(), "{said}");
}

/// A change the freeze's plan sees is no failure of the feed: nothing was written, and nothing is
/// said of a feed that may lack its file.
#[test]
fn a_state_that_moves_in_the_freezes_plan_says_nothing_was_written() {
    let world = Op::Freeze.setup();
    let held = world
        .github
        .asset("feed-alpha", "latest.json")
        .expect("a file");
    let writes = world.github.mutation_count();
    world.github.arm(
        "the old feed's file replaced between the two listings",
        When::AfterCall("releases?per_page=100&page=2".to_string()),
        move |github| github.set_asset("feed-alpha", "latest.json", held),
    );
    let said = world.freeze(Channel::Alpha).expect_err("a change");
    assert!(said.is_moved(), "{said}");
    assert!(said.message().contains("nothing was written"), "{said}");
    assert!(!said.message().contains("MAY HAVE NO"), "{said}");
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn the_freezes_title_edit_is_closed_as_the_same_release() {
    let world = Op::Freeze.setup();
    world.github.arm(
        "the title changed again right after the edit",
        When::AfterCall("release edit".to_string()),
        |github| github.retitle("feed-alpha", "somebody's title"),
    );
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("not the title the run wrote");
    assert!(said.message().contains("somebody's title"), "{said}");
}

#[test]
fn the_close_command_closes_its_rename_and_ends_with_the_last_read() {
    let world = windowed();
    world.close(Channel::Alpha).expect("closed");
    for (name, change) in [
        (
            "a file added beside the rename",
            Box::new(|github: &Handle| github.set_asset("feed-alpha", "notes.txt", b"x"))
                as Box<dyn FnOnce(&Handle) + Send>,
        ),
        (
            "the bridge changed after the rename",
            Box::new(|github: &Handle| github.set_asset(&format!("v{GUARD}"), "extra", b"x")),
        ),
    ] {
        let world = windowed();
        world
            .github
            .arm(name, When::AfterCall("--method PATCH".to_string()), change);
        let said = world.close(Channel::Alpha).expect_err(name);
        assert!(said.is_moved(), "{name}: {said}");
        assert!(world.bytes("feed-alpha").is_some(), "{name}: the window");
    }
}

// ---- the list `release verify` hands over --------------------------------------------------

/// The name and SHA-256 of every file of `version`, as `release verify` writes them.
fn held_files(world: &World, version: &str) -> Held {
    let tag = format!("v{version}");
    world
        .github
        .names(&tag)
        .expect("the release")
        .into_iter()
        .map(|name| {
            let bytes = world.github.asset(&tag, &name).expect("a file");
            (name, sha256_hex(&bytes))
        })
        .collect()
}

/// Finding 50: the proof is held to the files verify checked, file for file. The release is made
/// another consistent one, signed and all, which only the list can tell.
#[test]
fn the_proof_holds_the_release_to_the_files_release_verify_checked() {
    let world = Op::Prove.setup();
    let held = held_files(&world, GUARD);
    world
        .prove_held(Some(GUARD), Some(&held))
        .expect("the files checked are the files held");
    let tag = format!("v{GUARD}");
    let name = archive_name(GUARD);
    let mut extra = held.clone();
    extra.remove(&format!("ConsensFlow_{GUARD}_aarch64.dmg"));
    let mut more = held.clone();
    more.insert("other".to_string(), sha256_hex(b"other"));
    for (list, wanted) in [(&extra, "did not check"), (&more, "holds no other, which")] {
        let said = world
            .prove_held(Some(GUARD), Some(list))
            .expect_err("a list that is not the release")
            .to_string();
        assert!(said.contains(wanted), "{said}");
    }
    // Another archive, signed, that the document and every file agree on.
    let layout = cf_publish::testing::bundle_layout();
    let mut names: Vec<&str> = layout.iter().map(String::as_str).collect();
    names.push("ConsensFlow.app/Contents/Resources/another");
    let other = cf_publish::testing::archive_of(&names);
    let signature = signing::sign(&other, &name);
    let latest = world
        .github
        .asset_text(&tag, "latest.json")
        .replace(&cf_publish::testing::archive_signature(GUARD), &signature);
    world.github.set_asset(&tag, &name, &other);
    world
        .github
        .set_asset(&tag, &format!("{name}.sig"), signature.as_bytes());
    world.github.set_asset(&tag, "latest.json", &latest);
    world.github.put("feed-alpha", "latest.json", &latest);
    let path = world.manifest.path(Channel::Alpha).to_string();
    world
        .github
        .other_writer(BRANCH, &[(&path, latest.as_bytes())]);
    world
        .prove(Some(GUARD))
        .expect("consistent without the list");
    let said = world
        .prove_held(Some(GUARD), Some(&held))
        .expect_err("another archive")
        .to_string();
    assert!(said.contains(&name), "{said}");
}

// ---- the signature anchors every release a feed names --------------------------------------

/// Finding 48's other half: the archive of a release the command is not about, already one its
/// signature rejects, with the listing's digest and the public agreeing with it. Every command
/// that meets it fails, before it writes anything.
#[test]
fn a_release_a_feed_names_with_an_archive_its_signature_rejects_fails_every_command() {
    for op in [Op::Offer, Op::Freeze, Op::Prove, Op::ProveTag] {
        let world = op.setup();
        let name = archive_name(STABLE_BEFORE);
        // A good bundle, read as any other: only its signature can tell that it is not the one
        // signed.
        let layout = cf_publish::testing::bundle_layout();
        let mut names: Vec<&str> = layout.iter().map(String::as_str).collect();
        names.push("ConsensFlow.app/Contents/Resources/not-the-signed-one");
        let other = cf_publish::testing::archive_of(&names);
        world
            .github
            .set_asset(&format!("v{STABLE_BEFORE}"), &name, other);
        let writes = world.github.mutation_count();
        let said = op
            .run(&world)
            .expect_err("an archive its signature rejects");
        assert!(said.contains(&name), "{op:?}: {said}");
        assert_eq!(world.github.mutation_count(), writes, "{op:?} wrote");
    }
}

// ---- who may try again ---------------------------------------------------------------------

/// The command `feeds prove` makes its proof again, from nothing, where the record moved: the
/// branch moved once to the same files, and the second try holds.
#[test]
fn the_command_proves_again_from_nothing_where_the_record_moved() {
    let world = Op::Prove.setup();
    world
        .github
        .arm("another run's commit", When::CallAfterReads(1), |github| {
            github.other_writer(BRANCH, &[]);
        });
    world.prove(None).expect("the second try holds");
}

// ---- `close` judges only what it serves ----------------------------------------------------

/// A window: the old feed holds its staged file, the bridge's own document, and no `latest.json`.
fn windowed() -> World {
    let world = Op::Freeze.setup();
    let bridge = world.latest(GUARD).into_bytes();
    world.github.remove("feed-alpha", "latest.json");
    world
        .github
        .set_asset("feed-alpha", "latest.next.json", bridge);
    world
}

/// A good bundle that nothing signed.
fn unsigned_archive() -> Vec<u8> {
    let layout = cf_publish::testing::bundle_layout();
    let mut names: Vec<&str> = layout.iter().map(String::as_str).collect();
    names.push("ConsensFlow.app/Contents/Resources/not-the-signed-one");
    cf_publish::testing::archive_of(&names)
}

/// A window is open and a release `close` does not serve is broken: the window is ended all the
/// same, since an old feed that answers 404 is worse than anything it could say of another one.
#[test]
fn a_release_close_does_not_serve_does_not_keep_the_window_open() {
    let world = windowed();
    world.github.set_asset(
        &format!("v{STABLE_BEFORE}"),
        &archive_name(STABLE_BEFORE),
        unsigned_archive(),
    );
    let closing = world.close(Channel::Alpha).expect("the window is closed");
    assert_eq!(
        world.bytes("feed-alpha"),
        Some(world.latest(GUARD).into_bytes())
    );
    // It says what it found there.
    assert!(
        closing
            .elsewhere
            .iter()
            .any(|said| said.contains(&archive_name(STABLE_BEFORE))),
        "{:?}",
        closing.elsewhere
    );
}

/// The files of the bridge that `close` does not serve are elsewhere too: the Windows installer is
/// not what the old apps download.
#[test]
fn a_file_of_the_bridge_close_does_not_serve_does_not_keep_the_window_open() {
    let world = windowed();
    let setup = cf_publish::testing::installer_name(GUARD);
    world.github.remove(&format!("v{GUARD}"), &setup);
    let closing = world.close(Channel::Alpha).expect("the window is closed");
    assert!(world.bytes("feed-alpha").is_some());
    assert!(
        closing.elsewhere.iter().any(|said| said.contains(&setup)),
        "{:?}",
        closing.elsewhere
    );
}

/// What it does serve is judged: the bridge's archive, signature and document.
#[test]
fn close_refuses_a_bridge_it_could_not_serve() {
    for (what, change) in [
        (
            "the archive",
            Box::new(|world: &World| {
                world.github.set_asset(
                    &format!("v{GUARD}"),
                    &archive_name(GUARD),
                    unsigned_archive(),
                )
            }) as Box<dyn Fn(&World)>,
        ),
        (
            "the signature",
            Box::new(|world: &World| {
                world.github.set_asset(
                    &format!("v{GUARD}"),
                    &format!("{}.sig", archive_name(GUARD)),
                    signing::sign(b"other", "other"),
                )
            }),
        ),
        (
            "the document",
            Box::new(|world: &World| {
                let other = world
                    .latest(GUARD)
                    .replace("\"macos\":\"13.5\"", "\"macos\":\"26.0\"");
                world
                    .github
                    .set_asset(&format!("v{GUARD}"), "latest.json", &other);
                world
                    .github
                    .set_asset("feed-alpha", "latest.next.json", &other);
            }),
        ),
    ] {
        let world = windowed();
        change(&world);
        let writes = world.github.mutation_count();
        let said = world.close(Channel::Alpha).expect_err(what);
        assert!(
            said.message().starts_with("THE FEED feed-alpha"),
            "{what}: {said}"
        );
        assert_eq!(world.github.mutation_count(), writes, "{what}: wrote");
    }
}

/// `close` ends with the last read: a release it serves changed while it was looking elsewhere,
/// where nothing lists it again, is caught by that read alone.
#[test]
fn close_ends_with_the_last_read_of_what_it_serves() {
    let world = windowed();
    let signature = world
        .github
        .asset_id(
            &format!("v{STABLE_BEFORE}"),
            &format!("{}.sig", archive_name(STABLE_BEFORE)),
        )
        .expect("a signature");
    world.github.arm(
        "the bridge retitled while close looks elsewhere",
        When::AfterCall(format!("releases/assets/{signature}")),
        |github| github.retitle(&format!("v{GUARD}"), "another title"),
    );
    let said = world.close(Channel::Alpha).expect_err("a change");
    assert!(said.is_moved(), "{said}");
    assert!(said.message().starts_with("the window is closed"), "{said}");
    assert!(world.bytes("feed-alpha").is_some());
}

// ---- finding 55: a release past the floor carries its macOS minimum, whatever path asks -----

/// The document of `version` as the build wrote it, with no `consensflow` extension at all.
fn without_the_minimum(document: String) -> String {
    let mut value: serde_json::Value = serde_json::from_str(&document).expect("JSON");
    value
        .as_object_mut()
        .expect("an object")
        .remove("consensflow");
    format!("{}\n", serde_json::to_string(&value).expect("JSON"))
}

/// A world in which Alpha names `AFTER_GUARD`, a release past the bridge that declares 26.0 and
/// whose published document (and the feed's copy of it) lacks that minimum where `stripped`.
/// Stable's bridge is published beside it.
fn past_the_floor(stripped: bool) -> World {
    let world = today();
    world.declares(AFTER_GUARD, "26.0");
    world.init().expect("init");
    world.publish(GUARD).expect("publish the bridge");
    world.offer(GUARD).expect("offer the bridge");
    world.freeze(Channel::Alpha).expect("freeze the bridge");
    if stripped {
        // The publisher refuses such a document: it is written as GitHub could hold it, by hand.
        world.tamper_latest(AFTER_GUARD, without_the_minimum);
        let files = cf_publish::testing::signed(
            cf_publish::testing::built_files_declaring(AFTER_GUARD, Some("26.0")).with(
                "latest.json",
                without_the_minimum(world.latest(AFTER_GUARD)),
            ),
        );
        cf_publish::testing::bridges::released(&world.github, AFTER_GUARD, &files);
    } else {
        world.publish(AFTER_GUARD).expect("publish");
    }
    world
        .publish(STABLE_GUARD)
        .expect("publish Stable's bridge");
    // Alpha names it, as a person's push (or an earlier build of the publisher) can leave it.
    let path = world.manifest.path(Channel::Alpha).to_string();
    let document = world.latest(AFTER_GUARD);
    world
        .github
        .other_writer(BRANCH, &[(&path, document.as_bytes())]);
    world
}

/// `release check-archive`, the real command, on the files of `AFTER_GUARD` the world built.
fn check_archive(world: &World) -> Result<(), Failure> {
    let dir = world.folder(AFTER_GUARD);
    let name = archive_name(AFTER_GUARD);
    let (archive, signature, latest) = (
        dir.join(&name),
        dir.join(format!("{name}.sig")),
        dir.join("latest.json"),
    );
    let ran = cf_publish::testing::run_binary(
        std::path::Path::new(env!("CARGO_BIN_EXE_cf-publish")),
        &[
            "release",
            "check-archive",
            "--repo",
            "ngvoicu/consensflow",
            "--tag",
            &format!("v{AFTER_GUARD}"),
            "--archive",
            archive.to_str().expect("a path"),
            "--signature",
            signature.to_str().expect("a path"),
            "--latest",
            latest.to_str().expect("a path"),
        ],
        &[("CF_PUBLISH_TEST_KEY", signing::test_key())],
        None,
    );
    if ran.status == 0 {
        Ok(())
    } else {
        Err(Failure::new(ran.said()))
    }
}

/// Every path that judges a document answers the same for the same document: the plain proof, the
/// tagged proof, an offer of another release (which judges every release a feed names), the dry
/// run of an offer of this release's document, an offer of it, a freeze, and the two ways a tag's
/// document enters: `release publish` and `release check-archive`.
#[test]
fn every_path_gives_one_answer_for_a_release_past_the_floor() {
    type Path = (&'static str, fn(&World) -> Result<(), Failure>);
    let paths: [Path; 8] = [
        ("prove", |world| world.prove(None).map(|_| ())),
        ("prove --tag", |world| {
            world.prove(Some(AFTER_GUARD)).map(|_| ())
        }),
        ("offer of another release", |world| {
            world.offer(STABLE_GUARD).map(|_| ())
        }),
        ("offer", |world| world.offer(AFTER_GUARD).map(|_| ())),
        ("offer, dry run", |world| {
            world
                .would_offer(AFTER_GUARD, world.latest(AFTER_GUARD).as_bytes())
                .map(|_| ())
        }),
        ("freeze", |world| world.freeze(Channel::Alpha).map(|_| ())),
        ("release publish", |world| {
            world.publish(AFTER_GUARD).map(|_| ())
        }),
        ("release check-archive", check_archive),
    ];
    let mut differ = Vec::new();
    for (name, path) in paths {
        let held = path(&past_the_floor(false));
        let refused = path(&past_the_floor(true));
        if let Err(said) = &held {
            differ.push(format!("{name}: refused the intact document: {said}"));
        }
        match refused {
            Err(said) if said.message().contains("declares no macOS minimum") => {}
            Err(said) => differ.push(format!("{name}: refused for another reason: {said}")),
            Ok(()) => differ.push(format!("{name}: took a document with no minimum")),
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

/// And `close`, which serves the bridge: the bridge's document has no minimum.
#[test]
fn close_asks_for_the_bridges_minimum_too() {
    let world = windowed();
    let stripped = without_the_minimum(world.latest(GUARD));
    world
        .github
        .set_asset(&format!("v{GUARD}"), "latest.json", &stripped);
    world
        .github
        .set_asset("feed-alpha", "latest.next.json", &stripped);
    let said = world.close(Channel::Alpha).expect_err("no minimum");
    assert!(
        said.message().contains("declares no macOS minimum"),
        "{said}"
    );
}

// ---- finding 56: no file of the caller's folder is touched ----------------------------------

/// The name the inspector once wrote into the caller's folder.
const SIDECAR: &str = "archive-under-check.tar.gz";

#[test]
fn a_file_of_the_build_folder_survives_a_published_tag() {
    let world = today();
    world.init().expect("init");
    let dir = world.folder(GUARD);
    std::fs::write(dir.join(SIDECAR), b"somebody's file").expect("a file");
    world.publish(GUARD).expect("published");
    assert_eq!(
        std::fs::read(dir.join(SIDECAR)).expect("it is still there"),
        b"somebody's file"
    );
}

#[test]
fn a_file_of_the_build_folder_survives_a_refused_tag() {
    let world = today();
    world.archive_is(GUARD, intel_archive(GUARD));
    let dir = world.folder(GUARD);
    std::fs::write(dir.join(SIDECAR), b"somebody's file").expect("a file");
    world.publish(GUARD).expect_err("an Intel build");
    assert_eq!(
        std::fs::read(dir.join(SIDECAR)).expect("it is still there"),
        b"somebody's file"
    );
}

// ---- finding 57: the generic call of `gh release` is for writes ----------------------------

/// A read of a release by the generic call would decide outside the record, which the last read
/// could not hold: only the verbs that write are made.
#[test]
fn the_generic_release_call_makes_writes_and_no_read() {
    let world = Op::Offer.setup();
    let tag = format!("v{GUARD}");
    world.with_means(|means| {
        for verb in ["view", "list", "download"] {
            let said = means
                .api
                .release(&[verb, &tag], "reading")
                .expect_err("a read outside the record");
            assert!(said.message().contains("writes"), "{verb}: {said}");
        }
    });
    assert!(
        !world
            .github
            .calls()
            .iter()
            .any(|call| call.iter().any(|word| word == "view")),
        "no call reached GitHub"
    );
}

// ---- finding 59: a failed re-read of what `close` does not serve is said, as its first read is ----

/// The rules of the branch are no file `close` serves: whether their read fails the first time or the
/// second (the last read's), the window is closed, the failure is said, and the command ends well.
#[test]
fn a_failed_second_read_of_what_close_does_not_serve_is_said_as_the_first_is() {
    for failing in [1usize, 2] {
        let world = windowed();
        let mut asked = 0;
        world.github.fail(move |args, _| {
            if args.join(" ").contains("rules/branches") {
                asked += 1;
                if asked == failing {
                    return Some("gh: Service Unavailable (HTTP 503)".to_string());
                }
            }
            None
        });
        let closing = world
            .close(Channel::Alpha)
            .unwrap_or_else(|said| panic!("read {failing} of the rules failed: {said}"));
        assert!(world.bytes("feed-alpha").is_some(), "{failing}");
        assert!(
            closing.elsewhere.iter().any(|said| said.contains("rules")),
            "{failing}: {:?}",
            closing.elsewhere
        );
        if failing == 2 {
            // The last read's: said in words, by what the object is.
            assert!(
                closing.elsewhere.iter().any(|said| said
                    .starts_with("the rules of the branch feeds could not be read again: ")),
                "{:?}",
                closing.elsewhere
            );
            assert!(
                closing
                    .elsewhere
                    .iter()
                    .all(|said| !said.contains("Rules(")),
                "{:?}",
                closing.elsewhere
            );
        }
    }
}

// ---- finding 61: a failed read of what `close` serves is never said as advice ----------------

/// T-2312's replay: with no digest listed, the read by id of the `latest.json` close has just
/// renamed answers 404 at the last read (the file was deleted after the listing was read). Its feed
/// is served, so the command fails, non-zero, with words that name the feed; it does not say
/// "elsewhere" and end well.
#[test]
fn a_failed_read_of_the_feed_close_renamed_fails_the_command_and_names_the_feed() {
    let world = windowed();
    world.github.hide_all_digests(true);
    let staged = world
        .github
        .asset_id("feed-alpha", "latest.next.json")
        .expect("the staged file");
    let mut reads = 0;
    world.github.fail(move |args, _| {
        let call = args.join(" ");
        if call.contains(&format!("releases/assets/{staged}")) && !call.contains("PATCH") {
            reads += 1;
            // The first read is the plan's; the second is made after the rename.
            if reads == 2 {
                return Some("gh: Not Found (HTTP 404)".to_string());
            }
        }
        None
    });
    let said = world
        .close(Channel::Alpha)
        .expect_err("a served file could not be read again");
    assert!(said.message().contains("feed-alpha"), "{said}");
    assert!(!said.message().contains("elsewhere"), "{said}");
}

/// The same for the others it serves: the bridge's own file, read again at the last read.
#[test]
fn a_failed_read_of_the_bridges_file_at_the_last_read_fails_the_command() {
    let world = windowed();
    world.github.hide_all_digests(true);
    let archive = world
        .github
        .asset_id(&format!("v{GUARD}"), &archive_name(GUARD))
        .expect("the bridge's archive");
    let mut reads = 0;
    world.github.fail(move |args, _| {
        if args
            .join(" ")
            .contains(&format!("releases/assets/{archive}"))
        {
            reads += 1;
            // The first read is the plan's; the one after the rename is the last read's.
            if reads == 2 {
                return Some("gh: Service Unavailable (HTTP 503)".to_string());
            }
        }
        None
    });
    let said = world
        .close(Channel::Alpha)
        .expect_err("a served file could not be read again");
    assert!(said.message().contains(&format!("v{GUARD}")), "{said}");
    // The object is said in words, not as the program prints it.
    assert!(
        said.message().contains(&format!(
            "reading the file {} of the release v{GUARD} again failed, and this close serves it: ",
            archive_name(GUARD)
        )),
        "{said}"
    );
    assert!(!said.message().contains("File {"), "{said}");
}
