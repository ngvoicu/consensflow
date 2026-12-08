//! A removal with its work (leads step 10b, `[LEAD-17]`): what step 10a's questions, waits and
//! pauses do once `Ledger::remove_coordinator` moves the tasks' requesters, which 10a's fixture
//! (`testing::retire_for_tests`) left as they were. Each test is red on main: the removal did not
//! exist.

use cf_ledger::{Handover, MessageView, NewQuestion, Removed};
use serde_json::json;

use super::fixture::{gated_world, world, World};
use super::handover::{
    a_lead, a_pause, answer_by, asks, at_work, close_notice, feature_of, id, task_id, wait_of,
};

fn remove(w: &mut World, who: &str, features: &[(i64, &str)], rest: &str) -> Removed {
    let handover = Handover {
        features: features
            .iter()
            .map(|(number, heir)| (*number, (*heir).to_owned()))
            .collect(),
        rest: Some(rest.to_owned()),
    };
    let who = id(w, who);
    w.ledger
        .remove_coordinator(w.project, who, &handover)
        .expect("removed")
}

fn summary_to<'a>(removed: &'a Removed, w: &World, heir: &str) -> &'a MessageView {
    let heir = id(w, heir);
    removed
        .notes
        .iter()
        .find(|note| note.recipient_id == heir)
        .expect("a summary for the inheritor")
}

fn requester_of(w: &World, number: i64) -> String {
    w.ledger
        .task(w.project, number)
        .unwrap()
        .unwrap()
        .task
        .requester
}

/// A closed question's wait whose inheritor is a lead, not the chief: once the removal moves the
/// task to that lead, the lead decides it, so the wait is the lead's from its summary, and its
/// own act ends it. Red on main (T-2627's open case): with the requester left as it was, the
/// decider was the chief, no hop's inheritor, and the wait was nobody's.
#[test]
fn a_closed_wait_inherited_by_a_lead_waits_on_that_lead() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close = close_notice(&w, question);
    w.deliver(close);
    assert!(wait_of(&w, question).is_some(), "the lead's wait");
    let removed = remove(&mut w, &a, &[(f, &b)], "chief");
    assert_eq!(requester_of(&w, task), b);
    assert!(
        wait_of(&w, question).is_none(),
        "no clock before the summary"
    );
    let summary = summary_to(&removed, &w, &b).id;
    w.deliver(summary);
    let wait = wait_of(&w, question).expect("the inheritor's wait");
    assert_eq!(wait.recipient, b);
    assert_eq!(Some(wait.received_at), w.message(summary).delivered_at);
    w.note(&b, &zeus, task, "Go on with LL(1)");
    assert!(wait_of(&w, question).is_none(), "its own act ends it");
}

/// The worker's turn-end note on a removed lead's pause, written once before the removal, is not
/// written again after the removal moved the task to its inheritor: one note for the tell. Red
/// on main: no removal moved the requester (10a's test stood one in by hand).
#[test]
fn a_turn_end_note_written_before_the_removal_is_not_written_again() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Website");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let q = a_pause(&mut w, &a, task, &zeus);
    w.deliver(q.id);
    let first = w
        .ledger
        .note_paused_answer(w.project, task, &zeus, q.id, None, "Stopped")
        .unwrap()
        .unwrap();
    assert_eq!(first.recipient, a);
    w.deliver(first.id);
    remove(&mut w, &a, &[(f, &b)], "chief");
    assert_eq!(requester_of(&w, task), b);
    let retry = w
        .ledger
        .note_paused_answer(w.project, task, &zeus, q.id, None, "Stopped")
        .unwrap();
    assert!(
        retry.is_none(),
        "one note for the tell: {:?}",
        retry.map(|m| (m.id, m.recipient))
    );
    let notes: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM message WHERE task_id = ? AND sender_id IS NULL AND kind = 'note'
               AND body LIKE '%Stopped%'",
            [task_id(&w, task)],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(notes, 1);
}

/// The pause with words is handed before any task moves (section 6's order): the worker's
/// answer goes to the feature's inheritor and names the pause. Red on main: no removal; and a
/// removal that moved the task first would find the pause's task no longer the lead's, and hand
/// the pause to nobody.
#[test]
fn a_pause_is_handed_before_its_task_moves() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let pause = a_pause(&mut w, &a, task, &zeus);
    w.deliver(pause.id);
    let removed = remove(&mut w, &a, &[(f, &b)], "chief");
    assert!(
        removed.to_answer.iter().any(|m| m.id == pause.id),
        "the summary's pauses to end"
    );
    let answer = answer_by(&mut w, pause.id, &zeus, "Stopped at the lexer").expect("accepted");
    assert_eq!(answer.recipient, b);
    assert_eq!(
        w.ledger.answer_to_current_pause(answer.id).unwrap(),
        Some(task)
    );
    let body = &summary_to(&removed, &w, &b).body;
    assert!(body.contains(&format!("m-{}", pause.id)), "{body}");
}

