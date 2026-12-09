//! A kept copy and its removal, the ledger's half (leads step 24a, `[LEAD-38]`): the list, the
//! seven refusals of the write that opens a Remove (each writes nothing), the mark and what it
//! keeps out, the write that ends a Remove, a stop's mark settled once, the build folders named
//! and marked at a cancel, and a project's delete naming the branches of removed copies. Git is
//! the engine's: these cases write what the engine would have read.

use cf_ledger::{Freed, LedgerError, NewTask, RemovedCopy, StoppedRemove, KEPT_PAGE};

use crate::fixture::{world, World};

fn refused<T: std::fmt::Debug>(result: Result<T, LedgerError>) -> (String, u16, String) {
    match result {
        Ok(value) => panic!("not refused: {value:?}"),
        Err(LedgerError::Refused(refusal)) => {
            (refusal.code.to_owned(), refusal.status, refusal.message)
        }
        Err(other) => panic!("not a refusal: {other}"),
    }
}

/// Everything the ledger holds of copy `id`, as one line.
fn row(w: &World, id: i64) -> String {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT quote(busy) || quote(busy_task) || quote(busy_by) || quote(busy_since) ||
                    quote(removed_at) || quote(free_build) || quote(made_at) FROM copy WHERE id = ?",
            [id],
            |found| found.get(0),
        )
        .expect("the copy")
}

fn events(w: &World, kind: &str) -> Vec<serde_json::Value> {
    w.ledger
        .sqlite()
        .prepare("SELECT data FROM event WHERE kind = ? ORDER BY id")
        .expect("read")
        .query_map([kind], |found| found.get::<_, String>(0))
        .expect("read")
        .map(|data| serde_json::from_str(&data.expect("data")).expect("json"))
        .collect()
}

/// The notes queued for the person, and for anyone else.
fn notes(w: &World) -> Vec<(String, Option<i64>, String)> {
    w.ledger
        .sqlite()
        .prepare(
            "SELECT p.handle, t.number, m.body FROM message m JOIN participant p ON p.id = m.recipient_id
               LEFT JOIN task t ON t.id = m.task_id
              WHERE m.kind = 'note' AND m.body LIKE '%copy%' ORDER BY m.id",
        )
        .expect("read")
        .query_map([], |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?)))
        .expect("read")
        .map(Result::unwrap)
        .collect()
}

/// A worker's task at work in a copy of its own, named and made: its number, its window and
/// its copy.
fn at_work(w: &mut World) -> (i64, String, i64) {
    let (number, session) = w.at_work("worker");
    let copy = w.work(number).expect("its copy");
    w.name(copy, &format!("cf/T-{number}"), true);
    (number, session, copy)
}

/// A worker's task done and accepted, its copy kept: its number and its copy.
fn accepted(w: &mut World) -> (i64, i64) {
    let (number, _, copy) = at_work(w);
    w.finish(number);
    w.accept(number);
    assert_eq!(w.state(number), "accepted");
    (number, copy)
}

#[test]
fn with_no_copy_row_the_list_is_empty() {
    let w = world();
    let page = w.ledger.kept_copies(w.project, None).unwrap();
    assert!(page.copies.is_empty());
    assert_eq!((page.next, page.total), (None, 0));
    let said = serde_json::to_value(&page).unwrap();
    assert_eq!(said, serde_json::json!({ "copies": [], "total": 0 }));
    let (code, _, words) = refused(w.ledger.kept_copies(w.project + 9, None));
    assert_eq!(code, "unknown-project");
    assert_eq!(words, format!("no project {}", w.project + 9));
}

