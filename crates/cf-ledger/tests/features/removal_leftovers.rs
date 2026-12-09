//! What the second review of leads step 10b (T-2655) still found a removal doing wrong: a held
//! brief let go when it comes back to its own author, a carried note stranded behind its carrier,
//! a cancelled held message in the inbox list, a result readdressed twice in one removal, a hold
//! correction sent twice, a landing attempt left behind a stop, a decision missing from the
//! preview, a summary cut inside its question list, and a linked summary cancelled by the generic
//! cancel. Each test was red on `48a82b003`.

use cf_ledger::{Address, Look, Named, NewNote, NewTask, Read, Seen};

use super::fixture::{world, world_gated, World, LEAD, OTHER};
use super::removal::{every_row, remove, summary_to, try_remove};

fn state(w: &World, id: i64) -> String {
    w.ledger.message(id).unwrap().expect("the message").state
}

/// A chief-handed feature at the gate passes lead-1 to the chief, its author: when the person
/// then turns approval off and the chief leaves too, the brief stays held and lead-2's summary
/// names it by number only.
#[test]
fn a_held_brief_back_with_its_author_stays_held_when_approval_goes_off() {
    let mut w = world_gated(true);
    let f = w.hand(LEAD).unwrap();
    let brief = f.message.unwrap().id;
    remove(&mut w, LEAD, &[], Some("chief"));
    assert_eq!(state(&w, brief), "gated");
    w.ledger.set_gate(w.project, false).unwrap();
    let removed = remove(&mut w, "chief", &[], Some(OTHER));
    let body = &summary_to(&removed, &w, OTHER).body;
    assert_eq!(
        (state(&w, brief).as_str(), body.contains(&f.task.title)),
        ("gated", false),
        "{body}"
    );
}

/// In a suspended project a handed feature's brief waits, unseen: back with its author it is
/// still held, so the chief's preview and lead-2's summary show no word of it.
#[test]
fn a_suspended_projects_brief_back_with_its_author_shows_no_word() {
    let mut w = world();
    let f = w.hand(LEAD).unwrap();
    let brief = f.message.unwrap().id;
    w.ledger.set_project_state(w.project, "suspended").unwrap();
    let lead = w.id(LEAD);
    assert!(w.ledger.leaving(w.project, lead).unwrap().features[0]
        .body
        .is_empty());
    remove(&mut w, LEAD, &[], Some("chief"));
    let chief = w.id("chief");
    let preview = w.ledger.leaving(w.project, chief).unwrap();
    let removed = remove(&mut w, "chief", &[], Some(OTHER));
    assert_eq!(state(&w, brief), "queued");
    assert!(!w
        .ledger
        .sees_brief(w.project, f.task.number, OTHER)
        .unwrap());
    let body = &summary_to(&removed, &w, OTHER).body;
    assert_eq!(
        (
            preview.features[0].body.as_str(),
            body.contains(&f.task.title)
        ),
        ("", false),
        "{body}"
    );
}

/// A feature its owner opened for itself, with no brief handed, still shows its body.
#[test]
fn an_own_feature_still_shows_its_body() {
    let mut w = world_gated(true);
    let n = w.open(LEAD).number;
    let lead = w.id(LEAD);
    let preview = w.ledger.leaving(w.project, lead).unwrap();
    let f = preview.features.iter().find(|f| f.number == n).unwrap();
    assert!(!f.body.is_empty(), "{f:?}");
}

/// The chief's preview after a held handed feature came back to it shows its title only.
#[test]
fn a_held_body_is_not_in_its_authors_preview() {
    let mut w = world_gated(true);
    let task = w
        .create(NewTask {
            from: "chief".into(),
            to: Some(LEAD.into()),
            handed: true,
            body: "Preview title\nText that is only in the held body".into(),
            ..Default::default()
        })
        .unwrap();
    remove(&mut w, LEAD, &[], Some("chief"));
    assert_eq!(state(&w, task.message.unwrap().id), "gated");
    let chief = w.id("chief");
    let preview = w.ledger.leaving(w.project, chief).unwrap();
    assert_eq!(preview.features[0].title, task.task.title);
    assert!(
        preview.features[0].body.is_empty(),
        "body returned = {:?}",
        preview.features[0].body
    );
}

