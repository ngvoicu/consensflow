//! `feeds freeze`: the old feed's one last write, from every state a run can leave it in.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cf_publish::freeze::{NEXT, PREVIOUS};
use cf_publish::testing::bridges::{today, World};
use cf_publish::testing::{Stopped, When, ALPHA_BEFORE, GUARD};
use cf_publish::version::Channel;

const FEED: &str = "feed-alpha";

/// A world whose bridge is published and offered, so that the old feed is next.
fn ready() -> World {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    world
}

fn bridge_bytes(world: &World) -> Vec<u8> {
    world.latest(GUARD).into_bytes()
}

fn names(world: &World) -> Vec<String> {
    world.github.names(FEED).expect("the old feed")
}

/// At no moment is the staged file deleted while the feed lacks its file: after each such call
/// the feed holds a latest.json.
fn never_deleted_the_stage_while_the_feed_lacked_its_file(world: &World) {
    for call in world.github.trace() {
        let line = call.args.join(" ");
        if line.contains("delete-asset") && line.contains(&format!("{FEED} {NEXT}")) {
            let held = &call.after[FEED].assets;
            assert!(
                held.contains(&"latest.json".to_string()),
                "the staged file was deleted while the feed had no latest.json: {line}"
            );
        }
    }
}

fn rename_to_latest(args: &[String]) -> bool {
    let call = args.join(" ");
    call.contains("--method PATCH")
        && call.contains("/releases/assets/")
        && call.contains("name=latest.json")
}

fn rename_any(args: &[String]) -> bool {
    let call = args.join(" ");
    call.contains("--method PATCH") && call.contains("/releases/assets/")
}

#[test]
fn a_freeze_stages_renames_aside_renames_into_place_and_deletes_what_it_kept() {
    let world = ready();
    let before = world.github.mutations();
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(names(&world), ["latest.json"]);
    let after = world.github.mutations();
    let made =
        |kind: &str| after.get(kind).copied().unwrap_or(0) - before.get(kind).copied().unwrap_or(0);
    assert_eq!(made("upload"), 1);
    assert_eq!(
        made("file renamed"),
        2,
        "two renames: aside, then into place"
    );
    assert_eq!(made("file deleted"), 1);
    assert_eq!(made("release edited"), 1, "the title, once");
    // `update-alpha` is pinned to its own release and never written.
    assert_eq!(
        world.served("update-alpha").as_deref(),
        Some(cf_publish::testing::BRIDGE)
    );
}

#[test]
fn a_frozen_feed_run_again_writes_nothing_not_even_its_title() {
    let world = ready();
    world.freeze(Channel::Alpha).expect("freeze");
    let before = world.github.mutations();
    let again = world.freeze(Channel::Alpha).expect("again");
    assert_eq!(again[0].1, cf_publish::freeze::Frozen::Already);
    assert_eq!(world.github.mutations(), before);
}

