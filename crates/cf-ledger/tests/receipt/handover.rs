//! A removal is a handover (leads step 10a, design `leads-removal-handover`): a removed
//! coordinator's questions go to the coordinators the person named, through `handover` and
//! `inherited`, and the rows a window may have read stay as they were. The removal is the
//! fixture's (`testing::retire_for_tests`): 10a has no public one. Each test is red on main for
//! the reason its comment gives.

use cf_ledger::testing::retire_for_tests;
use cf_ledger::{NewLead, NewQuestion, NewTask, QuestionTo, Read};
use serde_json::json;

use super::fixture::{gated_world, leads_only_world, world, World};

fn a_lead(w: &mut World) -> String {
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

/// A feature `lead` owns, by its number.
fn feature_of(w: &mut World, lead: &str, brief: &str) -> i64 {
    w.ledger
        .open_feature(
            w.project,
            &cf_ledger::NewFeature {
                owner: lead.into(),
                requester: lead.into(),
                brief: brief.into(),
                ..cf_ledger::NewFeature::default()
            },
        )
        .expect("its feature")
        .number
}

/// The id of `handle`, in the project or gone from it.
fn id(w: &World, handle: &str) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![w.project, handle],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| panic!("no @{handle}"))
}

fn task_id(w: &World, number: i64) -> i64 {
    w.ledger
        .task(w.project, number)
        .expect("the task")
        .expect("it is there")
        .task
        .id
}

