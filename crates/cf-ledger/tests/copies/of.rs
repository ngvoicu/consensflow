//! A writing task's `--of` is under the same feature as the task it names: from anywhere
//! else it would be given a feature's own writable folder, with nothing to bring in.

use cf_ledger::testing::put_of;
use cf_ledger::{LedgerError, NewTask};

use crate::fixture::{world, World};

/// The chief adds a task of `pool` that works `--of` task `of`.
fn add_of(w: &mut World, pool: &str, of: i64) -> Result<i64, LedgerError> {
    w.create(NewTask {
        from: "chief".into(),
        pool: Some(pool.into()),
        tier: Some("standard".into()),
        of: Some(of),
        body: format!("A {pool}'s task of another's folder"),
        ..NewTask::default()
    })
    .map(|made| made.task.number)
}

fn tasks(w: &World) -> i64 {
    w.ledger
        .sqlite()
        .query_row("SELECT COUNT(*) FROM task", [], |row| row.get(0))
        .expect("read")
}

#[test]
fn a_writer_under_no_feature_cannot_work_of_a_feature_or_a_task_under_one() {
    let mut w = world().on();
    let (feature, _) = w.feature(true);
    let integrator = w.under("integrator", feature);
    w.assign(integrator);
    let before = tasks(&w);
    for of in [integrator, feature] {
        for pool in ["worker", "integrator"] {
            let refused = add_of(&mut w, pool, of).expect_err("refused");
            let new = before + 1;
            assert_eq!(
                (refused.code(), refused.to_string()),
                (
                    Some("of-across-features"),
                    format!(
                        "T-{new} and T-{of} are not under the same feature: a writing role works --of a task of its own feature only. Leave --of out, and name T-{of}'s head in the brief"
                    )
                )
            );
        }
    }
    assert_eq!(tasks(&w), before);
}

#[test]
fn a_reader_works_of_any_task_and_a_writer_of_one_under_no_feature_as_it_is() {
    let mut w = world().on();
    let (feature, copy) = w.feature(true);
    let integrator = w.under("integrator", feature);
    w.assign(integrator);
    let review = add_of(&mut w, "reviewer", integrator).expect("a review");
    let reviewer = w.assign(review);
    assert_eq!((w.window(&reviewer), w.work(review)), (copy, None));
    let (plain, _) = w.at_work("worker");
    let borrower = add_of(&mut w, "worker", plain).expect("the same: under no feature");
    let writer = w.assign(borrower);
    assert_eq!(w.window(&writer), w.work(plain));
    assert_eq!(w.work(borrower), w.work(plain));
    assert!(add_of(&mut w, "worker", 99).is_err(), "no such task");
}

/// A writing task under `feature` that works `--of` task `of`, as the rows would say it: no
/// add puts a task under a feature yet, so the add's rule is asked of the rows.
fn under_of(w: &mut World, pool: &str, feature: i64, of: i64) -> (i64, Result<(), LedgerError>) {
    let number = w.under(pool, feature);
    put_of(&w.ledger, w.project, number, of);
    (number, w.ledger.of_is_allowed(w.project, number))
}

/// Only an integrator's task works in a feature's folder: a worker there would write beside
/// it, with nothing to bring in, and be given the same folder again.
#[test]
fn a_writer_cannot_work_of_what_works_in_its_features_own_folder() {
    let mut w = world();
    let (feature, _) = w.feature(true);
    let integrator = w.under("integrator", feature);
    w.assign(integrator);
    let waiting = w.under("integrator", feature);
    let review = w.under("reviewer", feature);
    w.assign(review);
    for of in [feature, integrator, waiting, review] {
        let (number, taken) = under_of(&mut w, "worker", feature, of);
        let refused = taken.expect_err("refused");
        assert_eq!(
            (refused.code(), refused.to_string()),
            (
                Some("of-feature-folder"),
                format!(
                    "T-{number} may not work --of T-{of}: that is the feature's own folder, where only an integrator's task works. Add the work under the feature without --of, for a copy of its own"
                )
            )
        );
    }
    // An integrator's task works there; a writer works of a part's own copy; a reader anywhere.
    let (_, integrates) = under_of(&mut w, "integrator", feature, feature);
    integrates.expect("an integrator");
    let part = w.under("worker", feature);
    w.assign(part);
    let (_, beside) = under_of(&mut w, "worker", feature, part);
    beside.expect("a part's own copy");
    let (_, reads) = under_of(&mut w, "reviewer", feature, integrator);
    reads.expect("a reader");
}
