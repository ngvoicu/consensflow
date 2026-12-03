//! The tasks under a feature: who adds one, which need one, and where they work.

use cf_ledger::NewTask;

use crate::fixture::{refused, world, LEAD, OTHER};

#[test]
fn a_leads_task_that_changes_files_goes_under_a_feature() {
    let mut w = world();
    for pool in ["worker", "integrator"] {
        let (code, words) = refused(w.under(LEAD, pool, None));
        assert_eq!(code, "needs-a-feature", "{pool}");
        assert_eq!(
            words,
            "a task that changes files goes under a feature: add --feature T-9, or open one (cf feature open \"…\")"
        );
    }
    // A role that changes nothing may be under none, and the chief's is as it was.
    for pool in ["researcher", "reviewer", "tester"] {
        w.under(LEAD, pool, None).expect(pool);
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
fn a_task_under_a_feature_gets_a_copy_from_and_into_the_features() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let copy = w.feature_copy(feature).expect("a copy");
    let task = w.under(LEAD, "worker", Some(feature)).expect("a task");
    let session = w.assign(task.task.number);

    let (from, into): (Option<i64>, Option<i64>) = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT c.from_copy_id, c.into_copy_id FROM participant p
               JOIN copy c ON c.id = p.copy_id WHERE p.handle = ?",
            [&session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the session's copy");
    assert_eq!((from, into), (Some(copy), Some(copy)));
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
fn a_writer_of_its_features_own_folder_is_refused_and_a_reviewer_works_there() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let (code, _) = refused(w.create(NewTask {
        from: LEAD.into(),
        pool: Some("worker".into()),
        tier: Some("standard".into()),
        feature: Some(feature),
        of: Some(feature),
        body: "Work in the folder".into(),
        ..NewTask::default()
    }));
    assert_eq!(code, "of-feature-folder");

    let review = w
        .create(NewTask {
            from: OTHER.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            of: Some(feature),
            body: "Review it".into(),
            ..NewTask::default()
        })
        .expect("any coordinator reviews any feature");
    let session = w.assign(review.task.number);
    let copy: Option<i64> = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT copy_id FROM participant WHERE handle = ?",
            [&session],
            |row| row.get(0),
        )
        .expect("the session");
    assert_eq!(copy, w.feature_copy(feature));
}

#[test]
fn of_a_task_with_no_copy_is_refused() {
    let mut w = world();
    // A task on the board with no window yet, which gets a copy once one opens.
    let feature = w.open(LEAD).number;
    let waiting = w.under(LEAD, "worker", Some(feature)).expect("a task");
    // One that works in the project's folder, and never has a copy.
    let plain = w.under("chief", "worker", None).expect("a task");
    let review = |w: &mut crate::fixture::World, of: i64| {
        w.create(NewTask {
            from: LEAD.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            of: Some(of),
            body: "Review it".into(),
            ..NewTask::default()
        })
    };

    let number = waiting.task.number;
    let (code, words) = refused(review(&mut w, number));
    assert_eq!(code, "of-no-copy");
    assert_eq!(
        words,
        format!("T-{number} has no copy yet: add this once its window is open, or leave --of out")
    );
    let number = plain.task.number;
    let (code, words) = refused(review(&mut w, number));
    assert_eq!(code, "of-no-copy");
    assert_eq!(
        words,
        format!("T-{number} works in the project's folder and has no copy: leave --of out")
    );

    w.assign(waiting.task.number);
    review(&mut w, waiting.task.number).expect("its window has a copy now");
}

#[test]
fn of_a_feature_that_has_no_branch_reads_the_projects_folder() {
    let mut w = world();
    let feature = w
        .ledger
        .open_feature(
            w.project,
            &cf_ledger::NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "Resume".into(),
                no_copy_because: Some("no git".into()),
                ..cf_ledger::NewFeature::default()
            },
        )
        .expect("opened")
        .number;

    w.create(NewTask {
        from: "chief".into(),
        pool: Some("tester".into()),
        tier: Some("standard".into()),
        of: Some(feature),
        body: "Test it".into(),
        ..NewTask::default()
    })
    .expect("taken");
}

#[test]
fn of_goes_with_no_follow_up_and_no_own_step() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let first = w.under(LEAD, "worker", Some(feature)).expect("a task");
    w.assign(first.task.number);
    for request in [
        NewTask {
            from: LEAD.into(),
            after: Some(first.task.number),
            of: Some(feature),
            body: "Next".into(),
            ..NewTask::default()
        },
        NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            of: Some(feature),
            body: "Mine".into(),
            ..NewTask::default()
        },
    ] {
        let (code, words) = refused(w.create(request));
        assert_eq!(code, "of-takes-a-new-window");
        assert_eq!(words, cf_ledger::OF_TAKES_A_NEW_WINDOW);
    }
}

#[test]
fn nothing_new_goes_under_an_accepted_or_deleted_feature_and_a_done_one_still_takes_work() {
    let mut w = world();
    let feature = w.open("chief").number;
    w.done(feature, "chief", "Built.").expect("finished");
    w.under("chief", "researcher", Some(feature))
        .expect("a done feature still takes work, which a landing may need");

    w.ledger
        .accept_task(w.project, feature, "chief")
        .expect("accepted");
    let (code, _) = refused(w.under("chief", "researcher", Some(feature)));
    assert_eq!(code, "invalid-transition");
    w.ledger
        .delete_tasks(w.project, &[feature])
        .expect("deleted");
    let (code, words) = refused(w.under("chief", "researcher", Some(feature)));
    assert_eq!(code, "task-deleted", "{words}");
}

#[test]
fn a_writer_works_of_another_writers_copy_under_the_same_feature() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let first = w.under(LEAD, "worker", Some(feature)).expect("a task");
    let window = w.assign(first.task.number);

    let second = w
        .create(NewTask {
            from: LEAD.into(),
            pool: Some("worker".into()),
            tier: Some("standard".into()),
            feature: Some(feature),
            of: Some(first.task.number),
            body: "Go on in its copy".into(),
            ..NewTask::default()
        })
        .expect("taken");

    let theirs = w.assign(second.task.number);
    let copy = |handle: &str| -> i64 {
        w.ledger
            .sqlite()
            .query_row(
                "SELECT copy_id FROM participant WHERE handle = ?",
                [handle],
                |row| row.get(0),
            )
            .expect("a copy")
    };
    assert_eq!(copy(&window), copy(&theirs));
}

#[test]
fn a_task_under_a_handed_feature_waits_for_its_copy_until_it_is_made() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    let under = w
        .under(LEAD, "reviewer", Some(feature))
        .expect("a task")
        .task;
    assert_eq!(under.awaits_copy, Some(feature));
    let board = w.ledger.board(w.project).expect("the board");
    let card = board
        .open
        .iter()
        .find(|card| card.number == under.number)
        .expect("its card");
    assert_eq!(card.awaits_copy, Some(feature));
    // A feature its owner opened waits for nobody: its making was the open.
    let own = w.open(LEAD).number;
    let under = w.under(LEAD, "reviewer", Some(own)).expect("a task").task;
    assert_eq!(under.awaits_copy, None);
    // Nor one that failed in its making and was sent back: its tasks fail their launch.
    w.ledger
        .fail_unmade_feature(w.project, own, "git did not make it")
        .expect("failed");
    w.ledger
        .reopen_task(w.project, own, "human", "Try again")
        .expect("sent back");
    let under = w.under(LEAD, "reviewer", Some(own)).expect("a task").task;
    assert_eq!(under.awaits_copy, None);
}
