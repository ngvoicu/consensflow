//! A task finished while a question of its window is open leaves nobody waiting for the
//! answer (T-1119, from the review of T-1125): the chief's Finish takes the words a turn
//! ended on as the result, and the question those words were raised as (`turn_end::asks` of
//! the engine) is withdrawn with the move, so `cf answer` cannot reach it and the words are
//! not asked twice. A question with an answer that stands is its answerer's, and the chief's
//! own tell is not the window's question.

use cf_ledger::Claim;
use serde_json::json;

use crate::fixture::{gated_world, world, World};

/// T-1 given to zeus, its brief received, and a question of its asked and given to the chief:
/// the task, the question.
fn asked(w: &mut World) -> (i64, i64) {
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let question = w.ask("zeus", task, "Which format?").id;
    assert_eq!(w.state(task), "waiting");
    (task, question)
}

/// What the chief is told on answering `question`: the code of the refusal, or none.
fn answering(w: &mut World, question: i64) -> Option<&'static str> {
    let chief = w.id("chief");
    w.ledger
        .answer(question, chief, Some(&json!("Tabs")), None)
        .err()
        .and_then(|refused| refused.code())
}

#[test]
fn a_waiting_task_finished_withdraws_its_open_question_and_the_chief_cannot_answer_it() {
    let mut w = world();
    let (task, question) = asked(&mut w);

    w.ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    assert_eq!(w.state(task), "done");
    assert_eq!(w.message(question).state, "cancelled");
    assert_eq!(
        w.message(question).reason.as_deref(),
        Some("T-1 gave its result with it unanswered")
    );
    assert_eq!(answering(&mut w, question), Some("question-withdrawn"));
    // The chief's list of what waits for it has none.
    let open = w.ledger.chief_open_work(w.project).expect("the open work");
    assert!(open.questions.iter().all(|asked| asked.id != question));
}

#[test]
fn the_windows_own_done_leaves_its_open_question_to_be_answered_as_it_always_did() {
    // The window's `cf task done` is its own word, not the chief's: the question it asked
    // stays open until the task is accepted (`chief_open_work`'s tests hold it).
    let mut w = world();
    let (task, question) = asked(&mut w);

    w.ledger
        .record_result(w.project, task, "Done after all")
        .expect("a result");
    assert_ne!(w.message(question).state, "cancelled");
    assert_eq!(answering(&mut w, question), None, "the answer is taken");
}

#[test]
fn a_paused_task_finished_withdraws_the_question_it_was_paused_on() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.pause(task);
    assert_eq!(w.state(task), "paused");

    w.ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    assert_eq!(w.message(question).state, "cancelled");
    assert_eq!(answering(&mut w, question), Some("question-withdrawn"));
}

#[test]
fn a_question_not_yet_given_to_the_chief_is_never_given() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    // The chief's queue is not read: the question is still queued.
    let question = w.ask("zeus", task, "Which format?").id;
    assert_eq!(w.message(question).state, "queued");

    w.ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    assert_eq!(w.message(question).state, "cancelled");
    // What is next for the chief is the result, not the question.
    assert_ne!(
        w.next("chief"),
        Some(question),
        "the question is never given"
    );
}

#[test]
fn a_question_with_an_answer_that_stands_is_left_as_it_is() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    let answer = w.answer(question, "Tabs");

    w.ledger
        .record_finished(w.project, task, "Done", (0, 0))
        .expect("finished");
    assert_ne!(w.message(question).state, "cancelled");
    assert_ne!(w.message(answer.id).state, "cancelled");
    // A second answer is refused as it always was.
    assert_eq!(answering(&mut w, question), Some("already-answered"));
}

#[test]
fn the_chiefs_tell_is_not_a_question_of_the_window_and_is_left_alone() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let session = w
        .ledger
        .task(w.project, task)
        .expect("a read")
        .expect("the task")
        .task
        .assignee
        .expect("its session");
    let told = w.tell(&session, task, "Use the new style").id;
    assert_eq!(w.state(task), "paused");

    w.ledger
        .record_finished(w.project, task, "Done", (0, 0))
        .expect("finished");
    assert_ne!(
        w.message(told).state,
        "cancelled",
        "the tell is the chief's"
    );
}