#[test]
fn the_list_says_the_ledgers_facts_of_each_kept_copy_and_leaves_out_removed_and_unnamed_ones() {
    let mut w = world().on();
    let (working, _, worked_in) = at_work(&mut w);
    let (unnamed, _) = w.at_work("worker");
    let (never_made, _) = w.at_work("worker");
    let unmade = w.work(never_made).unwrap();
    w.name(unmade, "cf/T-unmade", false);
    let (done, gone) = accepted(&mut w);
    w.set(&format!(
        "UPDATE copy SET removed_at = 'x' WHERE id = {gone}"
    ));
    w.set(&format!(
        "UPDATE copy SET carried = '[{{\"path\":\"CLAUDE.md\",\"sha256\":\"ab\"}},{{\"path\":\"node_modules\"}}]', free_build = 1 WHERE id = {worked_in}"
    ));
    let page = w.ledger.kept_copies(w.project, None).unwrap();
    assert_eq!(page.total, 2);
    let listed: Vec<i64> = page.copies.iter().map(|copy| copy.task).collect();
    assert_eq!(listed, [working, never_made]);
    let first = &page.copies[0];
    assert_eq!(first.id, worked_in);
    assert_eq!(first.state.as_deref(), Some("queued"));
    assert_eq!(first.title.as_deref(), Some("A worker's task"));
    assert_eq!(first.at_work, [working]);
    assert_eq!(first.carried, 2);
    assert!(first.free_build);
    assert_eq!(first.made_at.as_deref(), Some("x"));
    assert_eq!(first.removed_at, None);
    assert_eq!(page.copies[1].made_at, None);
    let _ = (unnamed, done);
    // A task deleted: no title and no state.
    w.set(&format!(
        "UPDATE task SET deleted_at = 'x' WHERE number = {never_made}"
    ));
    let page = w.ledger.kept_copies(w.project, None).unwrap();
    assert_eq!(page.copies[1].title, None);
    assert_eq!(page.copies[1].state, None);
    // The removed copy is read by itself, with when it went.
    let kept = w.ledger.kept_copy(w.project, gone).unwrap();
    assert_eq!(kept.view.removed_at.as_deref(), Some("x"));
}

#[test]
fn a_page_holds_two_hundred_and_names_the_next() {
    let w = world();
    w.ledger
        .sqlite()
        .execute(
            "WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM n WHERE i < 205)
             INSERT INTO copy (project_id, task_number, folder, branch, base, named_at, created_at)
             SELECT ?1, 1000 + i, '/c/' || i, 'cf/' || i, 'b', 'x', 'x' FROM n",
            [w.project],
        )
        .unwrap();
    let first = w.ledger.kept_copies(w.project, None).unwrap();
    assert_eq!(first.copies.len(), usize::try_from(KEPT_PAGE).unwrap());
    assert_eq!(first.total, 205);
    let next = first.next.expect("a next page");
    assert_eq!(next, first.copies.last().unwrap().id);
    let second = w.ledger.kept_copies(w.project, Some(next)).unwrap();
    assert_eq!(second.copies.len(), 5);
    assert_eq!(second.next, None);
    assert_eq!(second.copies[0].title, None, "no task 1001");
}

#[test]
fn each_refusal_of_the_remove_writes_nothing_and_is_said_in_its_words() {
    let mut w = world().on();
    // 1: no such copy.
    let (code, status, words) = refused(w.ledger.begin_remove(w.project, 999));
    assert_eq!(
        (code.as_str(), status, words.as_str()),
        ("unknown-copy", 404, "no copy 999")
    );
    // 2: never made.
    let (unmade_task, _) = w.at_work("worker");
    let unmade = w.work(unmade_task).unwrap();
    w.name(unmade, "cf/T-x", false);
    let before = row(&w, unmade);
    let (code, status, words) = refused(w.ledger.begin_remove(w.project, unmade));
    assert_eq!((code.as_str(), status), ("not-made", 409));
    assert_eq!(
        words,
        format!("T-{unmade_task}'s copy was never made: there is no folder to remove")
    );
    assert_eq!(row(&w, unmade), before);
    // 3: removed already.
    let (done, gone) = accepted(&mut w);
    w.set(&format!(
        "UPDATE copy SET removed_at = 'x' WHERE id = {gone}"
    ));
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, gone));
    assert_eq!(code, "already-removed");
    assert_eq!(
        words,
        format!("T-{done}'s copy was removed already: its branch cf/T-{done} is still in the repository")
    );
    // 4: marked by an accept.
    let (number, kept) = accepted(&mut w);
    w.set(&format!(
        "UPDATE copy SET busy = 'accept', busy_task = {number} WHERE id = {kept}"
    ));
    let before = row(&w, kept);
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, kept));
    assert_eq!(code, "copy-busy");
    assert!(words.contains("held by the accept of"), "{words}");
    assert_eq!(row(&w, kept), before);
    w.set(&format!(
        "UPDATE copy SET busy = 'land', busy_task = {number} WHERE id = {kept}"
    ));
    let (_, _, words) = refused(w.ledger.begin_remove(w.project, kept));
    assert!(words.contains("held by the landing of"), "{words}");
    w.set(&format!(
        "UPDATE copy SET busy = NULL, busy_task = NULL WHERE id = {kept}"
    ));
    // 5: a task at work in it.
    let (working, _, busy) = at_work(&mut w);
    let before = row(&w, busy);
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, busy));
    assert_eq!(code, "copy-in-use");
    assert_eq!(
        words,
        format!(
            "T-{working} is at work in T-{working}'s copy: remove it once T-{working} is finished"
        )
    );
    assert_eq!(row(&w, busy), before);
    // 6: done and not accepted.
    w.finish(working);
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, busy));
    assert_eq!(code, "work-not-decided");
    assert_eq!(
        words,
        format!("T-{working} is done and not accepted: its accept brings its work in from this copy. Accept or cancel T-{working}, then remove it")
    );
    assert_eq!(row(&w, busy), before);
    // Cancelled, it is removable, but never through another project.
    w.ledger.cancel_task(w.project, working, "chief").unwrap();
    let other = w.other_project();
    let before = row(&w, busy);
    let (code, status, words) = refused(w.ledger.begin_remove(other, busy));
    assert_eq!(
        (code.as_str(), status, words.as_str()),
        ("unknown-copy", 404, format!("no copy {busy}").as_str())
    );
    assert_eq!(row(&w, busy), before);
    let (code, _, _) = refused(w.ledger.remove_refusals(other, busy));
    assert_eq!(code, "unknown-copy");
    w.ledger.begin_remove(w.project, busy).unwrap();
}