/// A note an own step's brief carries gains a gate on removal: it leaves its carrier, so once
/// approved after the carrier arrived it is delivered on its own.
#[test]
fn a_carried_note_gated_on_removal_is_delivered_on_its_own() {
    let mut w = world_gated(true);
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Draft".into(),
            ..Default::default()
        })
        .unwrap();
    let brief = step.message.unwrap().id;
    let m = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: Some(LEAD.into()),
                to: LEAD.into(),
                task: Some(step.task.number),
                body: "Additional words".into(),
            },
        )
        .unwrap();
    let carrier = |w: &World| {
        w.ledger
            .sqlite()
            .query_row("SELECT carried_by FROM message WHERE id = ?", [m.id], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .unwrap()
    };
    assert_eq!(carrier(&w), Some(brief));
    remove(&mut w, LEAD, &[], Some(OTHER));
    assert_eq!(state(&w, m.id), "gated");
    w.ledger.approve_message(brief, "human").unwrap();
    w.ledger.begin_delivery(brief).unwrap();
    w.ledger.confirm_delivery(brief, None).unwrap();
    w.ledger.approve_message(m.id, "human").unwrap();
    let other = w.id(OTHER);
    let next = w
        .ledger
        .next_delivery_of(other, m.id)
        .unwrap()
        .map(|m| m.id);
    assert_eq!((carrier(&w), next), (None, Some(m.id)));
}

/// Named mail at the gate that the removal cancels is out of its recipient's inbox list, as it
/// is out of its reads; the sender still reads it.
#[test]
fn cancelled_held_named_mail_is_not_in_the_inbox_list() {
    let mut w = world_gated(true);
    let (a, c) = (w.id(LEAD), w.id("chief"));
    let n = w
        .ledger
        .note_named(w.project, c, &Address::Lead(a), "Fixture note")
        .unwrap()
        .id;
    let q = w
        .ledger
        .ask_named(w.project, c, &Address::Lead(a), "Fixture question")
        .unwrap()
        .id;
    w.ledger.set_gate(w.project, false).unwrap();
    let back = w
        .ledger
        .ask_named(w.project, a, &Address::Chief, "Reply with the result")
        .unwrap();
    w.ledger.begin_delivery(back.id).unwrap();
    w.ledger.confirm_delivery(back.id, None).unwrap();
    w.ledger.set_gate(w.project, true).unwrap();
    let ans = w
        .ledger
        .answer(back.id, c, Some(&serde_json::json!("Fixture answer")), None)
        .unwrap()
        .id;
    for id in [n, q, ans] {
        assert_eq!(state(&w, id), "gated");
    }
    remove(&mut w, "chief", &[], Some(OTHER));
    for id in [n, q, ans] {
        assert_eq!(state(&w, id), "cancelled");
        assert!(!w.ledger.may_read(w.project, a, id).unwrap());
        assert!(w.ledger.may_read(w.project, c, id).unwrap());
    }
    let leaked: Vec<_> = w
        .ledger
        .readable_inbox(a, 100)
        .unwrap()
        .into_iter()
        .filter(|m| [n, q, ans].contains(&m.id))
        .map(|m| (m.kind, m.body))
        .collect();
    assert!(leaked.is_empty(), "inbox list input: {leaked:?}");
}

