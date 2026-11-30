//! A task that works in a copy that already exists can't need a task whose work would not be
//! in it (D1a decision 9, judged by where the need will work).

use cf_ledger::testing::put_of;
use cf_ledger::{LedgerError, NewTask, PlanTask};
use cf_proto::ledger::{Links, TaskEdit};

use crate::fixture::{numbers, world, World};

/// A worker's task at work in its own copy, its result in and accepted: its follow-up works
/// in that copy.
fn done(w: &mut World) -> i64 {
    let (number, _) = w.at_work("worker");
    w.finish(number);
    w.accept(number);
    number
}

fn refusal<T: std::fmt::Debug>(taken: Result<T, LedgerError>) -> (Option<&'static str>, String) {
    let refused = taken.expect_err("refused");
    (refused.code(), refused.to_string())
}

fn tasks(w: &World) -> i64 {
    w.ledger
        .sqlite()
        .query_row("SELECT COUNT(*) FROM task", [], |row| row.get(0))
        .expect("read")
}

#[test]
fn a_follow_up_cannot_need_work_of_another_copy_and_nothing_is_written() {
    let mut w = world().on();
    let twelve = done(&mut w);
    let thirteen = done(&mut w);
    let before = tasks(&w);
    let taken = w.follow_up(twelve, &[thirteen]);
    let new = before + 1;
    assert_eq!(
        refusal(taken),
        (
            Some("need-in-another-copy"),
            format!(
                "T-{new} works in the copy of T-{twelve}, which would not hold T-{thirteen}'s work: add it as a new task that needs both, or name T-{thirteen}'s head in the brief"
            )
        )
    );
    assert_eq!(tasks(&w), before);
}

#[test]
fn a_need_that_will_get_its_own_copy_is_refused_too() {
    let mut w = world().on();
    let twelve = done(&mut w);
    // Open and not assigned: it has no copy yet, and will get one.
    let thirteen = w.open("worker");
    assert_eq!(
        refusal(w.follow_up(twelve, &[thirteen])).0,
        Some("need-in-another-copy")
    );
}

#[test]
fn a_need_in_the_same_copy_one_with_no_copy_and_one_not_taking_one_are_taken() {
    let mut w = world().on();
    let twelve = done(&mut w);
    // The same window's earlier follow-up works in the same copy.
    let next = w.follow_up(twelve, &[]).expect("a follow-up").task.number;
    let after = w
        .follow_up(next, &[next])
        .expect("a need in the same copy")
        .task
        .number;
    // Advice and a review bring no work.
    let advice = w.open("advisor");
    let (review, _) = w.at_work("reviewer");
    w.follow_up(after, &[advice, review])
        .expect("needs with no work to hold");
}

/// A task queued for its window whose copy is not made yet has no folder that exists: given
/// something to wait for, it goes back to the board and gets a copy that starts after it.
#[test]
fn a_task_whose_copy_is_not_made_yet_is_not_held_to_it() {
    let mut w = world().on();
    let (queued, _) = w.at_work("worker");
    let blocker = w.open("worker");
    w.ledger
        .edit_task_with(
            w.project,
            queued,
            "chief",
            &TaskEdit {
                needs: Some(Links::Set(vec![blocker])),
                ..TaskEdit::default()
            },
        )
        .expect("it waits on the board");
    assert_eq!(w.state(queued), "open");
}

#[test]
fn with_no_copy_row_no_need_is_refused() {
    let mut w = world();
    let twelve = done(&mut w);
    let thirteen = done(&mut w);
    w.follow_up(twelve, &[thirteen])
        .expect("one folder for all");
}

#[test]
fn a_need_brought_into_the_very_copy_is_taken_and_into_another_is_not() {
    let mut w = world();
    let (feature, _) = w.feature(true);
    let part = w.under("worker", feature);
    // A review in the feature's folder: the accept puts the part's work there.
    let review = w.under("reviewer", feature);
    w.ledger
        .edit_task_with(
            w.project,
            review,
            "chief",
            &TaskEdit {
                needs: Some(Links::Set(vec![part])),
                ..TaskEdit::default()
            },
        )
        .expect("a review of a task under the feature");
}

/// How many needs the ledger holds.
fn edges(w: &World) -> i64 {
    w.ledger
        .sqlite()
        .query_row("SELECT COUNT(*) FROM task_need", [], |row| row.get(0))
        .expect("read")
}

fn needs(w: &mut World, waiter: i64, need: i64) -> Result<(), LedgerError> {
    w.ledger
        .edit_task_with(
            w.project,
            waiter,
            "chief",
            &TaskEdit {
                needs: Some(Links::Change {
                    add: vec![need],
                    remove: vec![],
                }),
                ..TaskEdit::default()
            },
        )
        .map(|_| ())
}

