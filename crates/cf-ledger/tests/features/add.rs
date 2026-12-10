//! The tasks under a feature: who adds one, which need one, and where they work.

use cf_ledger::NewTask;

use crate::fixture::{refused, world, LEAD, OTHER};

/// A lead adds a task for any role straight onto the board, as the chief does: no task needs a
/// feature, and none is put under one unasked.
#[test]
fn a_leads_task_that_changes_files_needs_no_feature() {
    let mut w = world();
    for pool in ["worker", "integrator", "researcher", "reviewer", "tester"] {
        let added = w.under(LEAD, pool, None).expect(pool);
        assert!(added.task.under.is_none(), "{pool}");
        assert_eq!(added.task.pool.as_deref(), Some(pool));
    }
    let chiefs = w.under("chief", "worker", None).expect("the chief's");
    assert!(chiefs.task.under.is_none());
}

#[test]
fn only_a_features_owner_adds_to_it() {
    let mut w = world();
    let feature = w.open(LEAD).number;

    let added = w.under(LEAD, "worker", Some(feature)).expect("its own");
    assert_eq!(added.task.under.as_deref(), Some(&*format!("T-{feature}")));
    for who in [OTHER, "chief"] {
        let (code, words) = refused(w.under(who, "researcher", Some(feature)));
        assert_eq!(code, "not-your-feature", "{who}");
        assert_eq!(
            words,
            format!("T-{feature} is @lead-1's feature: only @lead-1 may add to it")
        );
    }
}

#[test]
fn feature_names_a_feature_that_is_still_going() {
    let mut w = world();
    let plain = w
        .under("chief", "worker", None)
        .expect("a task")
        .task
        .number;
    let (code, words) = refused(w.under("chief", "researcher", Some(plain)));
    assert_eq!(code, "not-a-feature");
    assert_eq!(
        words,
        format!("T-{plain} is no feature (cf task list shows them)")
    );

    let feature = w.open("chief").number;
    w.ledger
        .cancel_task(w.project, feature, "chief")
        .expect("cancelled");
    let (code, _) = refused(w.under("chief", "researcher", Some(feature)));
    assert_eq!(code, "invalid-transition");
}

#[test]
fn a_follow_up_stays_under_the_feature_of_the_task_it_follows() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let other = w.open(LEAD).number;
    let first = w.under(LEAD, "worker", Some(feature)).expect("a task");
    w.assign(first.task.number);

    let after = |w: &mut crate::fixture::World, said: Option<i64>| {
        w.create(NewTask {
            from: LEAD.into(),
            after: Some(first.task.number),
            feature: said,
            body: "The next step".into(),
            ..NewTask::default()
        })
    };
    let (code, words) = refused(after(&mut w, Some(other)));
    assert_eq!(code, "not-its-feature");
    assert_eq!(
        words,
        format!(
            "T-{} is under T-{feature}: a follow-up of it stays there; leave --feature out",
            first.task.number
        )
    );
    let next = after(&mut w, None).expect("follows");
    assert_eq!(next.task.under.as_deref(), Some(&*format!("T-{feature}")));
}

#[test]
fn nothing_new_goes_under_an_accepted_or_deleted_feature_and_a_done_one_still_takes_work() {
    let mut w = world();
    let feature = w.open("chief").number;
    w.done(feature, "chief", "Built.").expect("finished");
    w.under("chief", "researcher", Some(feature))
        .expect("a done feature still takes work, which a landing may need");

    w.ledger
        .accept_task(w.project, feature, "human")
        .expect("accepted");
    let (code, _) = refused(w.under("chief", "researcher", Some(feature)));
    assert_eq!(code, "invalid-transition");
    w.ledger
        .delete_tasks(w.project, &[feature])
        .expect("deleted");
    let (code, words) = refused(w.under("chief", "researcher", Some(feature)));
    assert_eq!(code, "task-deleted", "{words}");
}
