//! A feature's result belongs to its overseer, regardless of who opened it.

use crate::fixture::{refused, world, world_gated, LEAD, OTHER};

#[test]
fn the_chief_decides_a_leads_own_feature() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    for by in [LEAD, OTHER] {
        let (code, words) = refused(w.ledger.accept_task(w.project, feature, by));
        assert_eq!(code, "not-yours-to-decide");
        assert_eq!(
            words,
            format!("T-{feature} is @{LEAD}'s feature: only @chief may accept it")
        );
    }
    w.ledger.accept_task(w.project, feature, "chief").unwrap();
}

#[test]
fn the_chief_reopens_a_leads_own_feature_to_the_owner() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let (code, _) = refused(w.ledger.reopen_task(w.project, feature, LEAD, "Defect"));
    assert_eq!(code, "not-yours-to-decide");
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Defect")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    let message = moved.message.unwrap();
    assert_eq!(message.recipient, LEAD);
    assert!(message.body.contains("Defect"));
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
}

#[test]
fn the_person_decides_the_chiefs_feature() {
    let mut w = world();
    let feature = w.open("chief").number;
    w.done(feature, "chief", "Built").unwrap();
    let (code, words) = refused(w.ledger.accept_task(w.project, feature, "chief"));
    assert_eq!(code, "not-yours-to-decide");
    assert_eq!(
        words,
        format!("T-{feature} is @chief's feature: only the person may accept it")
    );
    w.ledger.accept_task(w.project, feature, "human").unwrap();
}

#[test]
fn the_handed_feature_is_sent_back_to_its_lead() {
    let mut w = world();
    let feature = w.hand(LEAD).unwrap().task.number;
    w.arrives(feature);
    w.done(feature, LEAD, "Built").unwrap();
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Fix it")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    let message = moved.message.unwrap();
    assert_eq!(message.recipient, LEAD);
    assert_eq!(message.body, "Fix it");
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
}

#[test]
fn a_coordinators_reopen_uses_the_project_gate() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let result = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .unwrap();
    w.ledger.approve_message(result.id, "human").unwrap();
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Fix it")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    assert_eq!(moved.message.unwrap().state, "gated");
}
