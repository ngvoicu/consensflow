//! A project its leads coordinate, with no chief (leads step 23a; design section 2's table): what
//! went to "the chief" goes to the human, who decides from the page; a lead decides its own work;
//! what only a chief has (the wake-up, the meeting, the specs, a switch) is refused in words that
//! name it, before anything is written, and the cleanups that touch them stay callable.

use super::fixture::{leads_only_world, World};
use cf_ledger::{ChiefSwitch, NewQuestion, NewTask, NewWakeUp, QuestionTo, SpecsChange};
use serde_json::json;

fn code<T>(result: Result<T, cf_ledger::LedgerError>) -> (Option<&'static str>, String) {
    match result {
        Ok(_) => (None, String::new()),
        Err(refused) => (refused.code(), refused.to_string()),
    }
}

/// A task `from` gives the standard workers, at work in a session of zeus, its brief delivered:
/// the task and the session.
fn at_work(w: &mut World, from: &str) -> (i64, String) {
    let feature = w.feature_of(from);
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
    if let Some(brief) = moved.message {
        if brief.state == "gated" {
            w.ledger
                .approve_message(brief.id, "human")
                .expect("approved");
        }
        w.deliver(brief.id);
    }
    (task, session)
}

fn asks_its_giver(w: &mut World, from: &str, words: &str) -> cf_ledger::MessageView {
    w.ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some(from.into()),
                body: Some(words.into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("a question")
}

/// Every row of the tables a refused step would touch, as text: nothing may change.
fn snapshot(w: &World) -> String {
    let db = w.ledger.sqlite();
    let mut out = String::new();
    for table in ["project", "participant", "message", "event", "task"] {
        let mut statement = db
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .expect("rows");
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |row| {
                (0..columns)
                    .map(|i| row.get_ref(i).map(|v| format!("{v:?}")))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .expect("rows")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("rows");
        out.push_str(&format!("{table}: {rows:?}\n"));
    }
    out
}

#[test]
fn a_members_question_with_no_task_and_on_the_humans_task_is_the_humans_gate_on_or_off() {
    for gate in [false, true] {
        let mut w = leads_only_world(gate);
        let taskless = asks_its_giver(&mut w, "zeus", "Which grammar?");
        assert_eq!(taskless.recipient, "human", "gate={gate}");
        assert_eq!(
            taskless.state, "queued",
            "gate={gate}: no approval to the person"
        );

        let (task, session) = at_work(&mut w, "human");
        let bound = asks_its_giver(&mut w, &session, "Which parser?");
        assert_eq!(bound.recipient, "human", "gate={gate}");
        assert_eq!(bound.state, "queued", "gate={gate}");
        let human = w.id("human");
        let answer = w
            .ledger
            .answer(bound.id, human, Some(&json!("Use PEG")), None)
            .expect("the person answers");
        assert_eq!(
            answer.task_number,
            Some(task),
            "gate={gate}: bound to T-{task}"
        );

        let (_, lead_session) = at_work(&mut w, "lead-1");
        let to_lead = asks_its_giver(&mut w, &lead_session, "Which page?");
        assert_eq!(
            to_lead.recipient, "lead-1",
            "gate={gate}: a lead decides its own work"
        );
        assert_eq!(
            to_lead.state,
            if gate { "gated" } else { "queued" },
            "gate={gate}: between two agents the gate holds"
        );
    }
}

#[test]
fn a_coordinators_unnamed_question_and_an_urgent_or_named_one_still_refuse_the_human() {
    let mut w = leads_only_world(false);
    let (refused, _) = code(w.ledger.ask_to(
        w.project,
        &NewQuestion {
            from: Some("lead-1".into()),
            body: Some("Which?".into()),
            ..NewQuestion::default()
        },
        &QuestionTo::TaskGiver,
    ));
    assert_eq!(
        refused,
        Some("ask-in-your-terminal"),
        "a lead asks in its terminal"
    );
    let (refused, _) = code(w.ledger.ask_to(
        w.project,
        &NewQuestion {
            from: Some("zeus".into()),
            body: Some("Which?".into()),
            ..NewQuestion::default()
        },
        &QuestionTo::Named("human".into()),
    ));
    assert_eq!(
        refused,
        Some("ask-in-your-terminal"),
        "the human is never named"
    );
    let (task, session) = at_work(&mut w, "human");
    let (refused, _) = code(w.ledger.ask_to(
        w.project,
        &NewQuestion {
            from: Some(session),
            body: Some("Stop?".into()),
            task: Some(task),
            urgent: true,
            ..NewQuestion::default()
        },
        &QuestionTo::TaskGiver,
    ));
    assert_eq!(refused, Some("ask-in-your-terminal"), "nor asked urgently");
}

#[test]
fn the_humans_answer_goes_back_to_the_member_that_asked_ungated_by_its_reply() {
    for gate in [false, true] {
        let mut w = leads_only_world(gate);
        let (task, session) = at_work(&mut w, "human");
        let question = asks_its_giver(&mut w, &session, "Which parser?");
        let (human, lead) = (w.id("human"), w.id("lead-1"));
        let (refused, words) = code(
            w.ledger
                .answer(question.id, lead, Some(&json!("PEG")), None),
        );
        assert_eq!(refused, Some("not-your-question"), "gate={gate}: {words}");
        let answer = w
            .ledger
            .answer(question.id, human, Some(&json!("Use PEG")), None)
            .expect("the person answers");
        assert_eq!(
            (
                answer.recipient.as_str(),
                answer.reply_to,
                answer.task_number,
                answer.state.as_str()
            ),
            (session.as_str(), Some(question.id), Some(task), "queued"),
            "gate={gate}: to the asker, by the question's binding, never at the gate"
        );
        let waiting = w.ledger.waiting_questions(w.project).expect("the waits");
        assert!(
            waiting.iter().all(|wait| wait.id != question.id),
            "gate={gate}: no reminder for a question the person answered"
        );
    }
}

#[test]
fn no_reminder_waits_on_a_question_put_to_the_human() {
    let mut w = leads_only_world(false);
    let (_, session) = at_work(&mut w, "human");
    let question = asks_its_giver(&mut w, &session, "Which parser?");
    w.ledger
        .mark_read(question.id)
        .expect("the person read it on the page");
    let waiting = w.ledger.waiting_questions(w.project).expect("the waits");
    assert!(
        waiting.iter().all(|wait| wait.id != question.id),
        "a window reminder is a coordinator's: {waiting:?}"
    );
}

#[test]
fn a_lead_may_not_decide_the_humans_task_and_the_human_decides_it() {
    let mut w = leads_only_world(false);
    let (task, _) = at_work(&mut w, "human");
    w.ledger
        .record_result(w.project, task, "Done")
        .expect("its result");
    let (refused, words) = code(w.ledger.accept_task(w.project, task, "lead-1"));
    assert_eq!(
        (refused, words.as_str()),
        (
            Some("not-yours-to-decide"),
            &*format!("T-{task} was added by @human: only @human may accept it")
        )
    );
    w.ledger
        .accept_task(w.project, task, "human")
        .expect("the person accepts it");
}

#[test]
fn a_stranded_task_of_the_humans_tells_the_human() {
    let mut w = leads_only_world(false);
    let first = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: "human".into(),
                to: Some("zeus".into()),
                body: "First".into(),
                ..NewTask::default()
            },
        )
        .expect("a task")
        .task
        .number;
    let waiter = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: "human".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                needs: vec![u64::try_from(first).expect("a number")],
                body: "Second".into(),
                ..NewTask::default()
            },
        )
        .expect("a task")
        .task
        .number;
    // A removal is not refused for what waits: it cancels T-1, and tells T-2's decider.
    w.ledger
        .remove_member(w.project, "zeus")
        .expect("zeus leaves");
    let human = w.id("human");
    let told: Vec<_> = w
        .ledger
        .inbox(human, 100)
        .expect("the human's")
        .into_iter()
        .filter(|m| m.body.contains(&format!("T-{waiter} waits on cancelled")))
        .collect();
    assert_eq!(told.len(), 1, "the human decides it, and is told: {told:?}");
}

