//! Who works where (D1a decisions 5 to 8 and 10, the features page's section 2): a session's
//! copy is chosen with the session and written once; a task names the copy its accept has work
//! to bring in.

use cf_ledger::testing::{put_here, put_of, switch_copies};
use cf_ledger::NewTask;

use crate::fixture::{world, Row};

#[test]
fn with_copies_off_and_no_feature_no_row_is_made() {
    let mut w = world();
    let (worker, session) = w.at_work("worker");
    let (integrator, other) = w.at_work("integrator");
    assert_eq!(w.copies(), []);
    assert_eq!((w.window(&session), w.work(worker)), (None, None));
    assert_eq!((w.window(&other), w.work(integrator)), (None, None));
}

#[test]
fn two_workers_tasks_get_two_copies_each_with_its_session() {
    let mut w = world().on();
    let (one, first) = w.at_work("worker");
    let (two, second) = w.at_work("integrator");
    let copies = w.copies();
    assert_eq!(
        copies
            .iter()
            .map(|row| (row.task, row.from, row.into, row.start_from.clone()))
            .collect::<Vec<_>>(),
        [(one, None, None, None), (two, None, None, None)]
    );
    assert_eq!(w.window(&first), Some(copies[0].id));
    assert_eq!(w.work(one), Some(copies[0].id));
    assert_eq!(w.window(&second), Some(copies[1].id));
    assert_eq!(w.work(two), Some(copies[1].id));
}

#[test]
fn a_task_here_an_advisors_a_reviewers_and_the_chiefs_own_step_get_none() {
    let mut w = world().on();
    let here = w.open("worker");
    put_here(&w.ledger, w.project, here);
    let session = w.assign(here);
    let (advice, advisor) = w.at_work("advisor");
    let (review, reviewer) = w.at_work("reviewer");
    let own = w
        .create(NewTask {
            from: "chief".into(),
            to: Some("chief".into()),
            body: "Mend it myself".into(),
            ..NewTask::default()
        })
        .expect("the chief's step")
        .task
        .number;
    assert_eq!(w.copies(), []);
    for (number, handle) in [(here, &session), (advice, &advisor), (review, &reviewer)] {
        assert_eq!(
            (w.window(handle), w.work(number)),
            (None, None),
            "T-{number}"
        );
    }
    assert_eq!((w.window("chief"), w.work(own)), (None, None));
}

#[test]
fn of_another_task_a_session_works_in_its_copy_and_only_a_writer_has_work_to_bring_in() {
    let mut w = world().on();
    let (twelve, _) = w.at_work("worker");
    let copy = w.work(twelve);
    assert!(copy.is_some());
    let review = w.open("reviewer");
    put_of(&w.ledger, w.project, review, twelve);
    let reviewer = w.assign(review);
    let second = w.open("worker");
    put_of(&w.ledger, w.project, second, twelve);
    let writer = w.assign(second);
    assert_eq!(w.copies().len(), 1, "no new copy");
    assert_eq!(w.window(&reviewer), copy);
    assert_eq!(w.work(review), None, "a review has nothing to bring in");
    assert_eq!(w.window(&writer), copy);
    assert_eq!(w.work(second), copy);
}

#[test]
fn a_follow_up_a_reopen_and_the_switch_turned_off_keep_the_sessions_copy() {
    let mut w = world().on();
    let (one, session) = w.at_work("worker");
    let copy = w.work(one);
    w.finish(one);
    // Sent back to the same window.
    w.ledger
        .reopen_task(w.project, one, "chief", "Again")
        .expect("reopened");
    assert_eq!((w.window(&session), w.work(one)), (copy, copy));
    w.finish(one);
    w.accept(one);
    switch_copies(&w.ledger, w.project, false);
    let next = w.follow_up(one, &[]).expect("a follow-up").task;
    assert_eq!(next.assignee.as_deref(), Some(session.as_str()));
    assert_eq!((w.window(&session), w.work(next.number)), (copy, copy));
    assert_eq!(w.copies().len(), 1);
}

#[test]
fn a_reviewers_follow_up_has_no_work_to_bring_in() {
    let mut w = world().on();
    let (twelve, _) = w.at_work("worker");
    let review = w.open("reviewer");
    put_of(&w.ledger, w.project, review, twelve);
    w.assign(review);
    w.finish(review);
    w.accept(review);
    let next = w.follow_up(review, &[]).expect("a follow-up").task.number;
    assert_eq!(w.work(next), None);
}

#[test]
fn a_task_given_again_gets_a_new_copy_from_the_old_ones_branch() {
    let mut w = world().on();
    let (one, _) = w.at_work("worker");
    let old = w.copy(w.work(one));
    w.name(old.id, "cf/T-1", true);
    w.release(one);
    assert_eq!(w.work(one), Some(old.id), "kept while it is on the board");
    // The switch turned off meanwhile: what was committed there is still wanted.
    switch_copies(&w.ledger, w.project, false);
    let session = w.assign(one);
    let new = w.copy(w.work(one));
    assert_ne!(new.id, old.id);
    assert_eq!(w.window(&session), Some(new.id));
    assert_eq!(
        (new.task, new.from, new.start_from.as_deref(), new.into),
        (one, Some(old.id), Some("cf/T-1"), None)
    );
}

