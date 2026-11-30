//! A decision noted on a feature's thread, delivered to nobody.

use crate::fixture::{refused, world, world_gated, LEAD, OTHER};

#[test]
fn a_decision_is_a_line_of_the_thread_delivered_to_nobody() {
    // With the project's approval on, there is still nothing to pass on.
    for mut w in [world(), world_gated(true)] {
        let feature = w.open(LEAD).number;
        let noted = w
            .ledger
            .decide_on_feature(w.project, feature, LEAD, "Resume keeps the draft")
            .expect("noted");

        assert_eq!(noted.state, "read");
        assert_eq!(noted.body, "Resume keeps the draft");
        let messages = w.thread(feature).messages;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].id, noted.id);
        assert_eq!(
            w.count(
                "SELECT count(*) FROM message WHERE state IN ('queued', 'delivering', 'gated')"
            ),
            0
        );
        assert!(w.ledger.next_delivery(w.id(LEAD)).expect("read").is_none());
        assert_eq!(
            w.count("SELECT count(*) FROM event WHERE kind = 'feature.decided'"),
            1
        );
    }
}

#[test]
fn only_the_owner_decides_and_only_on_a_feature() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let plain = w
        .under("chief", "worker", None)
        .expect("a task")
        .task
        .number;

    for who in [OTHER, "chief"] {
        let (code, words) = refused(w.ledger.decide_on_feature(w.project, feature, who, "No"));
        assert_eq!(code, "not-your-feature", "{who}");
        assert_eq!(
            words,
            format!("T-{feature} is @lead-1's feature: only @lead-1 may add a decision to it")
        );
    }
    let (code, _) = refused(w.ledger.decide_on_feature(w.project, plain, "chief", "No"));
    assert_eq!(code, "not-a-feature");
    assert_eq!(
        w.count("SELECT count(*) FROM message WHERE kind = 'note'"),
        0
    );
}
