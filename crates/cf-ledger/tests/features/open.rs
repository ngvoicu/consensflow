//! A feature opened by its owner, or handed to a lead by the chief.

use crate::fixture::{refused, world, LEAD};
use cf_ledger::{NewFeature, NewTask};

#[test]
fn a_leads_feature_is_on_the_board_at_work_with_its_owner_and_overseer() {
    let mut w = world();
    let task = w.open(LEAD);

    assert_eq!(task.state, "working");
    assert_eq!(task.requester, LEAD);
    assert_eq!(task.assignee.as_deref(), Some(LEAD));
    assert_eq!(task.body, "Resume, as lead-1 understood it");
    let feature = task.feature.expect("a feature");
    assert_eq!(
        (feature.owner.as_str(), feature.overseer.as_str()),
        (LEAD, "chief")
    );
    // Nobody is sent anything: the person asked in the owner's terminal.
    assert!(w.thread(task.number).messages.is_empty());
    // ConsensFlow makes no copy: the feature's row names none.
    assert!(w.feature_copy(task.number).is_none());
    assert_eq!(w.count("SELECT count(*) FROM copy"), 0);
    assert_eq!(
        w.count("SELECT count(*) FROM event WHERE kind = 'feature.opened'"),
        1
    );
}

#[test]
fn the_chiefs_own_feature_is_overseen_by_the_human() {
    let mut w = world();
    let feature = w.open("chief").feature.expect("a feature");

    assert_eq!(
        (feature.owner.as_str(), feature.overseer.as_str()),
        ("chief", "human")
    );
}

#[test]
fn a_member_and_the_person_open_no_feature() {
    let mut w = world();
    w.under("chief", "worker", None).expect("a task");
    let session = w.assign(1);
    for who in [session.as_str(), "human"] {
        let (code, _) = refused(w.ledger.open_feature(
            w.project,
            &NewFeature {
                owner: who.into(),
                requester: who.into(),
                brief: "Resume".into(),
                ..NewFeature::default()
            },
        ));
        assert_eq!(code, "not-a-coordinator", "{who}");
    }
    assert_eq!(w.count("SELECT count(*) FROM feature"), 0);
}

#[test]
fn the_chief_hands_a_lead_a_feature_whose_brief_goes_to_it() {
    let mut w = world();
    let created = w.hand(LEAD).expect("handed");

    assert_eq!(created.task.state, "queued");
    assert_eq!(created.task.requester, "chief");
    assert_eq!(created.task.assignee.as_deref(), Some(LEAD));
    let feature = created.task.feature.expect("a feature");
    assert_eq!(
        (feature.owner.as_str(), feature.overseer.as_str()),
        (LEAD, "chief")
    );
    assert!(w.feature_copy(created.task.number).is_none(), "no copy");
    let message = created.message.expect("its brief");
    assert_eq!(
        (message.recipient.as_str(), message.kind.as_str()),
        (LEAD, "task")
    );
}

#[test]
fn a_handed_feature_that_waits_for_another_task_is_open_and_still_a_feature() {
    let mut w = world();
    let first = w.under("chief", "researcher", None).expect("a task");
    let created = w
        .create(NewTask {
            from: "chief".into(),
            to: Some(LEAD.into()),
            handed: true,
            needs: vec![u64::try_from(first.task.number).expect("positive")],
            body: "Build Resume".into(),
            ..NewTask::default()
        })
        .expect("handed");

    assert_eq!(created.task.state, "open");
    assert!(created.task.feature.is_some());
}

#[test]
fn only_the_chief_hands_a_feature_and_only_to_a_lead_of_the_project() {
    let mut w = world();
    let (code, words) = refused(w.create(NewTask {
        from: LEAD.into(),
        to: Some("lead-2".into()),
        handed: true,
        body: "Build it".into(),
        ..NewTask::default()
    }));
    assert_eq!(code, "not-the-chief");
    assert_eq!(words, "only the chief hands a lead a feature");
    for name in ["lead-9", "zeus", "chief", "human"] {
        let (code, words) = refused(w.hand(name));
        assert_eq!(code, "unknown-lead", "{name}");
        assert_eq!(
            words,
            format!("no lead @{name} in this project (cf staff lists them)")
        );
    }
    assert_eq!(w.count("SELECT count(*) FROM task"), 0);
}

#[test]
fn a_handed_feature_may_come_before_another_task() {
    let mut w = world();
    let later = w
        .create(NewTask {
            from: "chief".into(),
            pool: Some("researcher".into()),
            tier: Some("standard".into()),
            needs: Vec::new(),
            body: "After it".into(),
            ..NewTask::default()
        })
        .expect("a task")
        .task
        .number;
    let handed = w
        .create(NewTask {
            from: "chief".into(),
            to: Some(LEAD.into()),
            handed: true,
            before: vec![u64::try_from(later).expect("positive")],
            body: "Build Resume".into(),
            ..NewTask::default()
        })
        .expect("handed");

    assert_eq!(w.thread(later).task.blocked_by, [handed.task.number]);
}