/// A task `from` gave under `feature`, at work in a session of `member`, its brief delivered.
fn at_work(w: &mut World, from: &str, feature: Option<i64>, member: &str) -> (i64, String) {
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
    let moved = w.assign(task, member);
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

/// The member's own question to whoever gave its task, as the engine puts last words that ask.
fn asks(w: &mut World, session: &str, task: i64, words: &str) -> cf_ledger::MessageView {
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

/// `left` retires: `features` (feature number, inheritor's handle) and `rest`. Each inheritor's
/// handle and its summary's id.
fn retire(w: &mut World, left: &str, features: &[(i64, &str)], rest: &str) -> Vec<(i64, i64)> {
    let features: Vec<(i64, i64)> = features
        .iter()
        .map(|(number, heir)| (task_id(w, *number), id(w, heir)))
        .collect();
    let (project, left, rest) = (w.project, id(w, left), id(w, rest));
    retire_for_tests(&mut w.ledger, project, left, &features, rest).expect("retired")
}

fn summary_to(notes: &[(i64, i64)], heir: i64) -> i64 {
    notes
        .iter()
        .find(|(to, _)| *to == heir)
        .map(|(_, note)| *note)
        .expect("a summary for the inheritor")
}

/// The message's row as SQLite holds it, every column.
fn row(w: &World, id: i64) -> String {
    w.ledger
        .sqlite()
        .query_row("SELECT * FROM message WHERE id = ?", [id], |row| {
            let count = row.as_ref().column_count();
            Ok((0..count)
                .map(|at| format!("{:?}", row.get_ref(at).expect("a column")))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .expect("the row")
}

fn answer_by(
    w: &mut World,
    question: i64,
    who: &str,
    words: &str,
) -> Result<cf_ledger::MessageView, cf_ledger::LedgerError> {
    let by = id(w, who);
    w.ledger.answer(question, by, Some(&json!(words)), None)
}

fn events(w: &World, kind: &str, message: i64) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = ?1 AND json_extract(data, '$.message') = ?2",
            rusqlite::params![kind, message],
            |row| row.get(0),
        )
        .expect("a count")
}

fn wait_of(w: &World, question: i64) -> Option<cf_ledger::QuestionWait> {
    w.ledger
        .waiting_questions(w.project)
        .expect("the waits")
        .into_iter()
        .find(|wait| wait.id == question)
}

/// Q1: a lead's two features go to two inheritors. Each reads and answers the read question of
/// its own feature, by id; the other is refused; the one who left is told it was removed; the
/// question's row is byte-equal before and after. Red on main: `not-your-question`.
#[test]
fn a_split_handover_gives_each_inheritor_its_own_features_read_question_and_keeps_its_row() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let g = feature_of(&mut w, &a, "The docs");
    let (on_f, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let (on_g, diana) = at_work(&mut w, &a, Some(g), "diana");
    let first = asks(&mut w, &zeus, on_f, "Which grammar?").id;
    let second = asks(&mut w, &diana, on_g, "Which theme?").id;
    w.deliver(first);
    w.deliver(second);
    let before = (row(&w, first), row(&w, second));
    retire(&mut w, &a, &[(f, &b), (g, "chief")], "chief");
    assert_eq!(
        (row(&w, first), row(&w, second)),
        before,
        "no row rewritten"
    );
    let project = w.project;
    let (bid, chief) = (id(&w, &b), id(&w, "chief"));
    assert!(w.ledger.may_read(project, bid, first).unwrap());
    assert!(!w.ledger.may_read(project, chief, first).unwrap());
    assert!(w.ledger.may_read(project, chief, second).unwrap());
    assert!(!w.ledger.may_read(project, bid, second).unwrap());
    let refused = answer_by(&mut w, first, "chief", "No").unwrap_err();
    assert_eq!(refused.code(), Some("not-your-question"));
    assert_eq!(
        refused.to_string(),
        format!("the question was put to {b}, not chief")
    );
    let refused = answer_by(&mut w, first, &a, "No").unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string()),
        (Some("lead-removed"), format!("@{a} was removed"))
    );
    let answer = answer_by(&mut w, first, &b, "PEG").expect("its inheritor answers");
    assert_eq!(answer.recipient, zeus);
    assert_eq!(answer.reply_to, Some(first));
    assert!(answer_by(&mut w, second, &b, "Dark").is_err());
    let answer = answer_by(&mut w, second, "chief", "Dark").expect("the rest's inheritor");
    assert_eq!(answer.recipient, diana);
}

/// Q2: a question no window had is put to the inheritor in place, once: queued stays queued,
/// gated stays gated, one `message.readdressed`. Red on main: nothing moves it.
#[test]
fn an_unseen_question_is_addressed_to_its_inheritor_in_place_and_keeps_its_gate() {
    for gate in [false, true] {
        let mut w = if gate { gated_world() } else { world() };
        let a = a_lead(&mut w);
        let b = a_lead(&mut w);
        let f = feature_of(&mut w, &a, "The site");
        let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
        let question = asks(&mut w, &zeus, task, "Which grammar?");
        let state = question.state.clone();
        assert_eq!(state, if gate { "gated" } else { "queued" });
        retire(&mut w, &a, &[(f, &b)], "chief");
        let now = w.message(question.id);
        assert_eq!(
            (now.recipient.as_str(), now.state.as_str()),
            (b.as_str(), state.as_str())
        );
        assert_eq!(
            events(&w, "message.readdressed", question.id),
            1,
            "gate={gate}"
        );
        let answer = answer_by(&mut w, question.id, &b, "PEG").expect("its new recipient");
        assert_eq!(answer.recipient, zeus);
    }
}

/// Q3: a removed chief's answer that cannot reach its window, with no chief and no handover row
/// (a departure from before step 10): the person is told, in the board's wording. Red on main:
/// `chief-gone`.
#[test]
fn a_removed_chiefs_returned_answer_with_no_chief_goes_to_the_person_in_the_boards_words() {
    let mut w = world();
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "Which dialect?").id;
    w.deliver(question);
    let answer = answer_by(&mut w, question, "chief", "ANSI").unwrap().id;
    let chief = id(&w, "chief");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07T00:00:00.000Z' WHERE id = ?",
            [chief],
        )
        .unwrap();
    w.ledger.begin_question_engine();
    w.ledger
        .close_questions_of_ended_engine()
        .expect("its answer is returned");
    assert_eq!(w.message(answer).state, "cancelled");
    let human = id(&w, "human");
    let notes: Vec<String> = w
        .ledger
        .inbox(human, 100)
        .unwrap()
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(&format!("m-{answer}")))
        .map(|m| m.body)
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains(&format!(
            "T-{task} is still running on the board: you can finish or cancel it there."
        )),
        "{}",
        notes[0]
    );
    assert!(!notes[0].contains("cf "), "{}", notes[0]);
}

