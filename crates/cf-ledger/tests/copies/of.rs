//! A writing task's `--of` is under the same feature as the task it names: from anywhere
//! else it would be given a feature's own writable folder, with nothing to bring in.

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
