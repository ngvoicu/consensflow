//! A member's question on a lead's task, as the ledger places it (the leads design, section 3;
//! step 4 of the build): the recipient is the decider of the task its window holds, resolved
//! before the question is written; the answer is the recipient's and goes back by the same
//! binding; a question's reminder waits on that recipient.

use super::fixture::{world, World};
use cf_ledger::{NewLead, NewQuestion, NewTask, QuestionTo};
use serde_json::json;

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
    // A lead's task that changes files goes under a feature of its own.
    let feature = from.starts_with("lead-").then(|| {
        w.ledger
            .open_feature(
                w.project,
                &cf_ledger::NewFeature {
                    owner: from.into(),
                    requester: from.into(),
                    brief: "The site".into(),
                    ..cf_ledger::NewFeature::default()
                },
            )
            .expect("its feature")
            .number
    });
    let created = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature,
                from: from.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .expect("a task for the tier");
    let task = created.task.number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    (task, session)
}

/// The member's own question, as the engine puts last words that ask.
fn asks_its_giver(w: &mut World, session: &str, task: i64, words: &str) -> cf_ledger::MessageView {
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
}

#[test]
fn a_lead_asked_to_question_the_human_is_sent_to_its_own_terminal() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    for (from, expected) in [
        (
            lead.as_str(),
            "the human is asked in your terminal, not on the board",
        ),
        (
            "chief",
            "the human is asked in the chief's terminal, not on the board",
        ),
    ] {
        let error = w
            .ledger
            .ask_to(
                w.project,
                &NewQuestion {
                    from: Some(from.to_owned()),
                    body: Some("Which?".to_owned()),
                    ..NewQuestion::default()
                },
                &QuestionTo::Named("human".to_owned()),
            )
            .unwrap_err();
        assert_eq!(error.code(), Some("ask-in-your-terminal"));
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn a_members_question_on_a_leads_task_is_the_leads_and_only_the_lead_answers_it() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let question = asks_its_giver(&mut w, &session, task, "Which grammar?");
    assert_eq!(question.recipient, lead);
    assert_eq!(question.task_number, Some(task));
    w.deliver(question.id);
    let refused = w
        .ledger
        .answer(question.id, w.id("chief"), Some(&json!("PEG")), None)
        .expect_err("the chief was not asked");
    assert_eq!(refused.code(), Some("not-your-question"));
    let answer = w
        .ledger
        .answer(question.id, w.id(&lead), Some(&json!("PEG")), None)
        .expect("the lead answers");
    assert_eq!(answer.recipient, session);
    assert_eq!(answer.task_number, Some(task));
    assert_eq!(
        w.ledger.task(w.project, task).unwrap().unwrap().task.state,
        "working"
    );
}

#[test]
fn a_question_on_a_leads_task_waits_on_the_lead_once_the_lead_has_it() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let question = asks_its_giver(&mut w, &session, task, "Which grammar?");
    assert!(
        w.ledger.waiting_questions(w.project).unwrap().is_empty(),
        "not received yet"
    );
    w.deliver(question.id);
    let waits = w.ledger.waiting_questions(w.project).unwrap();
    assert_eq!(waits.len(), 1);
    assert_eq!(
        (
            waits[0].id,
            waits[0].recipient.as_str(),
            waits[0].recipient_id
        ),
        (question.id, lead.as_str(), w.id(&lead))
    );
}

#[test]
fn a_members_question_with_no_task_and_on_the_humans_task_is_the_chiefs_with_a_lead_there() {
    let mut w = world();
    with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, "human");
    let question = asks_its_giver(&mut w, &session, task, "Which grammar?");
    assert_eq!(question.recipient, "chief");
}

#[test]
fn a_named_question_keeps_its_name_whoever_gave_the_task() {
    // `Ledger::ask` names its recipient, as every test and tool of the ledger asks today.
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let question = w.ask(&session, task, "Which grammar?");
    assert_eq!(question.recipient, "chief");
}

/// A member's own question bound to no task (its window holds none) is the chief's, with a lead
/// in the project (the leads design, section 3).
#[test]
fn a_members_question_bound_to_no_task_is_the_chiefs_with_a_lead_there() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let question = w
        .ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some("zeus".into()),
                body: Some("Which grammar?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("a question");
    assert_eq!(
        (question.recipient.as_str(), question.task_number),
        ("chief", None)
    );
    assert!(w
        .ledger
        .inbox(w.id(&lead), 100)
        .unwrap()
        .iter()
        .all(|m| m.kind != "question"));
}

/// A member's own question is put to its task's giver: a `to` given with it is read by nothing,
/// and a debug build says so (T-2452's finding 5).
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a question put to its task's giver names no recipient")]
fn a_question_put_to_its_task_s_giver_names_no_recipient_of_its_own() {
    let mut w = world();
    let (task, session) = at_work(&mut w, "chief");
    let _ = w.ledger.ask_to(
        w.project,
        &NewQuestion {
            from: Some(session),
            to: "chief".into(),
            body: Some("Which grammar?".into()),
            task: Some(task),
            ..NewQuestion::default()
        },
        &QuestionTo::TaskGiver,
    );
}
