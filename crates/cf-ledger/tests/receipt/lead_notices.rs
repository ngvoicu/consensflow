//! The notices that follow a task's decider (the leads design, section 3; step 5 of the build):
//! a hold and the stranded task. A lead's task is
//! told to the lead and never to the chief in its place; with no lead the decider of every task
//! is the chief, as `shown_notes.rs` and `cancel_waited_for.rs` have it.

use cf_ledger::{MessageView, NewLead, NewTask, SHOWN};

use super::fixture::{world, World};

const UNTIL: &str = "2026-10-10T15:00:00.000Z";

fn with_a_lead(w: &mut World) -> String {
    w.ledger
        .add_lead(
            w.project,
            &NewLead {
                harness: "devin".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .expect("a lead")
        .handle
}

/// A task `from` gave the standard workers, at work in a session of zeus, its brief delivered.
fn at_work(w: &mut World, from: &str) -> (i64, String) {
    let task = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: from.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .expect("a task for the tier")
        .task
        .number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    (task, session)
}

/// ConsensFlow's notes to `handle` about `task`, oldest first.
fn notes(w: &World, handle: &str, task: i64) -> Vec<MessageView> {
    let mut found: Vec<_> = w
        .ledger
        .inbox(w.id(handle), 100)
        .expect("the inbox")
        .into_iter()
        .filter(|m| m.kind == "note" && m.sender.is_none() && m.task_number == Some(task))
        .collect();
    found.sort_by_key(|m| m.id);
    found
}

#[test]
fn a_hold_of_a_leads_task_is_typed_to_the_lead_once_and_the_chief_hears_none() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let first = w
        .ledger
        .note_hold(w.project, &lead, task, &session, UNTIL)
        .expect("a note");
    assert_eq!(first.recipient, lead);
    assert_eq!(first.state, "queued");
    assert_eq!(first.receipt.get(SHOWN), None);
    w.deliver(first.id);
    let again = w
        .ledger
        .note_hold(w.project, &lead, task, &session, UNTIL)
        .expect("a note");
    assert_eq!(again.state, "read", "the same hold is shown, not typed");
    assert!(again.receipt.get(SHOWN).is_some());
    assert_eq!(w.next(&lead), None, "it starts no turn");
    assert!(notes(&w, "chief", task).is_empty());
}

#[test]
fn a_task_stranded_by_a_cancelled_prerequisite_tells_its_own_decider() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    // The blocker is zeus's by name; one waiter is the lead's, one the chief's, one the human's.
    let mut give = |from: &str, to: Option<&str>, needs: &[u64], body: &str| {
        w.ledger
            .create_task(
                w.project,
                &NewTask {
                    from: from.into(),
                    to: to.map(str::to_owned),
                    pool: to.is_none().then(|| "worker".to_owned()),
                    tier: to.is_none().then(|| "standard".to_owned()),
                    needs: needs.to_vec(),
                    body: body.into(),
                    ..NewTask::default()
                },
            )
            .expect("a task")
            .task
            .number
    };
    let blocker = u64::try_from(give(&lead, Some("zeus"), &[], "Parser")).expect("a number");
    let leads = give(&lead, None, &[blocker], "Docs");
    let chiefs = give("chief", None, &[blocker], "Tests");
    let humans = give("human", None, &[blocker], "Review");
    w.ledger
        .remove_member(w.project, "zeus")
        .expect("zeus leaves");
    let said = |number| format!("T-{number} waits on cancelled T-{blocker} and will never start.");
    let heard = |w: &World, handle: &str, number: i64| -> Vec<String> {
        notes(w, handle, number)
            .into_iter()
            .map(|m| m.body)
            .filter(|body| body.contains("will never start"))
            .collect()
    };
    assert_eq!(heard(&w, &lead, leads), [said(leads)]);
    assert!(heard(&w, "chief", leads).is_empty());
    assert_eq!(heard(&w, "chief", chiefs), [said(chiefs)]);
    assert_eq!(
        heard(&w, "chief", humans),
        [said(humans)],
        "the human's task is the chief's to decide"
    );
    assert!(heard(&w, &lead, chiefs).is_empty());
}