#[test]
fn an_accept_bringing_work_into_a_copy_refuses_its_remove() {
    let mut w = world().on();
    let (feature, fcopy) = w.feature(true);
    let fcopy = fcopy.unwrap();
    w.name(fcopy, &format!("cf/T-{feature}"), true);
    let other = w.under("worker", feature);
    w.assign(other);
    let kept = w.work(other).expect("its copy");
    assert_eq!(w.copy(Some(kept)).into, Some(fcopy));
    w.name(kept, &format!("cf/T-{other}"), true);
    w.set(&format!(
        "UPDATE task SET state = 'cancelled' WHERE number = {other};
         UPDATE task SET state = 'accepted' WHERE number = {feature};
         UPDATE copy SET busy = 'accept', busy_task = {other} WHERE id = {kept}"
    ));
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, fcopy));
    assert_eq!(code, "copy-busy");
    assert_eq!(
        words,
        format!("T-{other}'s work is being brought into T-{feature}'s branch: try again once its accept ends")
    );
}

#[test]
fn a_features_own_copy_is_removed_only_once_it_is_decided_landed_and_its_tasks_finished() {
    let mut w = world().on();
    let (feature, fcopy) = w.feature(true);
    let fcopy = fcopy.unwrap();
    w.name(fcopy, &format!("cf/T-{feature}"), true);
    let under = w.under("worker", feature);
    let before = row(&w, fcopy);
    // Not accepted or cancelled.
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, fcopy));
    assert_eq!(code, "feature-in-use");
    assert_eq!(
        words,
        format!("T-{feature} is a feature that is not accepted or cancelled: its folder is where it is changed and landed from")
    );
    // Accepted, a landing pending.
    w.set(&format!(
        "UPDATE task SET state = 'accepted' WHERE number = {feature}"
    ));
    w.set(&format!(
        "INSERT INTO landing_attempt (copy_id, owner, head, target, branch) VALUES ({fcopy}, 'chief', 'h', 't', 'main')"
    ));
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, fcopy));
    assert_eq!(code, "feature-in-use");
    assert_eq!(
        words,
        format!("T-{feature}'s landing is not settled: remove its copy once it has landed or was declined")
    );
    w.set("DELETE FROM landing_attempt");
    // A task under it not finished.
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, fcopy));
    assert_eq!(code, "feature-in-use");
    assert_eq!(
        words,
        format!("T-{under}, under T-{feature}, is not finished: its accept brings its work into this folder")
    );
    assert_eq!(row(&w, fcopy), before);
    // The look reads them all at once.
    w.set(&format!(
        "UPDATE task SET state = 'working' WHERE number = {feature}"
    ));
    let all = w.ledger.remove_refusals(w.project, fcopy).unwrap();
    let codes: Vec<&str> = all.iter().filter_map(LedgerError::code).collect();
    assert_eq!(codes, ["feature-in-use", "feature-in-use"]);
    w.set(&format!(
        "UPDATE task SET state = 'cancelled' WHERE number IN ({feature}, {under})"
    ));
    assert!(w
        .ledger
        .remove_refusals(w.project, fcopy)
        .unwrap()
        .is_empty());
    let plan = w.ledger.begin_remove(w.project, fcopy).unwrap();
    assert_eq!(plan.copy.busy.as_deref(), Some("remove"));
}