/// The answer of `a`, at the gate, on a delivered question of `a`'s feature `f`.
fn held_answer(w: &mut World, a: &str) -> (i64, i64, i64, String, i64) {
    let f = feature_of(w, a, "The site");
    let (task, zeus) = at_work(w, a, Some(f), "zeus");
    let question = asks(w, &zeus, task, "Which grammar?").id;
    w.ledger.approve_message(question, "human").unwrap();
    w.deliver(question);
    let answer = answer_by(w, question, a, "PEG").unwrap();
    assert_eq!(answer.state, "gated");
    (f, task, question, zeus, answer.id)
}

/// G1: the one who left answered, its answer at the gate, and the person declines it: the
/// decline is written, the question is the inheritor's and open, and the inheritor is told.
/// Red on main: the decline's note is sent to the removed lead's handle, which refuses it.
#[test]
fn a_declined_answer_of_one_who_left_reopens_its_question_for_the_inheritor_who_is_told() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (f, _task, question, zeus, answer) = held_answer(&mut w, &a);
    retire(&mut w, &a, &[(f, &b)], "chief");
    assert!(
        answer_by(&mut w, question, &b, "Again").is_err(),
        "a standing answer takes no second"
    );
    w.ledger
        .decline_message(answer, "human")
        .expect("the decline is written");
    let bid = id(&w, &b);
    let told: Vec<String> = w
        .ledger
        .inbox(bid, 100)
        .unwrap()
        .into_iter()
        .filter(|m| m.body.contains("declined"))
        .map(|m| m.body)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&format!("m-{question}")), "{}", told[0]);
    let again = answer_by(&mut w, question, &b, "LL(1)").expect("the inheritor answers");
    assert_eq!(again.recipient, zeus);
    assert_eq!(
        again.state, "gated",
        "a new agent answer goes through the gate"
    );
}

/// G2: the same, on a question its window's end closed with the answer still at the gate: the
/// decline's note is the closed question's wait's note. Red on main: no note is linked.
#[test]
fn a_declined_answer_on_a_closed_question_links_its_notice_to_the_wait() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (f, _task, question, _zeus, answer) = held_answer(&mut w, &a);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    retire(&mut w, &a, &[(f, &b)], "chief");
    w.ledger.decline_message(answer, "human").unwrap();
    let (note, to): (Option<i64>, Option<i64>) = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT w.note_id, n.recipient_id FROM question_wait w
             LEFT JOIN message n ON n.id = w.note_id WHERE w.question_id = ?",
            [question],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(note.is_some(), "the decline is the wait's note");
    assert_eq!(to, Some(id(&w, &b)));
}

/// G3: B answers as inheritor, B retires to D, B's answer is approved and cannot reach its
/// window: it returns to D. Red on main: the author check takes only `q.recipient_id`.
#[test]
fn an_inheritors_approved_answer_that_cannot_reach_its_window_returns_to_its_inheritor() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let d = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.ledger.approve_message(question, "human").unwrap();
    w.deliver(question);
    retire(&mut w, &a, &[(f, &b)], "chief");
    let answer = answer_by(&mut w, question, &b, "PEG").unwrap().id;
    retire(&mut w, &b, &[], &d);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    w.ledger
        .approve_message(answer, "human")
        .expect("approved, its words returned");
    assert_eq!(w.message(answer).state, "cancelled");
    let did = id(&w, &d);
    let returned: Vec<String> = w
        .ledger
        .inbox(did, 100)
        .unwrap()
        .into_iter()
        .filter(|m| m.body.contains(&format!("Your answer m-{answer}")))
        .map(|m| m.body)
        .collect();
    assert_eq!(returned.len(), 1, "{returned:?}");
}

