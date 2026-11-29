//! The notices that follow a task's decider (the leads design, section 3; step 5 of the build):
//! a hold, the stranded task, the question a restart closed with its wait. A lead's task is
//! told to the lead and never to the chief in its place; with no lead the decider of every task
//! is the chief, as `shown_notes.rs`, `cancel_waited_for.rs` and `closed_wait.rs` have it.

use cf_ledger::{
    MessageView, NewLead, NewNote, NewQuestion, NewTask, QuestionTo, QuestionWait, SHOWN,
};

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

/// The member's question to its task's giver.
fn asks(w: &mut World, session: &str, task: i64, words: &str) -> i64 {
    w.ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some(session.into()),
                body: Some(words.into()),
                task: Some(task),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("a question")
        .id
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

/// The notes `handle` was given that say `question` closed. The close notice has no task.
fn closed_notes(w: &World, handle: &str, question: i64) -> Vec<MessageView> {
    let words = format!("question m-{question} on T-");
    let mut found: Vec<_> = w
        .ledger
        .inbox(w.id(handle), 100)
        .expect("the inbox")
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(&words) && m.body.contains("closed when"))
        .collect();
    found.sort_by_key(|m| m.id);
    found
}

fn restart(w: &mut World) {
    w.ledger.begin_question_engine();
    w.ledger
        .close_questions_of_ended_engine()
        .expect("the earlier engine's questions closed");
}

fn wait_of(w: &World, question: i64) -> Option<QuestionWait> {
    w.ledger
        .waiting_questions(w.project)
        .expect("the waits")
        .into_iter()
        .find(|wait| wait.id == question)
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

#[test]
fn a_leads_closed_question_is_told_to_the_lead_and_the_chief_hears_nothing() {
    for received in [true, false] {
        let mut w = world();
        let lead = with_a_lead(&mut w);
        let (task, session) = at_work(&mut w, &lead);
        let question = asks(&mut w, &session, task, "Which grammar?");
        if received {
            w.deliver(question);
        }
        restart(&mut w);
        let told = closed_notes(&w, &lead, question);
        assert_eq!(told.len(), 1, "received {received}: {told:?}");
        assert!(
            told[0]
                .body
                .contains(&format!("question m-{question} on T-{task} closed when")),
            "{}",
            told[0].body
        );
        assert_eq!(
            told[0].body.contains("Question: Which grammar?"),
            !received,
            "received {received}: {}",
            told[0].body
        );
        assert!(
            closed_notes(&w, "chief", question).is_empty(),
            "received {received}"
        );
        w.deliver(told[0].id);
        let wait = wait_of(&w, question).expect("the lead's wait");
        assert_eq!(wait.recipient, lead);
    }
}

#[test]
fn a_leads_closed_question_waits_until_the_lead_itself_acts_on_the_task() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let question = asks(&mut w, &session, task, "Which grammar?");
    w.deliver(question);
    restart(&mut w);
    w.deliver(closed_notes(&w, &lead, question)[0].id);
    assert!(wait_of(&w, question).is_some());
    // The chief's word to that member about the task is not the lead's act.
    w.note("chief", &session, task, "Mind the tests");
    assert!(
        wait_of(&w, question).is_some(),
        "another coordinator's message ends no wait"
    );
    let remind = w
        .ledger
        .remind_question(
            w.project,
            question,
            None,
            &NewNote {
                from: None,
                to: lead.clone(),
                task: Some(task),
                body: "It closed".into(),
            },
        )
        .expect("a reminder is asked")
        .expect("the wait is still eligible");
    assert_eq!(remind.recipient, lead);
    w.note(&lead, &session, task, "Use PEG");
    assert!(wait_of(&w, question).is_none(), "the lead's word ends it");
}

#[test]
fn a_chiefs_closed_question_still_waits_for_the_chiefs_act_alone_with_a_lead_there() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, "chief");
    let question = asks(&mut w, &session, task, "Which grammar?");
    w.deliver(question);
    restart(&mut w);
    assert!(closed_notes(&w, &lead, question).is_empty());
    w.deliver(closed_notes(&w, "chief", question)[0].id);
    w.note(&lead, &session, task, "Hello");
    assert!(
        wait_of(&w, question).is_some(),
        "the lead's word ends nothing"
    );
    w.note("chief", &session, task, "Use PEG");
    assert!(wait_of(&w, question).is_none());
}