#[test]
fn the_mark_is_the_persons_and_names_every_window_of_the_copy_departed_ones_too() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    let windows: Vec<i64> = {
        let db = w.ledger.sqlite();
        db.prepare("SELECT id FROM participant WHERE copy_id = ? ORDER BY id")
            .unwrap()
            .query_map([copy], |found| found.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert!(!windows.is_empty());
    w.set(&format!(
        "UPDATE participant SET left_at = 'x' WHERE copy_id = {copy}"
    ));
    let plan = w.ledger.begin_remove(w.project, copy).unwrap();
    assert_eq!(plan.windows, windows);
    let (busy, task, by, since): (String, i64, String, Option<String>) = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT busy, busy_task, busy_by, busy_since FROM copy WHERE id = ?",
            [copy],
            |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?, found.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (busy.as_str(), task, by.as_str()),
        ("remove", number, "human")
    );
    assert!(since.is_some());
    // A second Remove meets the mark.
    let (code, _, words) = refused(w.ledger.begin_remove(w.project, copy));
    assert_eq!(code, "copy-busy");
    assert_eq!(
        words,
        format!("T-{number}'s copy is being removed: try again once it ends")
    );
}

#[test]
fn the_mark_keeps_out_a_follow_up_a_reopen_and_a_resume_and_lets_a_cancel_through() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    w.ledger.begin_remove(w.project, copy).unwrap();
    let removal = format!("T-{number}'s copy is being removed: try again once it ends");
    let (code, _, words) = refused(w.follow_up(number, &[]));
    assert_eq!(code, "copy-busy");
    assert_eq!(words, removal);
    // A reopen and a resume of a task of the copy that is Done or paused (its states set here:
    // a Done one refuses the Remove itself).
    w.set(&format!(
        "UPDATE task SET state = 'done' WHERE number = {number}"
    ));
    let (code, _, words) = refused(w.ledger.reopen_task(w.project, number, "chief", "again"));
    assert_eq!(code, "copy-busy");
    assert_eq!(words, removal);
    w.set(&format!(
        "UPDATE task SET state = 'paused' WHERE number = {number}"
    ));
    let (code, _, words) = refused(w.ledger.resume_task(w.project, number, Some("chief"), "go"));
    assert_eq!(code, "copy-busy");
    assert_eq!(words, removal);
    // What would work in the copy is held, and the accept's own check names the removal.
    assert_eq!(
        w.ledger.held_by_an_accept(w.project, number).unwrap(),
        Some(number)
    );
    w.set(&format!(
        "UPDATE task SET state = 'done' WHERE number = {number}"
    ));
    let (code, _, words) = refused(w.ledger.begin_accept(w.project, number, "chief", None));
    assert_eq!(code, "copy-busy");
    assert_eq!(words, removal);
    // A cancel passes, as during a landing.
    w.ledger.cancel_task(w.project, number, "chief").unwrap();
    // The removal ends: the hold is gone.
    w.ledger.copy_removed(copy, None).unwrap();
    assert_eq!(w.ledger.held_by_an_accept(w.project, number).unwrap(), None);
}

