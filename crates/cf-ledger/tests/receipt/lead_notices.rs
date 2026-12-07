//! The notices that follow a task's decider (the leads design, section 3; step 5 of the build):
//! a hold, the stranded task, the question a restart closed with its wait. A lead's task is
//! told to the lead and never to the chief in its place; with no lead the decider of every task
//! is the chief, as `shown_notes.rs`, `cancel_waited_for.rs` and `closed_wait.rs` have it.

use cf_ledger::{
    MessageView, NewLead, NewNote, NewQuestion, NewTask, QuestionTo, QuestionWait, Read, SHOWN,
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
    let feature = w.feature_of(from);
    let task = w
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
        let feature = w.feature_of(from);
        w.ledger
            .create_task(
                w.project,
                &NewTask {
                    feature,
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
            &cf_ledger::testing::expected(&w.ledger, w.project, question, None),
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

/// How the recipient's wait is closed: the engine restarted, or the project closed and was
/// resumed.
#[derive(Debug, Clone, Copy)]
enum Ended {
    Restart,
    CloseAndResume,
}

/// How words reach the member's window: pasted, or read in its inbox.
#[derive(Debug, Clone, Copy)]
enum Reaches {
    Paste,
    Inbox,
}

/// A lead's task with the lead's question closed by `ended` and its note delivered.
fn lead_waits(w: &mut World, ended: Ended) -> (i64, String, String, i64) {
    let lead = with_a_lead(w);
    let (task, session) = at_work(w, &lead);
    let question = asks(w, &session, task, "Which grammar?");
    w.deliver(question);
    match ended {
        Ended::Restart => restart(w),
        Ended::CloseAndResume => {
            w.edit(|db| {
                db.execute("UPDATE project SET state = 'suspended'", [])
                    .expect("closed");
            });
            let window = w.id(&session);
            w.ledger
                .close_question_window(window, None)
                .expect("its window ended");
            w.edit(|db| {
                db.execute("UPDATE project SET state = 'open'", [])
                    .expect("resumed");
            });
        }
    }
    let note = closed_notes(w, &lead, question)[0].id;
    w.deliver(note);
    assert!(wait_of(w, question).is_some(), "{ended:?}");
    (task, session, lead, question)
}

/// The words `id` reach `session`'s window.
fn reach(w: &mut World, session: &str, id: i64, how: Reaches) {
    match how {
        Reaches::Paste => {
            w.deliver(id);
        }
        Reaches::Inbox => {
            let window = w.id(session);
            w.ledger
                .receive_read(
                    window,
                    &[id],
                    Read::Inbox,
                    &cf_proto::cf_word::CfWord::bare(),
                )
                .expect("read");
        }
    }
}

fn reminds(w: &mut World, question: i64, to: &str, task: i64) -> bool {
    let wait = wait_of(w, question);
    let previous = wait.and_then(|wait| wait.reminder).map(|note| note.id);
    w.ledger
        .remind_question(
            w.project,
            question,
            &cf_ledger::testing::expected(&w.ledger, w.project, question, previous),
            &NewNote {
                from: None,
                to: to.into(),
                task: Some(task),
                body: "It closed".into(),
            },
        )
        .expect("a reminder is asked")
        .is_some()
}

#[test]
fn another_coordinators_words_that_reach_the_member_end_no_closed_question_wait() {
    for ended in [Ended::Restart, Ended::CloseAndResume] {
        for how in [Reaches::Paste, Reaches::Inbox] {
            let mut w = world();
            let (task, session, lead, question) = lead_waits(&mut w, ended);
            let note = w.note("chief", &session, task, "Mind the tests").id;
            reach(&mut w, &session, note, how);
            assert!(wait_of(&w, question).is_some(), "{ended:?} {how:?}");
            assert!(reminds(&mut w, question, &lead, task), "{ended:?} {how:?}");
            // Its own word ends it, though the other's reached the member before.
            w.note(&lead, &session, task, "Use PEG");
            assert!(wait_of(&w, question).is_none(), "{ended:?} {how:?}");
        }
    }
}

#[test]
fn another_coordinators_words_release_the_tasks_hold_on_new_words_all_the_same() {
    let mut w = world();
    let (task, session, _lead, _question) = lead_waits(&mut w, Ended::Restart);
    assert_eq!(w.state(task), "waiting");
    let note = w.note("chief", &session, task, "Mind the tests").id;
    w.deliver(note);
    assert_eq!(w.state(task), "working", "the member has new words");
}

#[test]
fn the_persons_words_and_the_recipients_answer_end_a_wait_the_other_could_not() {
    for how in [Reaches::Paste, Reaches::Inbox] {
        // The human's words reaching the member end it, as they always have.
        let mut w = world();
        let (task, session, _lead, question) = lead_waits(&mut w, Ended::Restart);
        let other = w.note("chief", &session, task, "Mind the tests").id;
        reach(&mut w, &session, other, how);
        let humans = w.note("human", &session, task, "Use PEG").id;
        assert!(wait_of(&w, question).is_some(), "{how:?}: queued only");
        reach(&mut w, &session, humans, how);
        assert!(wait_of(&w, question).is_none(), "{how:?}");
    }
}

#[test]
fn a_wait_another_coordinator_left_running_ends_with_the_task_for_good() {
    let mut w = world();
    let (task, session, lead, question) = lead_waits(&mut w, Ended::Restart);
    let note = w.note("chief", &session, task, "Mind the tests").id;
    w.deliver(note);
    w.ledger
        .cancel_task(w.project, task, &lead)
        .expect("its decider calls it off");
    assert!(wait_of(&w, question).is_none());
    // Whatever state the task is put back in, the wait is over.
    w.edit(|db| {
        db.execute("UPDATE task SET state = 'working'", [])
            .expect("at work again");
    });
    assert!(wait_of(&w, question).is_none());
}

/// The lead's task becomes the chief's, as a hand-over or a move leaves it: the lead holds a
/// question of a task it no longer decides.
fn moves_to_the_chief(w: &mut World) {
    w.edit(|db| {
        db.execute(
            "UPDATE task SET requester_id = (SELECT id FROM participant WHERE handle = 'chief')",
            [],
        )
        .expect("the chief's now");
    });
}

#[test]
fn a_closed_questions_wait_passes_to_the_tasks_decider_of_the_day() {
    for received in [true, false] {
        let mut w = world();
        let lead = with_a_lead(&mut w);
        let (task, session) = at_work(&mut w, &lead);
        let question = asks(&mut w, &session, task, "Which grammar?");
        if received {
            w.deliver(question);
        }
        moves_to_the_chief(&mut w);
        restart(&mut w);
        assert!(
            closed_notes(&w, &lead, question).is_empty(),
            "received {received}: the lead can act no more"
        );
        let told = closed_notes(&w, "chief", question);
        assert_eq!(told.len(), 1, "received {received}: {told:?}");
        let body = &told[0].body;
        for said in [
            format!(
                "It was put to @{lead}; T-{task} is yours to decide, so it is yours to settle."
            ),
            "Question: Which grammar?".to_owned(),
            format!("cf tell T-{task}"),
        ] {
            assert!(body.contains(&said), "received {received} {said}: {body}");
        }
        w.deliver(told[0].id);
        let wait = wait_of(&w, question).expect("the chief's wait");
        assert_eq!(wait.recipient, "chief");
        assert!(reminds(&mut w, question, "chief", task));
        // The lead's words are another coordinator's now: they end nothing.
        let leads = w.note(&lead, &session, task, "PEG, I think").id;
        w.deliver(leads);
        assert!(wait_of(&w, question).is_some(), "received {received}");
        w.note("chief", &session, task, "Use PEG");
        assert!(wait_of(&w, question).is_none(), "received {received}");
    }
}

#[test]
fn an_answer_that_did_not_arrive_passes_the_wait_to_the_decider_too() {
    let mut w = world();
    let lead = with_a_lead(&mut w);
    let (task, session) = at_work(&mut w, &lead);
    let question = asks(&mut w, &session, task, "Which grammar?");
    w.deliver(question);
    let answer = w
        .ledger
        .answer(question, w.id(&lead), Some(&serde_json::json!("PEG")), None)
        .expect("an answer")
        .id;
    moves_to_the_chief(&mut w);
    restart(&mut w);
    let returned = w
        .message(answer)
        .reason
        .expect("returned")
        .strip_prefix("returned in m-")
        .expect("its note")
        .parse::<i64>()
        .expect("a number");
    // The author has its words back, and is offered no move on the task.
    let body = w.message(returned).body;
    assert_eq!(w.message(returned).recipient, lead);
    assert!(body.contains("is @chief's to decide"), "{body}");
    for offered in ["cf tell", "cf task finish"] {
        assert!(!body.contains(offered), "{offered}: {body}");
    }
    // The decider is told once, and the wait is its own.
    let told = closed_notes(&w, "chief", question);
    assert_eq!(told.len(), 1, "{told:?}");
    for said in ["Question: Which grammar?", "it is yours to settle"] {
        assert!(told[0].body.contains(said), "{said}: {}", told[0].body);
    }
    w.deliver(returned);
    assert!(
        wait_of(&w, question).is_none(),
        "the clock starts at the decider's receipt, not the author's"
    );
    w.deliver(told[0].id);
    assert_eq!(wait_of(&w, question).expect("the wait").recipient, "chief");
}