#[test]
fn a_question_open_at_a_harness_door_is_shut_out_of_waiting_by_the_finish() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let question = w.ask_with_options("zeus", task).id;
    let zeus = w.id("zeus");
    assert_eq!(w.state(task), "waiting");

    w.ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    assert_eq!(
        w.ledger.claim_answer(question, zeus).expect("a poll"),
        Claim::Closed,
        "the door is told at once, not when its poll gives up"
    );
}

#[test]
fn answering_or_finishing_withdraws_an_unhanded_reminder_and_a_returned_handed_one() {
    use cf_ledger::{HandOver, NewNote};
    for finish in [false, true] {
        for handed in [false, true] {
            let mut w = world();
            let (task, question) = asked(&mut w);
            w.deliver(question);
            let reminder = w
                .ledger
                .remind_question(
                    w.project,
                    question,
                    &cf_ledger::testing::expected(&w.ledger, w.project, question, None),
                    &NewNote {
                        from: None,
                        to: "chief".into(),
                        task: Some(task),
                        body: "A reminder".into(),
                    },
                )
                .unwrap()
                .unwrap();
            w.begin(reminder.id);
            if handed {
                assert_eq!(
                    w.ledger.admit(reminder.id, &[]).unwrap(),
                    HandOver::Admitted
                );
            }
            if finish {
                w.ledger
                    .record_finished(w.project, task, "Done", (0, 0))
                    .unwrap();
            } else {
                w.answer(question, "JSON");
            }
            assert_eq!(
                w.message(reminder.id).state,
                if handed { "delivering" } else { "cancelled" },
                "finish={finish}, handed={handed}"
            );
            if handed {
                w.ledger
                    .retry_delivery(reminder.id, "the paste was refused", false)
                    .unwrap();
                assert_eq!(
                    w.message(reminder.id).state,
                    "cancelled",
                    "a returned reminder must not go again"
                );
            } else {
                assert_eq!(
                    w.ledger.admit(reminder.id, &[]).unwrap(),
                    HandOver::Withdrawn
                );
            }
        }
    }
}

#[test]
fn a_pending_question_reminder_cannot_stack_even_after_the_ledger_is_reopened() {
    use cf_ledger::NewNote;
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.deliver(question);
    let note = NewNote {
        from: None,
        to: "chief".into(),
        task: Some(task),
        body: "A reminder".into(),
    };
    let first = w
        .ledger
        .remind_question(
            w.project,
            question,
            &cf_ledger::testing::expected(&w.ledger, w.project, question, None),
            &note,
        )
        .unwrap()
        .unwrap();
    assert!(w
        .ledger
        .remind_question(
            w.project,
            question,
            &cf_ledger::testing::expected(&w.ledger, w.project, question, None),
            &note
        )
        .unwrap()
        .is_none());
    w.edit(|_| {});
    let open = w.ledger.waiting_questions(w.project).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].reminder.as_ref().unwrap().id, first.id);
    assert!(
        w.ledger
            .remind_question(
                w.project,
                question,
                &cf_ledger::testing::expected(&w.ledger, w.project, question, Some(first.id)),
                &note
            )
            .unwrap()
            .is_none(),
        "a still queued reminder cannot be followed by another"
    );
}

#[test]
fn migration_keeps_an_old_ledgers_delivered_question_and_its_receipt_time() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.deliver(question);
    let before = w.message(question);
    let receipt = before
        .delivered_at
        .clone()
        .expect("the question was received");
    w.edit(|db| {
        cf_ledger::testing::undo_migration_0051(db).expect("0051 undone");
        cf_ledger::testing::undo_migration_0050(db).expect("0050 undone");
        cf_ledger::testing::undo_migration_0049(db).expect("0049 undone");
        cf_ledger::testing::undo_migration_0048(db).expect("0048 undone");
        cf_ledger::testing::undo_migration_0047(db).unwrap();
        cf_ledger::testing::undo_migration_0046(db).expect("closed waits undone");
        cf_ledger::testing::undo_migration_0044(db).expect("holding bounds undone");
        cf_ledger::testing::undo_migration_0043(db).expect("question boundaries undone");
        cf_ledger::testing::undo_migration_0042(db).unwrap();
        db.execute_batch("PRAGMA user_version = 41").unwrap();
    });
    let after = w.message(question);
    assert_eq!(after.id, before.id);
    assert_eq!(after.state, before.state);
    assert_eq!(after.delivered_at, before.delivered_at);
    let open = w.ledger.waiting_questions(w.project).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, question);
    assert_eq!(open[0].task, Some(task));
    assert_eq!(open[0].received_at, receipt);
    assert!(open[0].reminder.is_none());
}