#[test]
fn a_fact_of_a_closed_window_on_the_humans_task_says_ask_the_person_here() {
    let mut w = leads_only_world(false);
    let (task, _) = at_work(&mut w, "human");
    let lead = w.id("lead-1");
    let (refused, words) = code(
        w.ledger
            .ask_fact(w.project, lead, task, "Done?", &|_, _| None),
    );
    assert_eq!(refused, Some("no-window"), "{words}");
    assert!(words.ends_with("or ask the person here"), "{words}");
    assert!(!words.contains("@human"), "{words}");
}

#[test]
fn the_wake_up_the_meeting_the_specs_and_a_switch_are_refused_before_anything_is_written() {
    let mut w = leads_only_world(false);
    let before = snapshot(&w);
    let on =
        NewWakeUp::from_json(&json!({ "on": true, "every": 30, "unit": "minutes" })).expect("on");
    let off =
        NewWakeUp::from_json(&json!({ "on": false, "every": 1, "unit": "hours" })).expect("off");
    for wake_up in [on, off] {
        assert_eq!(
            code(w.ledger.set_wake_up(w.project, &wake_up)),
            (Some("no-chief"), "project wake-ups need a chief".to_owned())
        );
    }
    assert_eq!(
        code(w.ledger.set_meeting(w.project, true)),
        (Some("no-chief"), "a meeting needs a chief".to_owned())
    );
    for specs in [json!({ "on": true }), json!({ "on": false }), json!({})] {
        assert_eq!(
            code(w.ledger.set_specs(
                w.project,
                &SpecsChange::from_json(&specs).expect("a change")
            )),
            (Some("no-chief"), "project specs need a chief".to_owned()),
            "{specs}"
        );
    }
    let switch = ChiefSwitch {
        harness: "codex".into(),
        model: "gpt-5".into(),
        effort: None,
        model_name: None,
        cut: false,
    };
    let project = w.project;
    assert_eq!(
        code(w.ledger.switch_chief(project, &switch)),
        (Some("no-chief"), format!("no chief in project {project}"))
    );
    assert_eq!(
        code(w.ledger.switch_chief(project + 99, &switch)).0,
        Some("unknown-project"),
        "an unknown project is named first"
    );
    assert_eq!(snapshot(&w), before, "nothing written by any refusal");
}