/// G4: a held brief's decline told to a requester that did not write it (an inheritor, as 10b
/// will move the task to it) names the task by number only. Red on main: its title is in it.
#[test]
fn a_held_briefs_decline_to_a_requester_that_did_not_write_it_carries_no_title() {
    let mut w = gated_world();
    let owner = a_lead(&mut w);
    let heir = a_lead(&mut w);
    let feature = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: "chief".into(),
                to: Some(owner.clone()),
                handed: true,
                body: "CANARY-TITLE\n\nCANARY-WORDS".into(),
                ..NewTask::default()
            },
        )
        .expect("a handed feature")
        .task;
    let feature_id = task_id(&w, feature.number);
    let brief: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT id FROM message WHERE task_id = ? AND kind = 'task' AND state = 'gated'",
            [feature_id],
            |row| row.get(0),
        )
        .expect("its brief at the gate");
    // As 10b moves a removed chief's task: its requester the inheritor, its author kept.
    let (chief, to) = (id(&w, "chief"), id(&w, &heir));
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET requester_id = ?1, added_by_id = ?2 WHERE id = ?3",
            [to, chief, feature_id],
        )
        .unwrap();
    w.ledger.decline_message(brief, "human").unwrap();
    let told: Vec<String> = w
        .ledger
        .inbox(to, 100)
        .unwrap()
        .into_iter()
        .filter(|m| m.body.contains("declined"))
        .map(|m| m.body)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// W1: an inherited open question waits on its inheritor from when the inheritor had its
/// summary, never from the one who left; the one who left's queued reminder is cancelled. Also
/// when the summary is read whole in the inbox while its paste is on its way. Red on main: the
/// question's clock is its old recipient's receipt.
#[test]
fn an_inherited_question_waits_from_its_inheritors_summary_and_the_old_reminder_goes() {
    for early in [false, true] {
        let mut w = world();
        let a = a_lead(&mut w);
        let b = a_lead(&mut w);
        let f = feature_of(&mut w, &a, "The site");
        let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
        let question = asks(&mut w, &zeus, task, "Which grammar?").id;
        w.deliver(question);
        let old = wait_of(&w, question).expect("it waits on the lead");
        let reminder = w
            .ledger
            .remind_question(
                w.project,
                question,
                &old.expected(),
                &cf_ledger::NewNote {
                    from: None,
                    to: a.clone(),
                    task: Some(task),
                    body: "Answer it".into(),
                },
            )
            .unwrap()
            .expect("the lead's reminder");
        let notes = retire(&mut w, &a, &[(f, &b)], "chief");
        let summary = summary_to(&notes, id(&w, &b));
        let gone = w.message(reminder.id);
        assert_eq!(
            (gone.state.as_str(), gone.reason.as_deref()),
            ("cancelled", Some(format!("@{a} was removed").as_str()))
        );
        assert!(
            wait_of(&w, question).is_none(),
            "no reminder before the inheritor had its summary"
        );
        let at = if early {
            w.begin(summary);
            let bid = id(&w, &b);
            w.ledger
                .receive_read(
                    bid,
                    &[summary],
                    Read::Inbox,
                    &cf_proto::cf_word::CfWord::bare(),
                )
                .unwrap();
            let read: String = w
                .ledger
                .sqlite()
                .query_row(
                    "SELECT first_read_at FROM handover WHERE note_id = ?",
                    [summary],
                    |row| row.get(0),
                )
                .expect("its first read");
            w.confirm(summary);
            read
        } else {
            w.deliver(summary);
            w.message(summary).delivered_at.expect("delivered")
        };
        let wait = wait_of(&w, question).expect("it waits on the inheritor");
        assert_eq!(wait.recipient, b, "early={early}");
        assert_eq!(wait.received_at, at, "early={early}");
        assert!(wait.reminder.is_none(), "its first reminder is a first one");
    }
}