/// The worker's answer to a removed lead's pause that no window had yet goes to the inheritor in
/// place, and is still the pause's answer. Red on main: no removal; and 10a passed a pause whose
/// answer was queued to nobody.
#[test]
fn an_unseen_answer_to_a_removed_leads_pause_reaches_the_inheritor_as_the_pauses_answer() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let pause = a_pause(&mut w, &a, task, &zeus);
    w.deliver(pause.id);
    let answer = answer_by(&mut w, pause.id, &zeus, "Stopped at the lexer").expect("answered");
    assert_eq!(
        (answer.recipient.as_str(), answer.state.as_str()),
        (a.as_str(), "queued")
    );
    let removed = remove(&mut w, &a, &[(f, &b)], "chief");
    let now = w.message(answer.id);
    assert_eq!(
        (now.recipient.as_str(), now.state.as_str()),
        (b.as_str(), "queued")
    );
    assert!(removed.readdressed.iter().any(|m| m.id == answer.id));
    assert_eq!(
        w.ledger.answer_to_current_pause(answer.id).unwrap(),
        Some(task)
    );
}

/// The chief leaves with work and a held brief, and a chief is added: the new chief is another
/// participant, reads none of the old one's mail, its private conversation or the question its
/// inheritor took, and does not see the held brief's words; the summary to the lead names that
/// task by number only, and calls the one who left `@chief`. Red on main: no removal.
#[test]
fn a_chief_removed_then_added_reads_nothing_of_the_old_one() {
    let mut w = gated_world();
    let lead = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "Which dialect?");
    w.ledger.approve_message(question.id, "human").unwrap();
    w.deliver(question.id);
    let held = w
        .ledger
        .create_task(
            w.project,
            &cf_ledger::NewTask {
                from: "chief".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Quetzal pricing\n\nThe private plan.".into(),
                ..cf_ledger::NewTask::default()
            },
        )
        .unwrap()
        .task
        .number;
    let held_brief = w.assign(held, "diana").message.expect("its brief");
    assert_eq!(held_brief.state, "gated");
    let old = id(&w, "chief");
    let removed = remove(&mut w, "chief", &[], &lead);
    let body = &summary_to(&removed, &w, &lead).body;
    assert!(body.contains("@chief was removed"), "{body}");
    assert!(!body.contains("chief-1"), "{body}");
    assert!(body.contains(&format!("T-{held}")), "{body}");
    assert!(!body.contains("Quetzal"), "{body}");
    assert!(body.contains(&format!("m-{}", question.id)), "{body}");
    assert_eq!(requester_of(&w, held), lead);
    let added = w
        .ledger
        .add_chief(
            w.project,
            &cf_ledger::NewChief {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
            },
            None,
        )
        .expect("a new chief");
    assert_ne!(added.id, old);
    assert!(!w.ledger.may_read(w.project, added.id, question.id).unwrap());
    assert!(w
        .ledger
        .may_read(w.project, id(&w, &lead), question.id)
        .unwrap());
    assert!(
        w.ledger.inbox(added.id, 200).unwrap().is_empty(),
        "no mail of the old one"
    );
    assert!(!w.ledger.sees_brief(w.project, held, "chief").unwrap());
    assert!(!w.ledger.sees_brief(w.project, held, &lead).unwrap());
    let history = w.ledger.chief_history(w.project).unwrap();
    assert!(
        history.is_empty(),
        "the old chief's conversation is not the new one's"
    );
    let words = w
        .ledger
        .answer(question.id, added.id, Some(&json!("ANSI")), None)
        .unwrap_err();
    assert_eq!(words.code(), Some("not-your-question"));
}

/// A pause of the one who left, written with words to its worker, on a feature that went to a
/// lead: the question the worker asked before is the lead's, and the lead answers it.
#[test]
fn a_question_read_by_the_lead_who_left_is_answered_by_the_features_inheritor() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = w
        .ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some(zeus.clone()),
                body: Some("Which grammar?".into()),
                task: Some(task),
                ..NewQuestion::default()
            },
            &cf_ledger::QuestionTo::TaskGiver,
        )
        .unwrap();
    w.deliver(question.id);
    let removed = remove(&mut w, &a, &[(f, &b)], "chief");
    assert!(removed.to_answer.iter().any(|m| m.id == question.id));
    let body = &summary_to(&removed, &w, &b).body;
    assert!(
        body.contains(&format!("cf answer m-{}", question.id)),
        "{body}"
    );
    answer_by(&mut w, question.id, &b, "PEG").expect("the inheritor answers");
}