#[test]
fn a_follow_up_waiting_for_the_copy_goes_once_the_mark_clears() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    // A follow-up that waits for a need: open, so no task is at work in the copy.
    let (need, _) = w.at_work("advisor");
    let follow = w.follow_up(number, &[need]).unwrap().task.number;
    assert_eq!(w.state(follow), "open");
    w.ledger.begin_remove(w.project, copy).unwrap();
    assert_eq!(
        w.ledger.held_by_an_accept(w.project, follow).unwrap(),
        Some(number)
    );
    // Its need is met while the mark holds the copy: it stays.
    w.finish(need);
    w.accept(need);
    assert_eq!(w.state(follow), "open");
    w.ledger
        .copy_removed(copy, Some(&RemovedCopy::default()))
        .unwrap();
    assert_eq!(w.ledger.held_by_an_accept(w.project, follow).unwrap(), None);
    assert_eq!(w.state(follow), "queued");
}

#[test]
fn the_end_of_a_remove_marks_the_row_or_clears_the_mark_and_only_its_own_mark() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    // Not marked: refused, nothing written.
    let before = row(&w, copy);
    let (code, _, words) = refused(w.ledger.copy_removed(copy, None));
    assert_eq!(code, "not-marked");
    assert_eq!(
        words,
        format!("T-{number}'s copy is not marked for this removal: nothing was written")
    );
    w.set(&format!(
        "UPDATE copy SET busy = 'accept', busy_task = {number} WHERE id = {copy}"
    ));
    let (code, _, _) = refused(w.ledger.copy_removed(copy, Some(&RemovedCopy::default())));
    assert_eq!(code, "not-marked");
    w.set(&format!(
        "UPDATE copy SET busy = NULL, busy_task = NULL WHERE id = {copy}"
    ));
    assert_eq!(row(&w, copy), before);
    // Kept: the mark cleared alone.
    w.ledger.begin_remove(w.project, copy).unwrap();
    w.ledger.copy_removed(copy, None).unwrap();
    assert_eq!(row(&w, copy), before);
    assert!(events(&w, "copy.removed").is_empty());
    // Removed, with what was left.
    w.set(&format!("UPDATE copy SET free_build = 1 WHERE id = {copy}"));
    w.ledger.begin_remove(w.project, copy).unwrap();
    w.ledger
        .copy_removed(
            copy,
            Some(&RemovedCopy {
                gone: false,
                left: 3,
            }),
        )
        .unwrap();
    let kept = w.ledger.kept_copy(w.project, copy).unwrap();
    assert!(kept.view.removed_at.is_some());
    assert!(!kept.view.free_build);
    assert_eq!(kept.view.busy, None);
    assert_eq!(
        events(&w, "copy.removed"),
        [serde_json::json!({
            "copy": copy, "task": number, "folder": format!("/copies/cf/T-{number}"),
            "branch": format!("cf/T-{number}"), "left": 3
        })]
    );
    // Its branch is named still, and a second Remove is `already-removed`.
    let (code, _, _) = refused(w.ledger.begin_remove(w.project, copy));
    assert_eq!(code, "already-removed");
    assert!(w
        .ledger
        .kept_copies(w.project, None)
        .unwrap()
        .copies
        .is_empty());
}

#[test]
fn a_stop_during_a_remove_is_settled_once_with_one_note_to_the_person() {
    let mut w = world().on();
    let (gone_task, gone) = accepted(&mut w);
    let (kept_task, kept) = accepted(&mut w);
    let (unread_task, unread) = accepted(&mut w);
    for copy in [gone, kept, unread] {
        w.ledger.begin_remove(w.project, copy).unwrap();
    }
    assert_eq!(w.ledger.stopped_removes().unwrap(), [gone, kept, unread]);
    // A stopped accept is not the Remove's: the accept's recovery never reads it.
    assert!(w.ledger.stopped_ids().unwrap().is_empty());
    w.ledger
        .tell_stopped_remove(gone, StoppedRemove::Gone { left: true })
        .unwrap();
    w.ledger
        .tell_stopped_remove(kept, StoppedRemove::Kept)
        .unwrap();
    w.ledger
        .tell_stopped_remove(unread, StoppedRemove::Unread)
        .unwrap();
    assert!(w.ledger.stopped_removes().unwrap().is_empty());
    assert!(w
        .ledger
        .kept_copy(w.project, gone)
        .unwrap()
        .view
        .removed_at
        .is_some());
    assert!(w
        .ledger
        .kept_copy(w.project, kept)
        .unwrap()
        .view
        .removed_at
        .is_none());
    assert_eq!(w.ledger.kept_copy(w.project, kept).unwrap().view.busy, None);
    let told = notes(&w);
    assert_eq!(
        told,
        [
            (
                "human".to_owned(),
                Some(gone_task),
                format!("ConsensFlow stopped while it was removing T-{gone_task}'s copy. git no longer lists /copies/cf/T-{gone_task} as a worktree, so the copy is marked removed. Its branch cf/T-{gone_task} stays. The folder still holds files: delete it by hand.")
            ),
            (
                "human".to_owned(),
                Some(kept_task),
                format!("ConsensFlow stopped while it was removing T-{kept_task}'s copy. /copies/cf/T-{kept_task} is still its worktree, and nothing was marked. Files ConsensFlow had carried into it may be gone. Remove it again in Project settings.")
            ),
            (
                "human".to_owned(),
                Some(unread_task),
                format!("ConsensFlow stopped while it was removing T-{unread_task}'s copy. What git has of /copies/cf/T-{unread_task} could not be read, and nothing was marked. Look there, then remove it again in Project settings.")
            ),
        ]
    );
    assert_eq!(
        events(&w, "copy.stopped"),
        [
            serde_json::json!({ "copy": gone, "remove": true, "removed": true }),
            serde_json::json!({ "copy": kept, "remove": true, "removed": false }),
            serde_json::json!({ "copy": unread, "remove": true, "removed": false }),
        ]
    );
    // Told once: a second settle finds no mark and writes nothing.
    w.ledger
        .tell_stopped_remove(gone, StoppedRemove::Kept)
        .unwrap();
    assert_eq!(notes(&w).len(), 3);
}