/// W2: an inherited closed wait counts from the inheritor's summary, not the old note's
/// receipt; a message of the inheritor's from before the handover ends nothing; one after it
/// does. Red on main: the wait goes with its asked one's `left_at`, and a message of any time
/// ends it.
#[test]
fn an_inherited_closed_wait_counts_from_the_summary_and_ends_by_the_inheritors_own_act() {
    let mut w = world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT note_id FROM question_wait WHERE question_id = ?",
            [question],
            |row| row.get(0),
        )
        .unwrap();
    w.deliver(close);
    assert!(wait_of(&w, question).is_some(), "the lead's wait");
    // The chief's word to the member from before the handover, as a write of its own.
    let (chief, zid, tid) = (id(&w, "chief"), id(&w, &zeus), task_id(&w, task));
    w.ledger
        .sqlite()
        .execute(
            "INSERT INTO message (project_id, recipient_id, sender_id, kind, task_id, body, state,
                                  created_at, delivered_at)
             VALUES (?1, ?2, ?3, 'note', ?4, 'Earlier', 'delivered', '2026-12-07T00:00:00.000Z',
                     '2026-12-07T00:00:00.000Z')",
            [w.project, zid, chief, tid],
        )
        .unwrap();
    let notes = retire(&mut w, &a, &[(f, "chief")], "chief");
    let summary = summary_to(&notes, chief);
    assert!(
        wait_of(&w, question).is_none(),
        "no clock of the one who left"
    );
    w.deliver(summary);
    let wait = wait_of(&w, question).expect("the inheritor's wait");
    assert_eq!(wait.recipient, "chief");
    assert_eq!(Some(wait.received_at), w.message(summary).delivered_at);
    w.note("chief", &zeus, task, "Go on with LL(1)");
    assert!(wait_of(&w, question).is_none(), "its own act ends it");
}

/// W3: a reminder written for the wait as it was read before the removal sends nothing after
/// it, though its cursor still matches. Red on main: only the cursor is compared.
#[test]
fn a_reminder_read_before_the_removal_sends_nothing_after_it() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    let stale = wait_of(&w, question).expect("it waits").expected();
    let notes = retire(&mut w, &a, &[(f, &b)], "chief");
    let summary = summary_to(&notes, id(&w, &b));
    w.deliver(summary);
    let note = cf_ledger::NewNote {
        from: None,
        to: b.clone(),
        task: Some(task),
        body: "Answer it".into(),
    };
    assert!(w
        .ledger
        .remind_question(w.project, question, &stale, &note)
        .unwrap()
        .is_none());
    let fresh = wait_of(&w, question).expect("it waits").expected();
    let sent = w
        .ledger
        .remind_question(w.project, question, &fresh, &note)
        .unwrap()
        .expect("the inheritor's reminder");
    assert_eq!(sent.recipient, b);
}

/// P1: a lead paused its own worker with words and was removed: the worker's answer is accepted
/// and goes to the inheritor. Red on main: the asker is checked to be in the project.
#[test]
fn a_removed_leads_pause_with_words_is_answered_to_its_inheritor() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let pause = w
        .ledger
        .ask(
            w.project,
            &NewQuestion {
                from: Some(a.clone()),
                to: zeus.clone(),
                body: Some("Stop: the grammar changed".into()),
                task: Some(task),
                urgent: true,
                ..NewQuestion::default()
            },
        )
        .expect("a pause with words");
    w.deliver(pause.id);
    retire(&mut w, &a, &[(f, &b)], "chief");
    let answer = answer_by(&mut w, pause.id, &zeus, "Stopped at the lexer").expect("accepted");
    assert_eq!(answer.recipient, b);
    assert_eq!(w.state(task), "paused");
    assert_eq!(
        w.ledger.answer_to_current_pause(answer.id).unwrap(),
        Some(task),
        "the answer is to the pause the task is still in"
    );
    let to: String = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT json_extract(data, '$.to') FROM event WHERE kind = 'message.sent'
               AND json_extract(data, '$.message') = ?",
            [answer.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(to, b);
}