/// A feature's folder takes what has landed when the project's branch is merged into it, so a
/// need of work outside the feature is recorded, and its launch judges it (the features page,
/// section 2).
#[test]
fn a_need_of_work_outside_the_feature_is_recorded_for_its_launch_to_judge() {
    let mut w = world();
    let (a, _) = w.feature(true);
    let (b, _) = w.owned_feature("chief", true);
    let in_b = w.under("worker", b);
    w.set("UPDATE project SET copies = 1");
    let apart = w.open("worker");
    let before = edges(&w);
    let mut recorded = 0;
    for pool in ["reviewer", "integrator"] {
        // Another feature's task, that feature itself, and a task under none with a copy.
        for need in [in_b, b, apart] {
            let waiter = w.under(pool, a);
            needs(&mut w, waiter, need).unwrap_or_else(|failed| panic!("{pool} {need}: {failed}"));
            recorded += 1;
        }
    }
    assert_eq!(edges(&w), before + recorded);
    // The feature's own task, working elsewhere, is brought elsewhere: refused as before.
    w.assign(apart);
    let elsewhere = w.under("worker", a);
    put_of(&w.ledger, w.project, elsewhere, apart);
    let review = w.under("reviewer", a);
    assert_eq!(
        refusal(needs(&mut w, review, elsewhere)).0,
        Some("need-in-another-copy")
    );
}

/// A task's own copy under a feature, once made, is never moved up: what a follow-up in it
/// would need from outside could never be there.
#[test]
fn a_follow_up_of_a_tasks_copy_cannot_need_work_of_another_feature() {
    let mut w = world();
    // The chief's own: only its owner follows up under a feature.
    let (a, _) = w.owned_feature("chief", true);
    let (b, _) = w.owned_feature("chief", true);
    let part = w.under("worker", a);
    w.assign(part);
    w.finish(part);
    w.accept(part);
    let in_b = w.under("worker", b);
    assert_eq!(
        refusal(w.follow_up(part, &[in_b])).0,
        Some("need-in-another-copy")
    );
}

#[test]
fn an_edit_and_a_task_that_comes_before_are_held_to_it() {
    let mut w = world().on();
    let twelve = done(&mut w);
    let blocker = w.open("worker");
    // A follow-up that waits on the board for something that needs no copy.
    let advice = w.open("advisor");
    let waiting = w.follow_up(twelve, &[advice]).expect("waits").task.number;
    let edited = w.ledger.edit_task_with(
        w.project,
        waiting,
        "chief",
        &TaskEdit {
            needs: Some(Links::Change {
                add: vec![blocker],
                remove: vec![],
            }),
            ..TaskEdit::default()
        },
    );
    assert_eq!(refusal(edited).0, Some("need-in-another-copy"));
    // Added from the other end: the blocker's edit names what waits for it.
    let before = w.ledger.edit_task_with(
        w.project,
        blocker,
        "chief",
        &TaskEdit {
            before: Some(Links::Change {
                add: vec![waiting],
                remove: vec![],
            }),
            ..TaskEdit::default()
        },
    );
    assert_eq!(refusal(before).0, Some("need-in-another-copy"));
    // A new task that comes before it.
    let count = tasks(&w);
    let new = w.create(NewTask {
        from: "chief".into(),
        pool: Some("worker".into()),
        tier: Some("standard".into()),
        before: numbers(&[waiting]),
        body: "First this".into(),
        ..NewTask::default()
    });
    assert_eq!(refusal(new).0, Some("need-in-another-copy"));
    assert_eq!(tasks(&w), count);
}

#[test]
fn a_task_of_a_copy_is_held_to_it_while_it_is_still_on_the_board() {
    let mut w = world().on();
    let twelve = done(&mut w);
    let thirteen = done(&mut w);
    let review = w.open("reviewer");
    put_of(&w.ledger, w.project, review, twelve);
    let taken = w.ledger.edit_task_with(
        w.project,
        review,
        "chief",
        &TaskEdit {
            needs: Some(Links::Set(vec![thirteen])),
            ..TaskEdit::default()
        },
    );
    assert_eq!(refusal(taken).0, Some("need-in-another-copy"));
}

#[test]
fn a_plan_with_such_a_need_adds_nothing() {
    let mut w = world().on();
    let twelve = done(&mut w);
    let section = |name: &str, after: Option<i64>, needs: &[&str]| PlanTask {
        name: name.into(),
        task: NewTask {
            from: "chief".into(),
            after,
            pool: after.is_none().then(|| "worker".into()),
            tier: after.is_none().then(|| "standard".into()),
            body: name.into(),
            ..NewTask::default()
        },
        needs: needs.iter().map(|need| (*need).into()).collect(),
        before: vec![],
    };
    let count = tasks(&w);
    let taken = w.ledger.create_plan(
        w.project,
        &[
            section("new", None, &[]),
            section("next", Some(twelve), &["new"]),
        ],
        None,
        "plan",
    );
    assert_eq!(refusal(taken).0, Some("need-in-another-copy"));
    assert_eq!(tasks(&w), count);
}