/// In a project with a gate: T-1 given to zeus and received, its question asked, and the
/// chief's answer held for the person's approval. The task, the question, the answer.
fn answer_held_at_the_gate(w: &mut World, tracked: bool) -> (i64, i64, i64) {
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.ledger.approve_message(brief, "human").expect("passed on");
    w.deliver(brief);
    let question = w.ask("zeus", task, "Which format?").id;
    if !tracked {
        // A question from before tracking: no binding of it.
        w.edit(|db| {
            db.execute(
                "DELETE FROM question_binding WHERE question_id = ?",
                [question],
            )
            .unwrap();
        });
    }
    let answer = w.answer(question, "JSON").id;
    assert_eq!(w.message(answer).state, "gated");
    (task, question, answer)
}

/// Finish takes the result while the answer waits at the gate: the answer is withdrawn then,
/// with the result's reason, and the person's later approval passes nothing on; the
/// question's reason stays the result's, and the window never reads the answer.
fn held_answer_is_withdrawn_by_the_result(tracked: bool) {
    let mut w = gated_world();
    let (task, question, answer) = answer_held_at_the_gate(&mut w, tracked);

    w.ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    let reason = Some("T-1 gave its result with it unanswered");
    assert_eq!(w.message(question).state, "cancelled");
    assert_eq!(w.message(question).reason.as_deref(), reason);
    assert_eq!(
        w.message(answer).state,
        "cancelled",
        "withdrawn at the finish"
    );
    assert_eq!(w.message(answer).reason.as_deref(), reason);

    let refused = w.ledger.approve_message(answer, "human").unwrap_err();
    assert_eq!(refused.code(), Some("invalid-transition"), "{refused}");
    assert_eq!(w.message(answer).state, "cancelled");
    assert_eq!(
        w.message(question).reason.as_deref(),
        reason,
        "never replaced"
    );
    assert_eq!(w.next("zeus"), None, "nothing reaches the window");
    let zeus = w.id("zeus");
    assert!(!w.ledger.may_read(w.project, zeus, answer).unwrap());
    assert!(w
        .ledger
        .readable_inbox(zeus, 100)
        .unwrap()
        .iter()
        .all(|m| m.id != answer));
    assert!(w.ledger.may_read(w.project, w.id("chief"), answer).unwrap());
    assert_eq!(answering(&mut w, question), Some("question-withdrawn"));
}

#[test]
fn an_answer_held_at_the_gate_is_withdrawn_when_finish_closes_its_tracked_question() {
    held_answer_is_withdrawn_by_the_result(true);
}

#[test]
fn an_answer_held_at_the_gate_is_withdrawn_when_finish_closes_its_question_from_before_tracking() {
    held_answer_is_withdrawn_by_the_result(false);
}

/// T-1 opened for the tier and given to zeus, its brief received, and a question of zeus's
/// asked and given to the chief, from before questions were tracked (no binding of it): the
/// task and the question.
fn asked_before_tracking(w: &mut World) -> (i64, i64) {
    let task = w.open("Parser").task.number;
    let given = w.assign(task, "zeus");
    let (brief, session) = (
        given.message.expect("a brief").id,
        given.task.assignee.expect("its session"),
    );
    w.deliver(brief);
    let question = w.ask(&session, task, "Which format?").id;
    w.deliver(question);
    w.edit(|db| {
        db.execute(
            "DELETE FROM question_binding WHERE question_id = ?",
            [question],
        )
        .unwrap();
    });
    (task, question)
}