/// A named answer the person declines at the gate is out of its recipient's reads and inbox
/// list, as one a removal withdrew is, before and after the coordinator who gave it leaves; its
/// sender still reads it.
#[test]
fn a_declined_named_answer_is_not_its_recipients_to_read() {
    let mut w = world_gated(false);
    let (a, c) = (w.id(LEAD), w.id("chief"));
    let back = w
        .ledger
        .ask_named(w.project, a, &Address::Chief, "Which branch?")
        .unwrap();
    w.ledger.begin_delivery(back.id).unwrap();
    w.ledger.confirm_delivery(back.id, None).unwrap();
    w.ledger.set_gate(w.project, true).unwrap();
    let ans = w
        .ledger
        .answer(back.id, c, Some(&serde_json::json!("Declined words")), None)
        .unwrap()
        .id;
    assert_eq!(state(&w, ans), "gated");
    w.ledger.decline_message(ans, "human").unwrap();
    assert_eq!(state(&w, ans), "cancelled");
    let unread = |w: &World| {
        assert!(!w.ledger.may_read(w.project, a, ans).unwrap());
        assert!(w
            .ledger
            .readable_inbox(a, 100)
            .unwrap()
            .iter()
            .all(|m| m.id != ans));
    };
    unread(&w);
    assert!(w.ledger.may_read(w.project, c, ans).unwrap());
    remove(&mut w, "chief", &[], Some(OTHER));
    unread(&w);
    assert!(w.ledger.may_read(w.project, c, ans).unwrap());
}

/// A result on its way to the chief when its lead left is retried unseen; when the chief leaves
/// too it goes to the person once: one readdress, one entry, in no lead's summary.
#[test]
fn a_result_retried_between_two_removals_is_readdressed_once() {
    let mut w = world();
    let n = w.open(LEAD).number;
    w.done(n, LEAD, "Ready for review").unwrap();
    let m = w
        .thread(n)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .unwrap();
    w.ledger.begin_delivery(m.id).unwrap();
    remove(&mut w, LEAD, &[], Some("chief"));
    assert_eq!(state(&w, m.id), "delivering");
    let retry = w
        .ledger
        .retry_delivery(m.id, "window did not receive it", true)
        .unwrap();
    assert_eq!(
        (retry.state.as_str(), retry.recipient.as_str()),
        ("queued", "chief")
    );
    let removed = remove(&mut w, "chief", &[], Some(OTHER));
    let row = w.ledger.message(m.id).unwrap().unwrap();
    assert_eq!(row.recipient, "human");
    let events: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = 'message.readdressed'
               AND json_extract(data, '$.message') = ?",
            [m.id],
            |r| r.get(0),
        )
        .unwrap();
    let body = &summary_to(&removed, &w, OTHER).body;
    let listed = body.contains(&format!("m-{}", m.id));
    let reports = removed.readdressed.iter().filter(|v| v.id == m.id).count();
    assert_eq!((events, listed, reports), (1, false, 1), "{body}");
}

/// A result already read stays on its row; an unread one moves to the person once.
#[test]
fn a_read_result_stays_and_an_unread_one_moves_once() {
    for read in [false, true] {
        let mut w = world();
        let n = w.open(LEAD).number;
        w.done(n, LEAD, "Review this").unwrap();
        let m = w
            .thread(n)
            .messages
            .into_iter()
            .find(|m| m.kind == "result")
            .unwrap();
        let c = w.id("chief");
        if read {
            w.ledger
                .receive_read(c, &[m.id], Read::Inbox, &cf_proto::cf_word::CfWord::bare())
                .unwrap();
        }
        let before = w.ledger.message(m.id).unwrap().unwrap();
        let removed = remove(&mut w, LEAD, &[], Some("chief"));
        let after = w.ledger.message(m.id).unwrap().unwrap();
        if read {
            assert_eq!(after, before);
            assert!(!removed.readdressed.iter().any(|v| v.id == m.id));
        } else {
            assert_eq!(
                (after.recipient.as_str(), after.state.as_str()),
                ("human", "queued")
            );
            assert_eq!(
                removed.readdressed.iter().filter(|v| v.id == m.id).count(),
                1
            );
        }
    }
}

/// A hold correction for a removed requester goes to its heir once, however often it is asked.
#[test]
fn a_hold_correction_reaches_the_heir_once() {
    let mut w = world();
    let f = w.hand(LEAD).unwrap().task.number;
    w.arrives(f);
    let note = w
        .ledger
        .note_hold(w.project, "chief", f, LEAD, "2027-01-01T00:00:00.000Z")
        .unwrap();
    if note.state == "queued" {
        w.ledger.begin_delivery(note.id).unwrap();
        w.ledger.confirm_delivery(note.id, None).unwrap();
    }
    remove(&mut w, "chief", &[], Some(OTHER));
    w.ledger.tell_it_goes_on(w.project, f).unwrap();
    w.ledger.tell_it_goes_on(w.project, f).unwrap();
    let notes: Vec<_> = w
        .thread(f)
        .messages
        .into_iter()
        .filter(|m| m.recipient == OTHER && m.body.contains("goes on"))
        .map(|m| (m.id, m.body))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
}