#[test]
fn a_closed_project_says_it_is_closed_before_it_says_it_has_no_chief() {
    let mut w = leads_only_world(false);
    w.ledger
        .set_project_state(w.project, "suspended")
        .expect("closed");
    assert_eq!(
        code(w.ledger.set_meeting(w.project, true)).0,
        Some("project-closed")
    );
    w.ledger
        .set_meeting(w.project, false)
        .expect("ending none is taken");
}

#[test]
fn a_stale_wake_up_is_read_off_queues_nothing_and_the_cleanups_still_run() {
    let mut w = leads_only_world(false);
    let project = w.project;
    w.edit(|db| {
        db.execute(
            "UPDATE project SET wake_up_on = 1, wake_up_every_ms = 60000, meeting_at = '2026-09-19T10:00:00.000Z' WHERE id = ?",
            [project],
        )
        .expect("a wake-up and a meeting an older write left on");
    });
    assert!(!w.ledger.wake_up(project).expect("read").on, "read as off");
    w.ledger
        .set_meeting(project, false)
        .expect("its meeting ends");
    for minutes in [1, 10, 120, 6000] {
        let due = 1_790_000_000_000 + minutes * 60_000;
        assert_eq!(
            w.ledger
                .queue_wake_up_if_due(project, due)
                .expect("no error")
                .map(|note| note.id),
            None,
            "no wake-up at {minutes} min"
        );
    }
    w.ledger
        .withdraw_wake_up(project, "the project was closed")
        .expect("Close withdraws nothing, and says nothing");
    w.ledger
        .suspend_for_restart()
        .expect("every meeting ends at a start");
}