#[test]
fn build_folders_are_named_made_normal_and_refused_whole() {
    let mut w = world();
    let (code, status, words) = refused(
        w.ledger
            .set_build_folders(w.project, &["target".into(), "../out".into()]),
    );
    assert_eq!((code.as_str(), status), ("invalid-build-folder", 400));
    assert_eq!(
        words,
        "\"../out\" is not a folder inside the project: it steps out of, or around, the project's folder"
    );
    let project = w.ledger.project(w.project).unwrap().unwrap();
    assert_eq!(project.copies, None, "nothing written");
    let project = w
        .ledger
        .set_build_folders(
            w.project,
            &["target/".into(), "app\\dist".into(), "target".into()],
        )
        .unwrap();
    assert_eq!(
        project.copies.unwrap().build_folders,
        ["target", "app/dist"]
    );
    assert_eq!(
        events(&w, "project.build_folders"),
        [serde_json::json!({ "folders": ["target", "app/dist"] })]
    );
    let project = w.ledger.set_build_folders(w.project, &[]).unwrap();
    assert_eq!(project.copies, None);
    let (code, _, words) = refused(w.ledger.set_build_folders(w.project + 5, &[]));
    assert_eq!(code, "unknown-project");
    assert_eq!(words, format!("no project {}", w.project + 5));
}

fn free_build(w: &World, copy: i64) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT free_build FROM copy WHERE id = ?",
            [copy],
            |found| found.get(0),
        )
        .unwrap()
}

/// The settle's note and its write are one: a write that fails leaves the mark for the next
/// start and queues no note (contract 3.7, section 7.11).
#[test]
fn a_settle_whose_write_fails_leaves_the_mark_and_no_note() {
    let mut w = world().on();
    let (_, copy) = accepted(&mut w);
    w.ledger.begin_remove(w.project, copy).unwrap();
    let before = row(&w, copy);
    w.set(
        "CREATE TRIGGER no_note BEFORE INSERT ON message
           BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
    );
    for seen in [
        StoppedRemove::Gone { left: false },
        StoppedRemove::Kept,
        StoppedRemove::Unread,
    ] {
        let failed = w.ledger.tell_stopped_remove(copy, seen);
        assert!(failed.is_err(), "{seen:?}: {failed:?}");
        assert_eq!(row(&w, copy), before, "{seen:?}: the mark as it was");
        assert!(notes(&w).is_empty());
        assert!(events(&w, "copy.stopped").is_empty());
    }
    assert_eq!(w.ledger.stopped_removes().unwrap(), [copy]);
    w.set("DROP TRIGGER no_note;");
    w.ledger
        .tell_stopped_remove(copy, StoppedRemove::Kept)
        .unwrap();
    assert_eq!(notes(&w).len(), 1);
    assert!(w.ledger.stopped_removes().unwrap().is_empty());
}

