//! A landing 3.0.7 held at the gate (no-git §5.2): withdrawn once, by the start, by the person's
//! approve or decline before it, or by the removal of its owner; never landed.

use cf_ledger::Handover;

use super::{withdrawn_words, world, World, COPY_WORDS, LEAD, NO_LANDING};

/// The withdrawal of `landing`, held for T-`number` by `LEAD`: cancelled with the reason, one
/// `message.cancelled` that says it was at the gate, and its owner still reads it, alone.
fn withdrawn(w: &World, landing: i64) {
    assert_eq!(
        w.message(landing),
        ("cancelled".to_owned(), Some(NO_LANDING.to_owned()))
    );
    assert_eq!(
        w.count(&format!(
            "SELECT count(*) FROM event WHERE kind = 'message.cancelled'
               AND json_extract(data, '$.message') = {landing}
               AND json_extract(data, '$.gated') = 1"
        )),
        1
    );
    let (lead, chief) = (w.id(LEAD), w.id("chief"));
    assert!(w.ledger.may_read(w.project, lead, landing).unwrap());
    assert!(!w.ledger.may_read(w.project, chief, landing).unwrap());
    assert!(w
        .ledger
        .readable_inbox(lead, 100)
        .unwrap()
        .iter()
        .any(|m| m.id == landing));
}

#[test]
fn a_held_landing_is_withdrawn_once_at_startup() {
    let mut w = world(true);
    let (number, landing) = w.held_landing(LEAD);
    let proposal = w.rows("landing_proposal");
    let before = w.last_message();

    assert_eq!(w.boot(), vec![landing]);

    withdrawn(&w, landing);
    // Its owner is told once, by ConsensFlow, on the feature, in the words of §5.2, ungated.
    let told = w.notes_to(w.id(LEAD), &withdrawn_words(number));
    assert_eq!(
        told,
        vec![(None, Some(number), "queued".to_owned())],
        "{:?}",
        w.written_after(before)
    );
    for body in w.written_after(before) {
        for word in COPY_WORDS {
            assert!(!body.contains(word), "{body}");
        }
    }
    assert_eq!(w.rows("landing_proposal"), proposal, "the proposal stays");

    // Once: a second start finds nothing held.
    let written = w.written();
    assert!(w.boot().is_empty());
    assert_eq!(w.written(), written);
}

#[test]
fn a_held_landing_of_a_removed_owner_is_withdrawn_without_a_note() {
    let mut w = world(true);
    let (number, landing) = w.held_landing(LEAD);
    let before = w.last_message();
    let lead = w.id(LEAD);
    w.ledger
        .remove_coordinator(
            w.project,
            lead,
            &Handover {
                features: vec![(number, "chief".to_owned())],
                rest: Some("chief".to_owned()),
            },
        )
        .expect("removed");

    assert_eq!(
        w.message(landing),
        ("cancelled".to_owned(), Some(NO_LANDING.to_owned()))
    );
    assert_eq!(
        w.count(&format!(
            "SELECT count(*) FROM event WHERE kind = 'message.cancelled'
               AND json_extract(data, '$.message') = {landing} AND json_extract(data, '$.gated') = 1"
        )),
        1
    );
    let bodies = w.written_after(before);
    assert!(
        bodies
            .iter()
            .all(|body| !body.starts_with("A held landing for")),
        "{bodies:?}"
    );
    assert!(
        bodies.iter().all(|body| !body.contains("landing of T-")),
        "the summary names no landing: {bodies:?}"
    );
    let written = w.written();
    assert!(w.boot().is_empty());
    assert_eq!(w.written(), written);
}

#[test]
fn an_approve_or_decline_before_startup_withdraws_the_landing() {
    for verb in ["approve", "decline"] {
        let mut w = world(true);
        let (number, landing) = w.held_landing(LEAD);
        let decided = match verb {
            "approve" => w.ledger.approve_message(landing, "human"),
            _ => w.ledger.decline_message(landing, "human"),
        }
        .unwrap_or_else(|failed| panic!("{verb}: {failed}"));
        assert_eq!(decided.id, landing);
        assert_eq!(decided.state, "cancelled", "{verb}");
        withdrawn(&w, landing);
        assert_eq!(
            w.notes_to(w.id(LEAD), &withdrawn_words(number)).len(),
            1,
            "{verb}"
        );

        // The start that comes after finds nothing held, and writes nothing.
        let written = w.written();
        assert!(w.boot().is_empty(), "{verb}");
        assert_eq!(w.written(), written, "{verb}");
        // A second word on it is refused: it is no longer at the gate.
        assert!(
            w.ledger.approve_message(landing, "human").is_err(),
            "{verb}"
        );
        assert!(
            w.ledger.decline_message(landing, "human").is_err(),
            "{verb}"
        );
        assert_eq!(w.written(), written, "{verb}");
    }
}