#[test]
fn the_specs_are_off_for_a_project_with_no_chief_whatever_the_app_says() {
    let w = leads_only_world(false);
    let project = w.ledger.project(w.project).expect("read").expect("there");
    let app = cf_proto::specs::AppSpecs {
        on: true,
        ..cf_proto::specs::AppSpecs::default()
    };
    assert_eq!(project.specs_setting(&app), None);
}

/// The person's answer that did not reach its window comes back to them with the way on the
/// board gives, never a command: a paused task's resume or cancel, a running task's finish or
/// cancel.
#[test]
fn the_persons_returned_answer_names_the_boards_way_on() {
    for paused in [true, false] {
        let mut w = leads_only_world(false);
        let (task, session) = at_work(&mut w, "human");
        let question = asks_its_giver(&mut w, &session, "Which dialect?").id;
        let human = w.id("human");
        w.ledger.mark_read(question).expect("the person reads it");
        let answer = w
            .ledger
            .answer(question, human, Some(&json!("Use ANSI")), None)
            .expect("the person answers")
            .id;
        if paused {
            w.ledger
                .pause_task(w.project, task, Some("human"), None)
                .expect("paused");
        }
        w.ledger.begin_question_engine();
        w.ledger.close_questions_of_ended_engine().expect("closed");
        assert_eq!(w.message(answer).state, "cancelled", "paused={paused}");
        let notes: Vec<String> = w
            .ledger
            .inbox(human, 100)
            .expect("the person's")
            .into_iter()
            .filter(|m| m.kind == "note" && m.body.contains(&format!("m-{answer}")))
            .map(|m| m.body)
            .collect();
        assert_eq!(notes.len(), 1, "paused={paused}: {notes:?}");
        let way = if paused {
            format!("T-{task} is paused on the board: resume or cancel it there.")
        } else {
            format!("T-{task} is still running on the board: you can finish or cancel it there.")
        };
        assert!(notes[0].contains(&way), "paused={paused}: {}", notes[0]);
        assert!(!notes[0].contains("cf "), "paused={paused}: {}", notes[0]);
    }
}

/// Review T-2615, 1: a member's question to the person that a Close ends is told to the person,
/// its decider, in the board's words; nothing reminds the person of it in a window; and the
/// person's late answer is refused in the board's words, never a `cf` command.
#[test]
fn a_question_to_the_person_closed_by_a_close_is_told_to_them_in_the_boards_words() {
    let mut w = leads_only_world(false);
    let (task, session) = at_work(&mut w, "human");
    let question = asks_its_giver(&mut w, &session, "Which dialect?").id;
    let human = w.id("human");
    w.ledger.mark_read(question).expect("the person reads it");
    // The person's Close, and the Resume after it.
    w.ledger
        .set_project_state(w.project, "suspended")
        .expect("closed");
    let window = w.id(&session);
    w.ledger
        .close_question_window(window, None)
        .expect("its window closes");
    w.ledger
        .set_project_state(w.project, "open")
        .expect("resumed");
    let told: Vec<String> = w
        .ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .filter(|m| {
            m.kind == "note"
                && m.body
                    .contains(&format!("question m-{question} on T-{task} closed"))
        })
        .map(|m| m.body)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&format!(
            "T-{task} is still running on the board: you can finish or cancel it there."
        )),
        "{}",
        told[0]
    );
    assert!(!told[0].contains("cf "), "{}", told[0]);
    for lead in ["lead-1", "lead-2"] {
        let id = w.id(lead);
        assert!(
            w.ledger
                .inbox(id, 100)
                .expect("a lead's")
                .iter()
                .all(|m| !m.body.contains(&format!("m-{question}"))),
            "{lead} hears nothing of it"
        );
    }
    assert!(
        w.ledger
            .waiting_questions(w.project)
            .expect("the waits")
            .iter()
            .all(|wait| wait.id != question),
        "no window reminder for the person"
    );
    let (refused, words) = code(w.ledger.answer(question, human, Some(&json!("ANSI")), None));
    assert_eq!(refused, Some("question-moved"), "{words}");
    assert!(!words.contains("cf "), "{words}");
    assert!(words.contains("on the board"), "{words}");
}