#[test]
fn a_cancel_marks_its_copys_build_folders_only_where_the_project_names_one() {
    let mut w = world().on();
    let (first, _, first_copy) = at_work(&mut w);
    w.ledger.cancel_task(w.project, first, "chief").unwrap();
    assert_eq!(free_build(&w, first_copy), 0, "no build folder named");
    w.ledger
        .set_build_folders(w.project, &["target".into()])
        .unwrap();
    let (second, _, second_copy) = at_work(&mut w);
    w.ledger.cancel_task(w.project, second, "chief").unwrap();
    assert_eq!(free_build(&w, second_copy), 1);
    assert_eq!(
        w.ledger
            .builds_to_free()
            .unwrap()
            .iter()
            .map(|copy| copy.id)
            .collect::<Vec<_>>(),
        [second_copy]
    );
    // One never made is not marked.
    let (unmade_task, _) = w.at_work("worker");
    let unmade = w.work(unmade_task).unwrap();
    w.name(unmade, "cf/T-u", false);
    w.ledger
        .cancel_task(w.project, unmade_task, "chief")
        .unwrap();
    assert_eq!(free_build(&w, unmade), 0);
    // A feature's own copy is marked at its cancel.
    let (feature, fcopy) = w.feature(true);
    let fcopy = fcopy.unwrap();
    w.name(fcopy, &format!("cf/T-{feature}"), true);
    w.ledger.cancel_task(w.project, feature, "chief").unwrap();
    assert_eq!(free_build(&w, fcopy), 1);
}

#[test]
fn a_freeing_ends_with_one_write_and_tells_the_person_once_of_what_it_left() {
    let mut w = world().on();
    w.ledger
        .set_build_folders(w.project, &["target".into(), "dist".into()])
        .unwrap();
    let (number, _, copy) = at_work(&mut w);
    w.ledger.cancel_task(w.project, number, "chief").unwrap();
    w.ledger
        .build_freed(
            copy,
            &Freed {
                freed: vec!["target".into()],
                left: vec![("dist".into(), "git does not ignore it")],
            },
        )
        .unwrap();
    assert_eq!(free_build(&w, copy), 0);
    assert!(w.ledger.builds_to_free().unwrap().is_empty());
    assert_eq!(
        events(&w, "copy.build_freed"),
        [serde_json::json!({
            "copy": copy, "task": number, "freed": ["target"],
            "left": [{ "folder": "dist", "why": "git does not ignore it" }]
        })]
    );
    let told: Vec<_> = notes(&w)
        .into_iter()
        .filter(|(_, _, body)| body.contains("build folders"))
        .collect();
    assert_eq!(
        told,
        [(
            "human".to_owned(),
            Some(number),
            format!("T-{number} was cancelled, and ConsensFlow did not free these build folders in its copy /copies/cf/T-{number}: dist (git does not ignore it). It does not try again: delete them by hand.")
        )]
    );
}

#[test]
fn a_removed_copys_branch_is_named_by_the_projects_delete() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    w.ledger.begin_remove(w.project, copy).unwrap();
    w.ledger
        .copy_removed(copy, Some(&RemovedCopy::default()))
        .unwrap();
    w.set("UPDATE project SET state = 'suspended'");
    let deleted = w.ledger.delete_project(w.project).unwrap();
    assert_eq!(deleted.copies.len(), 1);
    assert_eq!(deleted.copies[0].task, number);
    assert_eq!(
        deleted.copies[0].branch.as_deref(),
        Some(format!("cf/T-{number}").as_str())
    );
    assert!(deleted.copies[0].removed_at.is_some());
    let said = serde_json::to_value(&deleted).unwrap();
    assert!(said["copies"][0]["removedAt"].is_string());
}

#[test]
fn the_tasks_new_work_is_refused_its_copy_while_a_remove_holds_it() {
    let mut w = world().on();
    let (number, copy) = accepted(&mut w);
    w.ledger.begin_remove(w.project, copy).unwrap();
    // A review --of it is held, and given no window while the mark is on.
    let review = w
        .create(NewTask {
            from: "chief".into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            of: Some(number),
            body: "Review it".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    assert_eq!(
        w.ledger.held_by_an_accept(w.project, review).unwrap(),
        Some(number)
    );
}