#[test]
fn the_bridge_must_be_offered_on_the_new_feed_before_the_old_feed_is_frozen() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    let writes = world.github.mutation_count();
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("not offered yet")
        .to_string();
    assert!(said.contains("does not yet offer"), "{said}");
    assert_eq!(world.served(FEED).as_deref(), Some(ALPHA_BEFORE));
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_staged_file_that_holds_the_bridge_is_used_not_uploaded_again() {
    let world = ready();
    world.github.set_asset(FEED, NEXT, bridge_bytes(&world));
    let uploads = world.github.mutations().get("upload").copied();
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(world.github.mutations().get("upload").copied(), uploads);
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_staged_file_with_other_bytes_is_deleted_and_sent_again() {
    let world = ready();
    world.github.set_asset(FEED, NEXT, b"half an upload");
    let uploads = world.github.mutations().get("upload").copied().unwrap_or(0);
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(names(&world), ["latest.json"]);
    assert_eq!(
        world.github.mutations().get("upload").copied().unwrap_or(0),
        uploads + 1
    );
}

#[test]
fn a_feed_found_in_the_window_is_not_written_by_a_freeze_and_the_close_command_closes_it() {
    let world = ready();
    // As a run stopped between its two renames left it.
    let old = world.bytes(FEED).expect("the old file");
    world.github.remove(FEED, "latest.json");
    world.github.set_asset(FEED, PREVIOUS, &old);
    world.github.set_asset(FEED, NEXT, bridge_bytes(&world));
    let writes = world.github.mutation_count();
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("a freeze writes nothing to a window it did not open")
        .to_string();
    assert_eq!(
        said.lines().next().unwrap(),
        "THE FEED feed-alpha HAS NO latest.json: it is in the freeze's window. Close it with exactly: gh workflow run feeds.yml --repo ngvoicu/consensflow --ref main -f operation=close -f channel=alpha -f dry_run=false",
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes, "nothing was written");
    assert_eq!(world.bytes(FEED), None);
    // The one closing command makes one rename and nothing else.
    world.close(Channel::Alpha).expect("close");
    assert_eq!(world.github.mutation_count(), writes + 1);
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    never_deleted_the_stage_while_the_feed_lacked_its_file(&world);
    // And the freeze then finishes what is left.
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_staged_file_with_other_bytes_is_never_renamed_into_place_and_never_deleted_in_the_window() {
    let world = ready();
    let old = world.bytes(FEED).expect("the old file");
    world.github.remove(FEED, "latest.json");
    world.github.set_asset(FEED, PREVIOUS, &old);
    world.github.set_asset(FEED, NEXT, b"half an upload");
    let writes = world.github.mutation_count();
    for refused in [
        world.freeze(Channel::Alpha).map(|_| ()),
        world.close(Channel::Alpha).map(|_| ()),
    ] {
        let said = refused.expect_err("nothing is installed").to_string();
        assert!(
            said.starts_with("THE FEED feed-alpha HAS NO latest.json"),
            "{said}"
        );
    }
    assert_eq!(world.github.mutation_count(), writes, "nothing was written");
    assert_eq!(world.bytes(FEED), None, "the junk is not the feed");
    assert!(names(&world).contains(&NEXT.to_string()), "the stage stays");
}

/// The window this run opened, with the staged file replaced before it is closed: the run does
/// not put those bytes in the feed's place.
#[test]
fn a_staged_file_replaced_while_the_run_has_the_window_open_is_not_renamed_into_place() {
    let world = ready();
    world.github.arm(
        "the staged file replaced",
        When::Call("-f name=latest.json".to_string()),
        |github| github.set_asset(FEED, NEXT, b"half an upload"),
    );
    let mut failed = false;
    world.github.fail(move |args, _| {
        if !failed && rename_to_latest(args) {
            failed = true;
            return Some("gh: Bad Gateway (HTTP 502)".to_string());
        }
        None
    });
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("nothing else is installed")
        .to_string();
    world.github.clear_fail();
    assert!(
        said.starts_with("THE FEED feed-alpha HAS NO latest.json"),
        "{said}"
    );
    assert_eq!(world.bytes(FEED), None, "the junk is not the feed");
    assert!(names(&world).contains(&NEXT.to_string()), "the stage stays");
}

#[test]
fn a_feed_with_no_latest_json_and_no_staged_file_gets_no_document_installed() {
    let world = ready();
    let old = world.bytes(FEED).expect("the old file");
    world.github.remove(FEED, "latest.json");
    world.github.set_asset(FEED, PREVIOUS, &old);
    let writes = world.github.mutation_count();
    for refused in [
        world.freeze(Channel::Alpha).map(|_| ()),
        world.close(Channel::Alpha).map(|_| ()),
    ] {
        refused.expect_err("no document is put in its place");
    }
    assert_eq!(
        world.github.mutation_count(),
        writes,
        "nothing was uploaded"
    );
    assert_eq!(world.bytes(FEED), None);
}

#[test]
fn the_closing_rename_is_asked_again_and_a_few_failures_do_not_stop_the_freeze() {
    let world = ready();
    let failed = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&failed);
    world.github.fail(move |args, _| {
        (rename_to_latest(args) && counted.fetch_add(1, Ordering::SeqCst) < 3)
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    world
        .freeze(Channel::Alpha)
        .expect("freeze past three failures of the closing rename");
    world.github.clear_fail();
    assert_eq!(failed.load(Ordering::SeqCst), 4);
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
}

#[test]
fn a_closing_rename_that_never_holds_fails_with_the_close_command_in_the_first_line_and_close_restores_it(
) {
    let world = ready();
    // The closing rename (of the staged file) never holds; putting the old file back would.
    let handle = world.github.handle();
    world.github.fail(move |args, _| {
        let staged = handle.asset_id(FEED, NEXT)?;
        (rename_to_latest(args)
            && args
                .join(" ")
                .contains(&format!("/releases/assets/{staged} ")))
        .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("the window stays open")
        .to_string();
    let first = said.lines().next().unwrap();
    assert!(
        first.starts_with("THE FEED feed-alpha HAS NO latest.json"),
        "{first}"
    );
    assert!(first.contains("gh workflow run feeds.yml --repo ngvoicu/consensflow --ref main -f operation=close -f channel=alpha -f dry_run=false"), "{first}");
    world.github.clear_fail();
    assert_eq!(world.bytes(FEED), None, "the feed is in the window");
    assert!(world
        .github
        .names(FEED)
        .unwrap()
        .contains(&PREVIOUS.to_string()));
    assert!(
        world
            .github
            .names(FEED)
            .unwrap()
            .contains(&NEXT.to_string()),
        "the staged file stays"
    );
    world
        .freeze_attended(Channel::Alpha)
        .expect("the close command, then the freeze, restore the file");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_process_that_stops_between_the_two_renames_leaves_the_window_and_close_closes_it() {
    // Which call is the first rename, in a clean run.
    let probe = ready();
    let start = probe.github.calls().len();
    probe.freeze(Channel::Alpha).expect("clean");
    let at = probe
        .github
        .calls()
        .iter()
        .skip(start)
        .position(|args| rename_any(args))
        .expect("a rename")
        + start;
    let world = ready();
    let offset = world.github.calls().len();
    assert_eq!(offset, start, "the same road to the freeze");
    world.github.stop_at(at, true);
    let stopped = catch_unwind(AssertUnwindSafe(|| world.freeze(Channel::Alpha)));
    assert!(stopped.is_err_and(|payload| payload.is::<Stopped>()));
    world.github.clear_fail();
    assert_eq!(world.bytes(FEED), None, "stopped inside the window");
    let writes = world.github.mutation_count();
    world
        .freeze(Channel::Alpha)
        .expect_err("a rerun writes nothing to it");
    assert_eq!(world.github.mutation_count(), writes);
    world
        .close(Channel::Alpha)
        .expect("the one command closes it");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    world
        .freeze(Channel::Alpha)
        .expect("and the freeze finishes");
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_lost_answer_of_the_first_rename_with_an_unreadable_state_is_closed_by_trying_the_second_first()
{
    let world = ready();
    let applied = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&applied);
    // The first rename takes effect and its answer is lost.
    world.github.fail_after(move |args, _| {
        (rename_any(args) && first.fetch_add(1, Ordering::SeqCst) == 0)
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    // And the next three reads of the listing fail.
    let reads = Arc::new(AtomicUsize::new(0));
    let after = Arc::clone(&applied);
    let counted = Arc::clone(&reads);
    world.github.fail(move |args, _| {
        let call = args.join(" ");
        (after.load(Ordering::SeqCst) >= 1
            && call.contains("releases?per_page")
            && counted.fetch_add(1, Ordering::SeqCst) < 3)
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    world.freeze(Channel::Alpha).expect("freeze");
    world.github.clear_fail();
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_name_taken_answer_to_the_second_rename_says_the_first_is_not_done_and_it_is_done_then_the_second(
) {
    let world = ready();
    let first = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&first);
    // The first rename fails with no effect; then the listing cannot be read for a while.
    world.github.fail(move |args, _| {
        let call = args.join(" ");
        if rename_any(args) && counted.fetch_add(1, Ordering::SeqCst) == 0 {
            return Some("gh: Bad Gateway (HTTP 502)".to_string());
        }
        (counted.load(Ordering::SeqCst) == 1 && call.contains("releases?per_page"))
            .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    // The first listing after the failed rename fails once; the freeze reads again and goes on.
    let done = world.freeze(Channel::Alpha);
    world.github.clear_fail();
    if done.is_err() {
        world.freeze(Channel::Alpha).expect("the rerun finishes");
    }
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert_eq!(names(&world), ["latest.json"]);
}

#[test]
fn a_feed_that_holds_something_no_freeze_made_is_not_changed() {
    let world = ready();
    world.github.set_asset(FEED, "notes.txt", b"somebody's");
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("a stray file")
        .to_string();
    assert!(said.contains("notes.txt"), "{said}");
    assert_eq!(world.served(FEED).as_deref(), Some(ALPHA_BEFORE));
}

#[test]
fn a_feed_naming_a_release_that_is_not_there_is_not_frozen() {
    let world = ready();
    world.github.set_asset(
        FEED,
        "latest.json",
        cf_publish::testing::latest_json("3.0.2-alpha.2", "invented"),
    );
    let writes = world.github.mutation_count();
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("no such release")
        .to_string();
    assert!(said.contains("v3.0.2-alpha.2 is not public"), "{said}");
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn a_feed_serving_another_file_than_an_earlier_releases_is_not_frozen() {
    let world = ready();
    world.github.set_asset(
        FEED,
        "latest.json",
        cf_publish::testing::latest_json(ALPHA_BEFORE, "invented"),
    );
    let writes = world.github.mutation_count();
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("not an earlier release's")
        .to_string();
    assert!(
        said.contains("is not the latest.json of the release")
            || said.contains("not an earlier release's"),
        "{said}"
    );
    assert_eq!(world.github.mutation_count(), writes);
}

#[test]
fn the_title_is_written_after_the_proof_and_once() {
    let world = ready();
    world.freeze(Channel::Alpha).expect("freeze");
    assert_eq!(world.github.title(FEED), "Alpha update feed, pinned");
    assert!(world
        .github
        .notes(FEED)
        .contains("Pinned to ConsensFlow 3.0.2-alpha.3"));
    assert!(
        world
            .github
            .notes(FEED)
            .contains("raw.githubusercontent.com")
            || world
                .github
                .notes(FEED)
                .contains("/refs/heads/feeds/alpha/latest.json")
    );
}

// ---- the window is one call wide (T-2173, 29) ----

#[test]
fn the_closing_rename_is_the_very_next_call_after_the_opening_one() {
    let world = ready();
    let start = world.github.calls().len();
    world.freeze(Channel::Alpha).expect("freeze");
    let calls = world.github.calls();
    let renames: Vec<usize> = calls
        .iter()
        .enumerate()
        .skip(start)
        .filter(|(_, args)| rename_any(args))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(renames.len(), 2, "{renames:?}");
    assert_eq!(
        renames[1],
        renames[0] + 1,
        "a call came between the two renames: {:?}",
        &calls[renames[0]..=renames[1]]
    );
    assert!(rename_to_latest(&calls[renames[1]]));
}

#[test]
fn close_is_stopped_by_a_failing_read_of_what_it_serves_and_by_no_other() {
    // A run stopped at the opening rename. A read of what `close` serves that fails stops it, with
    // nothing written; a read of anything else is said, and the window is closed.
    let probe = ready();
    let start = probe.github.calls().len();
    probe.freeze(Channel::Alpha).expect("clean");
    let at = probe
        .github
        .calls()
        .iter()
        .skip(start)
        .position(|args| rename_any(args))
        .unwrap()
        + start;
    let world = ready();
    world.github.stop_at(at, true);
    let stopped = catch_unwind(AssertUnwindSafe(|| world.freeze(Channel::Alpha)));
    assert!(stopped.is_err_and(|payload| payload.is::<Stopped>()));
    world.github.clear_fail();
    assert_eq!(world.bytes(FEED), None, "stopped inside the window");
    let archive = world
        .github
        .asset_id(
            &format!("v{GUARD}"),
            &cf_publish::testing::archive_name(GUARD),
        )
        .expect("the bridge's archive");
    world.github.fail_endpoint(
        &format!("/releases/assets/{archive}"),
        "gh: Service Unavailable (HTTP 503)",
    );
    let writes = world.github.mutation_count();
    let said = world
        .close(Channel::Alpha)
        .expect_err("what it serves cannot be read");
    assert!(said.message().starts_with("THE FEED feed-alpha"), "{said}");
    assert_eq!(world.github.mutation_count(), writes);
    world.github.clear_fail();
    world
        .github
        .fail_endpoint("rules/branches", "gh: Service Unavailable (HTTP 503)");
    let closed = world
        .close(Channel::Alpha)
        .expect("the rules are no file it serves");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    assert!(
        closed.elsewhere.iter().any(|said| said.contains("rules")),
        "{:?}",
        closed.elsewhere
    );
}

#[test]
fn recovery_does_not_read_the_previous_file_so_its_failing_read_stops_nothing() {
    let probe = ready();
    let start = probe.github.calls().len();
    probe.freeze(Channel::Alpha).expect("clean");
    let at = probe
        .github
        .calls()
        .iter()
        .skip(start)
        .position(|args| rename_any(args))
        .unwrap()
        + start;
    let world = ready();
    world.github.stop_at(at, true);
    let stopped = catch_unwind(AssertUnwindSafe(|| world.freeze(Channel::Alpha)));
    assert!(stopped.is_err_and(|payload| payload.is::<Stopped>()));
    world.github.clear_fail();
    // Only the read of `latest.previous.json` fails.
    let handle = world.github.handle();
    let previous = handle.asset_id(FEED, PREVIOUS).expect("the previous file");
    world.github.fail_endpoint(
        &format!("/releases/assets/{previous}"),
        "gh: Service Unavailable (HTTP 503)",
    );
    world
        .close(Channel::Alpha)
        .expect("close needs no byte of it");
    assert_eq!(world.bytes(FEED), Some(bridge_bytes(&world)));
    world.github.clear_fail();
}

#[test]
fn a_bridge_document_that_changed_after_the_window_opened_is_not_installed() {
    // The candidate is mutable: the bridge tag's `latest.json` is replaced by a later release's
    // document (declaring 26.0) after the freeze opened the window.
    let probe = ready();
    let start = probe.github.calls().len();
    probe.freeze(Channel::Alpha).expect("clean");
    let at = probe
        .github
        .calls()
        .iter()
        .skip(start)
        .position(|args| rename_any(args))
        .unwrap()
        + start;
    let world = ready();
    world.github.stop_at(at, true);
    let stopped = catch_unwind(AssertUnwindSafe(|| world.freeze(Channel::Alpha)));
    assert!(stopped.is_err_and(|payload| payload.is::<Stopped>()));
    world.github.clear_fail();
    let changed = world
        .latest(GUARD)
        .replace("\"notes\":\"notes\"", "\"notes\":\"a later document\"");
    assert_ne!(changed, world.latest(GUARD));
    world
        .github
        .set_asset(&format!("v{GUARD}"), "latest.json", changed);
    let writes = world.github.mutation_count();
    let said = world
        .close(Channel::Alpha)
        .expect_err("the bridge is not what it was");
    assert!(said.message().starts_with("THE FEED feed-alpha"), "{said}");
    assert_eq!(
        world.github.mutation_count(),
        writes,
        "nothing was installed or deleted"
    );
    assert_eq!(world.bytes(FEED), None);
    assert!(names(&world).contains(&NEXT.to_string()));
}

#[test]
fn a_failure_that_leaves_the_window_says_the_command_to_run_in_its_first_line_before_any_call() {
    let world = ready();
    let handle = world.github.handle();
    world.github.fail(move |args, _| {
        let staged = handle.asset_id(FEED, NEXT)?;
        (rename_to_latest(args)
            && args
                .join(" ")
                .contains(&format!("/releases/assets/{staged} ")))
        .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
    });
    let said = world
        .freeze(Channel::Alpha)
        .expect_err("the window stays open")
        .to_string();
    assert!(
        said.lines()
            .next()
            .unwrap()
            .starts_with("THE FEED feed-alpha HAS NO latest.json"),
        "{said}"
    );
}