#[test]
fn released_before_any_launch_it_starts_where_the_old_one_would_have() {
    let mut w = world().on();
    let (one, _) = w.at_work("worker");
    let old = w.copy(w.work(one));
    // Never named: the project's checked-out commit, as the old one.
    w.release(one);
    w.assign(one);
    let second = w.copy(w.work(one));
    assert_eq!((second.from, second.start_from.clone()), (None, None));
    // Named and not made: the base its names pinned.
    w.name(second.id, "cf/T-1-2", false);
    w.release(one);
    w.assign(one);
    let third = w.copy(w.work(one));
    assert_eq!(
        (third.from, third.start_from.as_deref()),
        (None, Some("base-cf/T-1-2"))
    );
    assert_ne!(second.id, old.id);
    // Not even named, from a pinned start: the same start, and the same copy it came from.
    w.release(one);
    w.assign(one);
    let fourth = w.copy(w.work(one));
    assert_eq!(
        (fourth.from, fourth.start_from.as_deref()),
        (None, Some("base-cf/T-1-2"))
    );
}

#[test]
fn under_a_feature_a_writers_copy_starts_from_the_features_and_is_brought_into_it() {
    // Whatever the project's switch says, and whatever the task says of `--here`.
    let mut w = world();
    let (feature, copy) = w.feature(true);
    let copy = copy.expect("the feature's copy");
    w.name(copy, "cf/T-1", true);
    let first = w.under("worker", feature);
    put_here(&w.ledger, w.project, first);
    let session = w.assign(first);
    let made = w.copy(w.work(first));
    assert_eq!(w.window(&session), Some(made.id));
    assert_eq!(
        made,
        Row {
            id: made.id,
            task: first,
            from: Some(copy),
            into: Some(copy),
            start_from: Some("cf/T-1".into()),
        }
    );
    // Given again, it is brought into the same feature, from what the first one left.
    w.name(made.id, "cf/T-2", true);
    w.release(first);
    w.assign(first);
    let again = w.copy(w.work(first));
    assert_eq!(
        (again.from, again.start_from.as_deref(), again.into),
        (Some(made.id), Some("cf/T-2"), Some(copy))
    );
}

#[test]
fn under_a_feature_every_other_window_is_the_features_folder_with_nothing_to_bring_in() {
    let mut w = world();
    let (feature, copy) = w.feature(true);
    for pool in ["integrator", "reviewer", "advisor"] {
        let number = w.under(pool, feature);
        let session = w.assign(number);
        assert_eq!(w.window(&session), copy, "{pool}");
        // An integrator's accept would otherwise land the feature on the project's branch.
        assert_eq!(w.work(number), None, "{pool}");
    }
    assert_eq!(w.copies().len(), 1, "the feature's own");
}

#[test]
fn of_a_feature_a_window_opens_in_its_folder() {
    let mut w = world().on();
    let (feature, copy) = w.feature(true);
    let review = w.open("reviewer");
    put_of(&w.ledger, w.project, review, feature);
    let session = w.assign(review);
    assert_eq!((w.window(&session), w.work(review)), (copy, None));
}

#[test]
fn a_feature_with_no_copy_leaves_its_tasks_in_the_projects_folder() {
    let mut w = world().on();
    let (feature, copy) = w.feature(false);
    assert_eq!(copy, None);
    let number = w.under("worker", feature);
    let session = w.assign(number);
    assert_eq!((w.window(&session), w.work(number)), (None, None));
    assert_eq!(w.copies(), []);
}

/// The window that had it may still be writing in the copy it borrowed, so a writer given
/// again gets a copy of its own from that one's branch, whatever `--of` says (D1a decision 8).
#[test]
fn a_writer_of_another_tasks_copy_given_again_gets_a_copy_of_its_own() {
    let mut w = world().on();
    let (twelve, _) = w.at_work("worker");
    let source = w.work(twelve).expect("a copy");
    w.name(source, "cf/T-1", true);
    let borrower = w.open("worker");
    put_of(&w.ledger, w.project, borrower, twelve);
    let first = w.assign(borrower);
    assert_eq!(w.window(&first), Some(source));
    w.release(borrower);
    // The task it borrowed from is given again too: the borrower does not follow it.
    w.release(twelve);
    w.assign(twelve);
    let second = w.assign(borrower);
    let new = w.copy(w.work(borrower));
    assert_ne!(first, second);
    assert_eq!(w.window(&second), Some(new.id));
    assert_eq!(
        (new.task, new.from, new.start_from.as_deref(), new.into),
        (borrower, Some(source), Some("cf/T-1"), None)
    );
    // A reader brings nothing in and writes nothing: it opens where `--of` says, again.
    let review = w.open("reviewer");
    put_of(&w.ledger, w.project, review, twelve);
    w.assign(review);
    w.release(review);
    let reviewer = w.assign(review);
    assert_eq!(w.window(&reviewer), w.work(twelve));
}