/// The task taken back to the board and given to diana, whose brief is received.
fn moved_to_diana(w: &mut World, task: i64) {
    w.ledger
        .release_task(w.project, task, "zeus is busy")
        .expect("taken back");
    let brief = w.assign(task, "diana").message.expect("a brief").id;
    w.deliver(brief);
}

#[test]
fn a_move_closes_a_question_from_before_tracking_as_it_closes_a_tracked_one() {
    let mut w = world();
    let (task, question) = asked_before_tracking(&mut w);
    moved_to_diana(&mut w, task);

    assert_eq!(w.message(question).state, "cancelled");
    assert_eq!(
        w.message(question).reason.as_deref(),
        Some("the task moved to another window")
    );
    assert_eq!(answering(&mut w, question), Some("question-moved"));
    let open = w.ledger.chief_open_work(w.project).expect("the open work");
    assert!(open.questions.iter().all(|asked| asked.id != question));
}

#[test]
fn a_cross_task_question_from_before_tracking_stays_with_its_topics_move() {
    // zeus asked about diana's task, whose window it never was: that question is not the
    // task's own, and a move of the task leaves it as it was.
    let mut w = world();
    let (held, _) = asked_before_tracking(&mut w);
    let topic = w.open("Other").task.number;
    let brief = w.assign(topic, "diana").message.expect("a brief").id;
    w.deliver(brief);
    let zeus = w
        .ledger
        .task(w.project, held)
        .unwrap()
        .expect("the task")
        .task
        .assignee
        .expect("its session");
    let cross = w.ask(&zeus, topic, "About yours").id;
    w.deliver(cross);
    w.edit(|db| {
        db.execute(
            "DELETE FROM question_binding WHERE question_id = ?",
            [cross],
        )
        .unwrap();
    });
    w.ledger
        .release_task(w.project, topic, "diana is busy")
        .expect("taken back");
    assert_ne!(w.message(cross).state, "cancelled");
}

#[test]
fn finish_closes_and_names_a_question_from_before_tracking_whoever_asked_it() {
    // A ledger whose move left the old member's question open (before this fix): Finish
    // closes and names it with the new member's own.
    let mut w = world();
    let (task, old) = asked_before_tracking(&mut w);
    moved_to_diana(&mut w, task);
    w.edit(|db| {
        db.execute(
            "UPDATE message SET state = 'delivered', reason = NULL, door_closed_at = NULL WHERE id = ?",
            [old],
        )
        .unwrap();
    });
    let diana = w
        .ledger
        .task(w.project, task)
        .unwrap()
        .expect("the task")
        .task
        .assignee
        .expect("its session");
    let own = w.ask(&diana, task, "Which grammar?").id;

    let finished = w
        .ledger
        .record_finished(w.project, task, "The words it ended on", (0, 0))
        .expect("finished");
    let result = finished.message.expect("the result").body;
    for question in [old, own] {
        assert_eq!(w.message(question).state, "cancelled", "m-{question}");
        assert!(
            result.contains(&format!("m-{question} was left unanswered and is closed")),
            "{result}"
        );
        assert_eq!(answering(&mut w, question), Some("question-withdrawn"));
    }
}

#[test]
fn a_resume_into_a_fresh_window_closes_a_question_from_before_tracking() {
    let mut w = world();
    let (task, question) = asked_before_tracking(&mut w);
    w.pause(task);
    assert_ne!(w.message(question).state, "cancelled");
    w.edit(|db| {
        db.execute(
            "UPDATE participant SET left_at = '2026-09-19T12:00:00.000Z'
              WHERE id = (SELECT assignee_id FROM task WHERE number = ?)",
            [task],
        )
        .unwrap();
    });
    w.resume(task, "Go on");
    assert_eq!(w.state(task), "open");
    assert_eq!(w.message(question).state, "cancelled");
    assert_eq!(
        w.message(question).reason.as_deref(),
        Some("the task moved to another window")
    );
}

