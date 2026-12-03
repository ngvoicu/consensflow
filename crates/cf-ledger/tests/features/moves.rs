//! What a feature's pause, cancel and edit do.

use crate::fixture::{refused, world, World, LEAD, OTHER};

fn notes(w: &World, number: i64) -> Vec<(String, String)> {
    w.thread(number)
        .messages
        .into_iter()
        .filter(|m| m.kind == "note")
        .map(|m| (m.recipient, m.body))
        .collect()
}

#[test]
fn a_feature_is_not_paused() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    // Its owner decides it, and the person.
    for who in [LEAD, "human"] {
        let (code, words) = refused(w.ledger.pause_task(w.project, feature, Some(who), None));
        assert_eq!(code, "own-work", "{who}");
        assert_eq!(
            words,
            format!("T-{feature} is @lead-1's own: tell it (cf tell @lead-1 \"…\") or cancel it")
        );
    }
    assert_eq!(w.thread(feature).task.state, "working");
}

#[test]
fn a_handed_feature_cancelled_by_the_chief_tells_its_lead_once_and_touches_nothing_under_it() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    let under = w.under(LEAD, "worker", Some(feature)).expect("a task");
    let session = w.assign(under.task.number);

    w.ledger
        .cancel_task(w.project, feature, "chief")
        .expect("cancelled");

    let told = notes(&w, feature);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, LEAD);
    assert!(told[0].1.starts_with("@chief cancelled T-"), "{told:?}");
    assert!(!told[0].1.contains("window was stopped"), "{told:?}");
    let task = w.thread(under.task.number).task;
    assert_eq!(
        (task.state.as_str(), task.assignee.as_deref()),
        ("queued", Some(session.as_str()))
    );
}

#[test]
fn a_leads_own_feature_is_not_the_chiefs_to_cancel_or_edit() {
    let mut w = world();
    let feature = w.open(LEAD).number;

    for who in ["chief", OTHER] {
        let (code, words) = refused(w.ledger.cancel_task(w.project, feature, who));
        assert_eq!(code, "not-yours-to-decide", "{who}");
        assert_eq!(
            words,
            format!(
                "T-{feature} is @lead-1's own feature: a change of what it is for is the person's"
            )
        );
    }
    // The person may, and the lead hears of it once.
    w.ledger
        .cancel_task(w.project, feature, "human")
        .expect("the person's");
    assert_eq!(notes(&w, feature).len(), 1);
}

#[test]
fn a_leads_own_feature_is_not_the_chiefs_to_edit() {
    let mut w = world();
    let feature = w.open(LEAD).number;

    let (code, words) = refused(w.ledger.check_decider(w.project, feature, "chief", "edit"));
    assert_eq!(code, "not-yours-to-decide");
    assert!(words.contains("own feature"), "{words}");
}

#[test]
fn the_persons_cancel_of_a_handed_feature_tells_its_chief_and_its_owner() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);

    w.ledger
        .cancel_task(w.project, feature, "human")
        .expect("cancelled");

    let mut told: Vec<String> = notes(&w, feature).into_iter().map(|(to, _)| to).collect();
    told.sort();
    assert_eq!(told, ["chief", LEAD]);
}

#[test]
fn one_lead_holds_several_features() {
    let mut w = world();
    w.hand(LEAD).expect("one");
    w.hand(LEAD).expect("two");
    w.open(LEAD);

    assert_eq!(w.count("SELECT count(*) FROM feature"), 3);
}