/// C1: B retires before it had A's summary: that summary is cancelled in B's words, the
/// question's second hop is written, and D's clock starts at D's own summary. Red on main: no
/// path.
#[test]
fn an_inheritor_removed_before_its_summary_passes_the_question_on_with_a_clock_of_its_own() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let d = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    let first = retire(&mut w, &a, &[(f, &b)], "chief");
    let to_b = summary_to(&first, id(&w, &b));
    let second = retire(&mut w, &b, &[], &d);
    let gone = w.message(to_b);
    assert_eq!(
        (gone.state.as_str(), gone.reason.as_deref()),
        ("cancelled", Some(format!("@{b} was removed").as_str()))
    );
    let hops: Vec<(i64, i64, i64)> = w
        .ledger
        .sqlite()
        .prepare("SELECT hop, left_id, to_id FROM inherited WHERE question_id = ? ORDER BY hop")
        .unwrap()
        .query_map([question], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        hops,
        vec![(1, id(&w, &a), id(&w, &b)), (2, id(&w, &b), id(&w, &d))]
    );
    assert!(wait_of(&w, question).is_none());
    let to_d = summary_to(&second, id(&w, &d));
    w.deliver(to_d);
    let wait = wait_of(&w, question).expect("D's wait");
    assert_eq!(wait.recipient, d);
    assert_eq!(Some(wait.received_at), w.message(to_d).delivered_at);
    let answer = answer_by(&mut w, question, &d, "PEG").expect("D answers");
    assert_eq!(answer.recipient, zeus);
}

/// H2: a chief retires and a chief is added: two ids; `@chief` names the new one, which reads
/// and inherits nothing of the old one's. The old one's words say `@chief was removed`. Red on
/// main: `member-exists` refuses the new chief.
#[test]
fn a_chief_added_after_a_retired_one_is_another_participant_with_none_of_its_mail() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "Which dialect?").id;
    w.deliver(question);
    let old = id(&w, "chief");
    retire(&mut w, "chief", &[], &lead);
    let retired: String = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT handle FROM participant WHERE id = ?",
            [old],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retired, "chief-1");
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
    assert_eq!(added.handle, "chief");
    assert_eq!(id(&w, "chief"), added.id);
    assert!(!w.ledger.may_read(w.project, added.id, question).unwrap());
    assert!(w
        .ledger
        .inbox(added.id, 100)
        .unwrap()
        .iter()
        .all(|m| m.id != question));
    let work = w.ledger.chief_open_work(w.project).unwrap();
    assert!(work.questions.iter().all(|m| m.id != question));
    let refused = answer_by(&mut w, question, "chief", "ANSI").unwrap_err();
    assert_eq!(refused.code(), Some("not-your-question"));
    answer_by(&mut w, question, &lead, "ANSI").expect("its inheritor answers");
    let words = w
        .ledger
        .answer(question, old, Some(&json!("Late")), None)
        .unwrap_err();
    assert_eq!(words.to_string(), "@chief was removed");
}

/// A closed question's notice the ledger writes to the person is never held at the gate for the
/// person, though the question was: a member's question at the gate to a lead that left, in a
/// project with no chief. Red on main: the notice is queued `must_gate` from the member.
#[test]
fn a_closed_questions_notice_to_the_person_is_never_held_for_the_person() {
    let mut w = leads_only_world(true);
    let feature = w.feature_of("lead-1");
    let (task, zeus) = at_work(&mut w, "lead-1", feature, "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?");
    assert_eq!(question.state, "gated");
    let lead = id(&w, "lead-1");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07T00:00:00.000Z' WHERE id = ?",
            [lead],
        )
        .unwrap();
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let notices: Vec<(String, Option<i64>)> = w
        .ledger
        .sqlite()
        .prepare(
            "SELECT n.state, n.sender_id FROM message n JOIN participant p ON p.id = n.recipient_id
              WHERE p.role = 'human' AND n.kind = 'note' AND n.body LIKE ?",
        )
        .unwrap()
        .query_map([format!("%m-{}%", question.id)], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(notices, vec![("queued".to_owned(), None)]);
}