#[test]
fn a_result_closes_and_names_an_earlier_windows_question_from_before_tracking() {
    // A ledger whose move left the old member's question open (before this fix): the new
    // window's own result closes and names it, and it is answered no more. The new window's
    // own open question is its own to leave open, as it always was.
    let mut w = world();
    let (task, old) = asked_before_tracking(&mut w);
    moved_to_diana(&mut w, task);
    w.edit(|db| {
        db.execute(
            "UPDATE message SET state = 'delivered', reason = NULL, door_closed_at = NULL WHERE id = ?",
            [old],
        )
        .unwrap();
    });
    let diana = w
        .ledger
        .task(w.project, task)
        .unwrap()
        .expect("the task")
        .task
        .assignee
        .expect("its session");
    let own = w.ask(&diana, task, "Which grammar?").id;

    let done = w
        .ledger
        .record_result(w.project, task, "Done")
        .expect("a result");
    let result = done.message.expect("the result").body;
    assert_eq!(w.message(old).state, "cancelled");
    assert!(
        result.contains(&format!("m-{old} was left unanswered and is closed")),
        "{result}"
    );
    assert_eq!(answering(&mut w, old), Some("question-withdrawn"));
    assert_ne!(w.message(own).state, "cancelled");
    assert!(!result.contains(&format!("m-{own}")), "{result}");
}

/// In a project with a gate: T-1 opened for the tier, given to a session of zeus, its brief
/// passed on and received, a question of the session's from before tracking, and the chief's
/// answer held at the gate. The task and the answer.
fn untracked_answer_held(w: &mut World) -> (i64, i64) {
    let task = w.open("Parser").task.number;
    let given = w.assign(task, "zeus");
    let (brief, session) = (
        given.message.expect("a brief").id,
        given.task.assignee.expect("its session"),
    );
    w.ledger.approve_message(brief, "human").expect("passed on");
    w.deliver(brief);
    let question = w.ask(&session, task, "Which format?").id;
    if w.message(question).state == "gated" {
        w.ledger
            .approve_message(question, "human")
            .expect("passed on");
    }
    w.deliver(question);
    w.edit(|db| {
        db.execute(
            "DELETE FROM question_binding WHERE question_id = ?",
            [question],
        )
        .unwrap();
    });
    let answer = w.answer(question, "JSON").id;
    assert_eq!(w.message(answer).state, "gated");
    (task, answer)
}

/// The chief's note of T-`task` that names what was withdrawn with it.
fn withdrawn_note(w: &World, task: i64) -> Option<cf_ledger::MessageView> {
    w.ledger
        .task(w.project, task)
        .unwrap()
        .expect("the task")
        .messages
        .into_iter()
        .find(|m| {
            m.kind == "note"
                && m.recipient == "chief"
                && m.body
                    .contains("Withdrawn with it, still waiting for the human")
        })
}

#[test]
fn a_take_back_names_the_held_answer_it_withdrew_with_a_question_from_before_tracking() {
    let mut w = gated_world();
    let (task, answer) = untracked_answer_held(&mut w);
    w.ledger
        .release_task(w.project, task, "zeus is busy")
        .expect("taken back");
    assert_eq!(w.message(answer).state, "cancelled");
    let note = withdrawn_note(&w, task).expect("the chief is told what went with it");
    assert!(note.body.contains(&format!("m-{answer}")), "{}", note.body);
    assert_eq!(note.state, "queued", "a decision for the chief: typed");
}

#[test]
fn a_resume_into_a_fresh_window_names_the_held_answer_it_withdrew() {
    let mut w = gated_world();
    let (task, answer) = untracked_answer_held(&mut w);
    w.pause(task);
    w.edit(|db| {
        db.execute(
            "UPDATE participant SET left_at = '2026-09-19T12:00:00.000Z'
              WHERE id = (SELECT assignee_id FROM task WHERE number = ?)",
            [task],
        )
        .unwrap();
    });
    w.resume(task, "Go on");
    assert_eq!(w.state(task), "open");
    assert_eq!(w.message(answer).state, "cancelled");
    let note = withdrawn_note(&w, task).expect("the chief is told what went with it");
    assert!(note.body.contains(&format!("m-{answer}")), "{}", note.body);
}