/// A landing whose window stopped keeps its attempt with the copy no longer busy: the removal of
/// the one who began it is refused and writes nothing.
#[test]
fn a_stopped_landings_attempt_refuses_the_removal() {
    let mut w = world();
    let n = w.open("chief").number;
    let copy = w.feature_copy(n).unwrap();
    w.ledger
        .copy_named(
            copy,
            &Named {
                folder: "/test/f".into(),
                branch: "cf/T-1".into(),
                base: "b".into(),
            },
        )
        .unwrap();
    w.ledger.copy_made(copy, &[]).unwrap();
    w.ledger
        .looked(
            w.project,
            n,
            "chief",
            &Look {
                head: "x1".into(),
                target: "h0".into(),
                branch: "main".into(),
            },
        )
        .unwrap();
    w.ledger
        .begin_landing(w.project, n, "chief", false)
        .unwrap();
    w.ledger
        .tell_stopped(
            copy,
            &Seen {
                copy: "tip".into(),
                target: "tip".into(),
            },
        )
        .unwrap();
    assert!(w.ledger.copy(copy).unwrap().busy.is_none());
    assert!(w.ledger.landing_attempt(copy).unwrap().is_some());
    let before = every_row(&w);
    let r = try_remove(&mut w, "chief", &[], Some(LEAD));
    assert_eq!(
        r.as_ref().err().and_then(|e| e.code()),
        Some("handover-broken"),
        "removal succeeded = {}",
        r.is_ok()
    );
    assert_eq!(every_row(&w), before);
}

/// A finished worker task the person asked for is the chief's to decide: its preview counts it.
#[test]
fn the_preview_counts_a_finished_human_request_the_chief_decides() {
    let mut w = world();
    let t = w.under("human", "worker", None).unwrap().task.number;
    let worker = w.assign(t);
    w.arrives(t);
    w.done(t, &worker, "Done").unwrap();
    let c = w.id("chief");
    let preview = w.ledger.leaving(w.project, c).unwrap();
    assert_eq!(preview.to_decide, 1);
    let decided = w.ledger.cancel_task(w.project, t, "chief").unwrap();
    assert_eq!(decided.state, "cancelled");
}

/// The summary a removal links to its inheritor stays while that inheritor is in the project:
/// neither the withdrawal nor the generic cancel takes it.
#[test]
fn a_linked_summary_refuses_the_generic_cancel() {
    let mut w = world();
    let removed = remove(&mut w, LEAD, &[], Some("chief"));
    let n = &removed.notes[0];
    assert!(!w.ledger.withdraw_note(n, "Fixture").unwrap());
    let outcome = w.ledger.cancel_message(n.id, "Fixture");
    assert!(outcome.is_err(), "cancel_message succeeded");
    assert_eq!(state(&w, n.id), "queued");
}

/// An accept under way marks its copy busy with no landing attempt: the removal of the one who
/// began it is refused and writes nothing, and goes through once the accept ends.
#[test]
fn an_accept_under_way_refuses_the_removal() {
    let mut w = world();
    let (_, t) = super::accept::done_under(&mut w);
    let copy = super::accept::begin(&mut w, t, LEAD).copy.id;
    assert!(w.ledger.landing_attempt(copy).unwrap().is_none());
    let before = every_row(&w);
    let refused = try_remove(&mut w, LEAD, &[], Some("chief"));
    assert_eq!(
        refused.as_ref().err().and_then(|e| e.code()),
        Some("handover-broken"),
        "removal succeeded = {}",
        refused.is_ok()
    );
    assert_eq!(every_row(&w), before);
    w.ledger.end_accept(copy).unwrap();
    try_remove(&mut w, LEAD, &[], Some("chief")).expect("removed once the accept ended");
}