/// The close notice of a closed question's wait has no task of its own: found by its wait's
/// link, it goes with its question to the feature's inheritor, never to the rest's.
#[test]
fn an_unread_close_notice_follows_its_wait_to_the_features_heir() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which option?").id;
    w.deliver(question);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let notice = close_notice(&w, question);
    assert_eq!(w.message(notice).state, "queued");
    let removed = remove(&mut w, &a, &[(f, &b)], "chief");
    assert_eq!(w.message(notice).recipient, b);
    assert!(summary_to(&removed, &w, &b)
        .body
        .contains(&format!("m-{notice}")));
}

/// An answer of the one who left that is on its way, approved, waits for nobody's approval.
#[test]
fn an_approved_answer_is_told_as_on_its_way() {
    let mut w = world();
    let a = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "Choose?");
    w.deliver(question.id);
    let reply = answer_by(&mut w, question.id, "chief", "Reply").unwrap();
    assert_eq!(reply.state, "queued");
    let removed = remove(&mut w, "chief", &[], &a);
    let body = &summary_to(&removed, &w, &a).body;
    assert!(!body.contains("waits for approval"), "{body}");
    assert!(body.contains(&format!("m-{}", question.id)), "{body}");
}

/// A held answer passed on twice is still told as its author's, the old chief's, by the name
/// it had: never the lead between, never `@chief-1`.
#[test]
fn a_held_answer_keeps_its_author_along_a_chain() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "What next?");
    w.ledger.approve_message(question.id, "human").unwrap();
    w.deliver(question.id);
    let reply = answer_by(&mut w, question.id, "chief", "Reply").unwrap();
    assert_eq!(reply.state, "gated");
    remove(&mut w, "chief", &[], &a);
    let removed = remove(&mut w, &a, &[], &b);
    let body = &summary_to(&removed, &w, &b).body;
    assert!(body.contains("answer by @chief "), "{body}");
    assert!(!body.contains(&format!("answer by @{a}")), "{body}");
    assert!(!body.contains("@chief-"), "{body}");
}

/// The person declines the removed chief's answer: the inheritor is told it was `@chief`'s.
#[test]
fn a_declined_answer_of_a_removed_chief_names_the_chief() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "What next?");
    w.ledger.approve_message(question.id, "human").unwrap();
    w.deliver(question.id);
    let reply = answer_by(&mut w, question.id, "chief", "Reply").unwrap();
    remove(&mut w, "chief", &[], &a);
    w.ledger.decline_message(reply.id, "human").unwrap();
    let heir = id(&w, &a);
    let told = w
        .ledger
        .inbox(heir, 200)
        .unwrap()
        .into_iter()
        .find(|m| m.body.contains("declined the answer"))
        .expect("the inheritor is told");
    assert!(
        told.body.contains("the answer @chief gave"),
        "{}",
        told.body
    );
    assert!(!told.body.contains("@chief-"), "{}", told.body);
}

/// Eighteen thousand questions on one task pass the summary's limit: its numbers-only form
/// states the commands once and keeps every number and the roster. Red on `48a82b003`: two
/// commands a question cut the list at m-15193 and lost the roster.
#[test]
fn a_summary_of_thousands_of_questions_keeps_every_number() {
    let mut w = world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Build");
    let (task, worker) = at_work(&mut w, &a, Some(f), "zeus");
    let q = asks(&mut w, &worker, task, "Ordinary question");
    w.deliver(q.id);
    // Copies of the delivered question, contiguous ids, one statement.
    let count: i64 = 18_000;
    w.ledger
        .sqlite()
        .execute(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?2)
             INSERT INTO message(project_id, sender_id, recipient_id, task_id, kind, body, state,
                                 created_at, delivered_at)
             SELECT project_id, sender_id, recipient_id, task_id, kind, body, state, created_at,
                    delivered_at
               FROM message, seq WHERE message.id = ?1",
            rusqlite::params![q.id, count - 1],
        )
        .unwrap();
    let removed = remove(&mut w, &a, &[], "chief");
    assert_eq!(removed.to_answer.len(), count as usize);
    let body = &summary_to(&removed, &w, "chief").body;
    assert!(body.encode_utf16().count() <= 1_000_000);
    assert_eq!(body.matches("cf answer").count(), 1, "the commands once");
    let named: std::collections::HashSet<i64> = body
        .split("m-")
        .skip(1)
        .filter_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect();
    let missing: Vec<_> = removed
        .to_answer
        .iter()
        .filter(|m| !named.contains(&m.id))
        .map(|m| m.id)
        .collect();
    assert!(
        missing.is_empty(),
        "{} missing, first {:?}",
        missing.len(),
        missing.first()
    );
    assert!(body.contains("The coordinators now:"), "the roster");
}
