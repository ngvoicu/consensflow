//! A removal is a handover (leads step 10a, design `leads-removal-handover`): a removed
//! coordinator's questions go to the coordinators the person named, through `handover` and
//! `inherited`, and the rows a window may have read stay as they were. The removal is the
//! fixture's (`testing::retire_for_tests`): 10a has no public one. Each test is red on main for
//! the reason its comment gives.

use cf_ledger::testing::retire_for_tests;
use cf_ledger::{NewLead, NewQuestion, NewTask, QuestionTo, Read};
use serde_json::json;

use super::fixture::{gated_world, leads_only_world, world, World};

pub(super) fn a_lead(w: &mut World) -> String {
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
pub(super) fn feature_of(w: &mut World, lead: &str, brief: &str) -> i64 {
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
pub(super) fn id(w: &World, handle: &str) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![w.project, handle],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| panic!("no @{handle}"))
}

pub(super) fn task_id(w: &World, number: i64) -> i64 {
    w.ledger
        .task(w.project, number)
        .expect("the task")
        .expect("it is there")
        .task
        .id
}

/// A task `from` gave under `feature`, at work in a session of `member`, its brief delivered.
pub(super) fn at_work(
    w: &mut World,
    from: &str,
    feature: Option<i64>,
    member: &str,
) -> (i64, String) {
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
pub(super) fn asks(w: &mut World, session: &str, task: i64, words: &str) -> cf_ledger::MessageView {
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
pub(super) fn row(w: &World, id: i64) -> String {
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

pub(super) fn answer_by(
    w: &mut World,
    question: i64,
    who: &str,
    words: &str,
) -> Result<cf_ledger::MessageView, cf_ledger::LedgerError> {
    let by = id(w, who);
    w.ledger.answer(question, by, Some(&json!(words)), None)
}

pub(super) fn events(w: &World, kind: &str, message: i64) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = ?1 AND json_extract(data, '$.message') = ?2",
            rusqlite::params![kind, message],
            |row| row.get(0),
        )
        .expect("a count")
}

pub(super) fn wait_of(w: &World, question: i64) -> Option<cf_ledger::QuestionWait> {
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

/// The bodies in `to`'s inbox that hold `word`.
fn inbox_with(w: &World, to: i64, word: &str) -> Vec<String> {
    w.ledger
        .inbox(to, 200)
        .unwrap()
        .into_iter()
        .filter(|m| m.body.contains(word))
        .map(|m| m.body)
        .collect()
}

/// The close notice of `question`'s wait.
pub(super) fn close_notice(w: &World, question: i64) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT note_id FROM question_wait WHERE question_id = ?",
            [question],
            |row| row.get(0),
        )
        .expect("its close notice")
}

/// R1 (review blocker 1): an ordinary worker task's brief held at the gate is declined after
/// its requester left: its inheritor, who did not write it, is told the task by number. Red on
/// ae733b358: only a feature's brief counted as held, and the words were chosen for the old
/// requester, so the title reached the inheritor.
#[test]
fn a_held_ordinary_briefs_decline_to_an_inheritor_carries_no_title() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let created = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature: Some(f),
                from: a.clone(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "CANARY-TITLE\n\nCANARY-WORDS".into(),
                ..NewTask::default()
            },
        )
        .expect("a task");
    let brief = w
        .assign(created.task.number, "zeus")
        .message
        .expect("its brief");
    assert_eq!(brief.state, "gated");
    retire(&mut w, &a, &[(f, &b)], &b);
    w.ledger.decline_message(brief.id, "human").unwrap();
    let told = inbox_with(&w, id(&w, &b), "declined");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// R2 (blocker 2): a question on a task the person requested, under a retiring chief's feature,
/// goes to the rest's inheritor, read or unseen. Red on ae733b358: the feature's inheritor took
/// it.
#[test]
fn a_question_on_a_task_the_person_requested_goes_to_the_rest_whatever_its_feature() {
    for read in [false, true] {
        let mut w = world();
        let b = a_lead(&mut w);
        let c = a_lead(&mut w);
        let f = feature_of(&mut w, "chief", "The site");
        let (task, zeus) = at_work(&mut w, "human", Some(f), "zeus");
        let question = asks(&mut w, &zeus, task, "Which grammar?");
        assert_eq!(question.recipient, "chief");
        if read {
            w.deliver(question.id);
        }
        retire(&mut w, "chief", &[(f, &b)], &c);
        let (bid, cid, project) = (id(&w, &b), id(&w, &c), w.project);
        if !read {
            assert_eq!(w.message(question.id).recipient, c, "read={read}");
        }
        assert!(
            w.ledger.may_read(project, cid, question.id).unwrap(),
            "read={read}"
        );
        assert!(
            !w.ledger.may_read(project, bid, question.id).unwrap(),
            "read={read}"
        );
        assert!(answer_by(&mut w, question.id, &b, "No").is_err());
        answer_by(&mut w, question.id, &c, "PEG").expect("the rest's inheritor answers");
    }
}

/// R3 (blocker 3): a named question between coordinators stays with whoever it was put to: once
/// that one left, nobody answers it, and its heir is told it was removed. Red on ae733b358: the
/// heir's answer went through to the chief.
#[test]
fn a_named_question_to_a_removed_coordinator_is_answered_by_nobody() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let question = w
        .ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some("chief".into()),
                body: Some("Is the site on grammar v2?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::Named(a.clone()),
        )
        .expect("a named question")
        .id;
    w.deliver(question);
    retire(&mut w, &a, &[], &b);
    let refused = answer_by(&mut w, question, &b, "Yes").unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string()),
        (Some("lead-removed"), format!("@{a} was removed"))
    );
    assert!(!w.ledger.may_read(w.project, id(&w, &b), question).unwrap());
}

/// R5 (blocker 5): A answered a question still at the gate, A left for B, the person declined the
/// answer (the question is B's, at the gate again), and B left for D: approved, the question is
/// D's, in place and by its chain. Red on ae733b358: a question with a hop was never readdressed,
/// and approval queued it for B.
#[test]
fn a_reopened_question_passes_unseen_to_the_second_inheritor() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let d = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    // A answers it from the board while it is still held at the gate.
    let answer = answer_by(&mut w, question, &a, "PEG").unwrap().id;
    assert_eq!(w.message(question).state, "cancelled");
    retire(&mut w, &a, &[(f, &b)], &b);
    w.ledger.decline_message(answer, "human").unwrap();
    assert_eq!(
        w.message(question).recipient,
        b,
        "the first decline gives it to B"
    );
    retire(&mut w, &b, &[], &d);
    assert_eq!(w.message(question).state, "gated");
    w.ledger.approve_message(question, "human").unwrap();
    assert_eq!(w.message(question).recipient, d);
    let did = id(&w, &d);
    assert!(w.ledger.may_read(w.project, did, question).unwrap());
    answer_by(&mut w, question, &d, "LL(1)").expect("D answers");
}

/// The lead's pause with words to its own worker, on `a`'s feature `f`.
pub(super) fn a_pause(w: &mut World, a: &str, task: i64, zeus: &str) -> cf_ledger::MessageView {
    w.ledger
        .ask(
            w.project,
            &NewQuestion {
                from: Some(a.to_owned()),
                to: zeus.to_owned(),
                body: Some("Stop: the grammar changed".into()),
                task: Some(task),
                urgent: true,
                ..NewQuestion::default()
            },
        )
        .expect("a pause with words")
}

/// R6a (blocker 6): a pause held at the gate when its lead left is the inheritor's: approved
/// and delivered, the worker's answer goes to the inheritor and still names the pause. Red on
/// ae733b358: a gated pause got no hop, its answer went to the rest and no pause was named.
#[test]
fn a_gated_pause_is_inherited_with_its_feature() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let pause = a_pause(&mut w, &a, task, &zeus);
    assert_eq!(pause.state, "gated");
    retire(&mut w, &a, &[(f, &b)], "chief");
    w.ledger.approve_message(pause.id, "human").unwrap();
    w.deliver(pause.id);
    let answer = answer_by(&mut w, pause.id, &zeus, "Stopped at the lexer").expect("accepted");
    assert_eq!(answer.recipient, b);
    assert_eq!(
        w.ledger.answer_to_current_pause(answer.id).unwrap(),
        Some(task)
    );
}

/// R6b (blocker 6): the worker's turn-end note on a removed lead's pause is written, to whoever
/// holds the pause now. Red on ae733b358: `@lead-1 was removed`.
#[test]
fn a_turn_end_note_on_a_removed_leads_pause_goes_to_its_inheritor() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let pause = a_pause(&mut w, &a, task, &zeus);
    w.deliver(pause.id);
    retire(&mut w, &a, &[(f, &b)], "chief");
    answer_by(&mut w, pause.id, &zeus, "Stopped at the lexer").expect("accepted");
    let note = w
        .ledger
        .note_paused_answer(
            w.project,
            task,
            &zeus,
            pause.id,
            None,
            "Stopped at the lexer",
        )
        .expect("the note is written")
        .expect("a note");
    assert_eq!(note.recipient, b);
    assert!(
        w.ledger
            .note_paused_answer(
                w.project,
                task,
                &zeus,
                pause.id,
                None,
                "Stopped at the lexer"
            )
            .unwrap()
            .is_none(),
        "one note for the tell"
    );
}

/// R7 (blocker 7): an inheritor's answer that is given up for good tells the inheritor to answer
/// again. Red on ae733b358: the note was for the physical recipient, who left, so nobody heard.
#[test]
fn an_inheritors_failed_answer_tells_the_inheritor_to_answer_again() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    retire(&mut w, &a, &[(f, &b)], "chief");
    let answer = answer_by(&mut w, question, &b, "PEG").unwrap().id;
    w.begin(answer);
    w.ledger
        .give_up_delivery(answer, "the window is gone")
        .expect("given up");
    let told = inbox_with(&w, id(&w, &b), &format!("cf answer m-{question}"));
    assert_eq!(told.len(), 1, "{told:?}");
}

/// R8a (blocker 8): the inheritor's own word to the member, written before the handover and
/// delivered after its summary, ends no inherited closed wait. Red on ae733b358: its delivery
/// ended the wait.
#[test]
fn a_word_from_before_the_handover_delivered_after_it_ends_no_inherited_wait() {
    let mut w = world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close = close_notice(&w, question);
    w.deliver(close);
    let earlier = w.note("chief", &zeus, task, "Earlier").id;
    assert_eq!(w.message(earlier).state, "queued");
    let notes = retire(&mut w, &a, &[(f, "chief")], "chief");
    let summary = summary_to(&notes, id(&w, "chief"));
    w.deliver(summary);
    assert!(wait_of(&w, question).is_some(), "the inheritor's wait");
    w.deliver(earlier);
    assert!(
        wait_of(&w, question).is_some(),
        "a word from before the handover is no act of the inheritor's"
    );
    w.note("chief", &zeus, task, "Go on with LL(1)");
    let later = w
        .ledger
        .inbox(id(&w, &zeus), 100)
        .unwrap()
        .into_iter()
        .filter(|m| m.body.contains("Go on with LL(1)"))
        .map(|m| m.id)
        .next()
        .expect("the later word");
    w.deliver(later);
    assert!(wait_of(&w, question).is_none(), "its own act ends it");
}

/// R8b (blocker 8): a close notice addressed again to the inheritor while no window had it
/// starts the inheritor's clock on its own receipt, not on the summary's. Red on ae733b358: the
/// clock ran from the summary while the notice was still queued.
#[test]
fn a_close_notice_moved_unseen_to_the_inheritor_starts_its_clock_on_its_own_receipt() {
    let mut w = world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close = close_notice(&w, question);
    assert_eq!(w.message(close).state, "queued");
    let chief = id(&w, "chief");
    let notes = retire(&mut w, &a, &[(f, "chief")], "chief");
    // As 10b moves a notice no window had: to the inheritor, in place.
    w.ledger
        .sqlite()
        .execute(
            "UPDATE message SET recipient_id = ?1 WHERE id = ?2",
            [chief, close],
        )
        .unwrap();
    w.deliver(summary_to(&notes, chief));
    assert!(
        wait_of(&w, question).is_none(),
        "no clock while its notice is on its way"
    );
    w.deliver(close);
    let wait = wait_of(&w, question).expect("the inheritor's wait");
    assert_eq!(Some(wait.received_at), w.message(close).delivered_at);
}

/// R8c (blocker 8): a closed wait begun after the question's handover is the decider's of the
/// day, a chief added since included. Red on ae733b358: only the question's last inheritor could
/// hold it, so the new chief's wait was never shown.
#[test]
fn a_closed_wait_begun_after_the_handover_is_the_current_deciders() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let question = asks(&mut w, &zeus, task, "Which dialect?").id;
    w.deliver(question);
    retire(&mut w, "chief", &[], &lead);
    w.ledger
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
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close = close_notice(&w, question);
    w.deliver(close);
    let wait = wait_of(&w, question).expect("the decider's wait");
    assert_eq!(Some(wait.received_at), w.message(close).delivered_at);
}

/// R9 (blocker 9): a reminder for the one who left that rides, undelivered, in another message
/// is cancelled with the others. Red on ae733b358: only top-level reminders went, and the carried
/// one stayed queued for its carrier's paste.
#[test]
fn a_carried_reminder_of_the_one_who_left_is_cancelled() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    let wait = wait_of(&w, question).expect("it waits");
    let reminder = w
        .ledger
        .remind_question(
            w.project,
            question,
            &wait.expected(),
            &cf_ledger::NewNote {
                from: None,
                to: a.clone(),
                task: Some(task),
                body: "Answer it".into(),
            },
        )
        .unwrap()
        .expect("the lead's reminder")
        .id;
    let docs = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: "chief".into(),
                to: Some(a.clone()),
                handed: true,
                body: "The docs".into(),
                ..NewTask::default()
            },
        )
        .expect("a handed feature");
    let carrier = docs.message.expect("its brief").id;
    assert_eq!(w.message(carrier).state, "queued");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE message SET carried_by = ?1 WHERE id = ?2",
            [carrier, reminder],
        )
        .unwrap();
    retire(&mut w, &a, &[(f, &b), (docs.task.number, &b)], "chief");
    let gone = w.message(reminder);
    assert_eq!(
        (gone.state.as_str(), gone.reason.as_deref()),
        ("cancelled", Some(format!("@{a} was removed").as_str()))
    );
}

/// R10b (blocker 10): a second removal of a removed chief is refused in the chief's words. Red on
/// ae733b358: `@chief-1 is no coordinator in the project`.
#[test]
fn removing_a_removed_chief_again_says_it_was_removed() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chief = id(&w, "chief");
    retire(&mut w, "chief", &[], &lead);
    let (project, heir) = (w.project, id(&w, &lead));
    let refused = retire_for_tests(&mut w.ledger, project, chief, &[], heir).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string()),
        (Some("lead-removed"), "@chief was removed".to_owned())
    );
}

/// R12 (blocker 12): an inheritor reads what it inherited while it holds it: once it left, its
/// own inheritor reads it and it no longer does. Red on ae733b358: any hop, departed or not.
#[test]
fn an_inheritor_that_left_reads_nothing_it_inherited() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let d = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    w.deliver(question);
    retire(&mut w, &a, &[(f, &b)], "chief");
    let (project, bid, did) = (w.project, id(&w, &b), id(&w, &d));
    assert!(w.ledger.may_read(project, bid, question).unwrap());
    retire(&mut w, &b, &[], &d);
    assert!(!w.ledger.may_read(project, bid, question).unwrap());
    assert!(w.ledger.may_read(project, did, question).unwrap());
}

/// Note 13: a removed chief's summary names it as it was then, `chief`, by its project. Red on
/// ae733b358: `chief-1`, and no project.
#[test]
fn a_removed_chiefs_summary_names_it_chief() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chief = id(&w, "chief");
    retire(&mut w, "chief", &[], &lead);
    let heir = id(&w, &lead);
    let told = w.ledger.summaries_for(w.project, heir).unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].left, told[0].handle.as_str(), told[0].was_chief),
        (chief, "chief", true)
    );
    assert!(w
        .ledger
        .summaries_for(w.project + 1, heir)
        .unwrap()
        .is_empty());
}

/// Leads step 10c: the summaries are read on every idle look at a coordinator (role news), so
/// they are read from the handovers and the participants alone, never by a search of the
/// events: with every `coordinator.removed` event gone, each still names who left as it was.
#[test]
fn the_summaries_name_who_left_without_reading_the_events() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let other = a_lead(&mut w);
    let (chief, gone) = (id(&w, "chief"), id(&w, &other));
    retire(&mut w, &other, &[], &lead);
    retire(&mut w, "chief", &[], &lead);
    w.ledger
        .sqlite()
        .execute("DELETE FROM event WHERE kind = 'coordinator.removed'", [])
        .unwrap();
    let heir = id(&w, &lead);
    let told: Vec<(i64, String, bool)> = w
        .ledger
        .summaries_for(w.project, heir)
        .unwrap()
        .into_iter()
        .map(|summary| (summary.left, summary.handle, summary.was_chief))
        .collect();
    assert_eq!(
        told,
        vec![
            (gone, other.clone(), false),
            (chief, "chief".to_owned(), true)
        ]
    );
}

/// R10a (blocker 10): a member an older build named as a removed chief's handle (`chief-2`, legal
/// before schema 54) leaves that name when edited, and when it left and rejoins. Red on
/// ae733b358: an edit kept its own name, and a rejoin took its old one back.
#[test]
fn a_member_named_as_a_removed_chief_takes_a_members_name_on_edit_and_rejoin() {
    for rejoin in [false, true] {
        let mut w = world();
        let zeus = id(&w, "zeus");
        let tier: String = w
            .ledger
            .sqlite()
            .query_row("SELECT tier FROM participant WHERE id = ?", [zeus], |row| {
                row.get(0)
            })
            .unwrap();
        w.ledger
            .sqlite()
            .execute(
                "UPDATE participant SET handle = 'chief-2', effort = 'high' WHERE id = ?",
                [zeus],
            )
            .unwrap();
        let handle = if rejoin {
            w.ledger.remove_member(w.project, "chief-2").expect("left");
            // Its slot free again for the rejoin.
            w.ledger.remove_member(w.project, "diana").expect("left");
            w.ledger
                .add_member(
                    w.project,
                    &cf_ledger::NewMember {
                        harness: "claude-code".into(),
                        model: None,
                        effort: Some("high".into()),
                        model_name: Some("zeus".into()),
                        designer: false,
                        roles: vec!["worker".into()],
                        tier: tier.clone(),
                    },
                )
                .expect("rejoined")
                .handle
        } else {
            w.ledger
                .edit_member(
                    w.project,
                    "chief-2",
                    &cf_ledger::MemberEdit {
                        harness: "claude-code".into(),
                        model: None,
                        effort: Some("high".into()),
                        model_name: Some("zeus".into()),
                        tier: tier.clone(),
                    },
                )
                .expect("edited")
                .handle
        };
        let now: String = w
            .ledger
            .sqlite()
            .query_row(
                "SELECT handle FROM participant WHERE id = ?",
                [zeus],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(now, handle, "rejoin={rejoin}: the same participant");
        assert!(
            !(handle.starts_with("chief-") && handle[6..].bytes().all(|b| b.is_ascii_digit())),
            "rejoin={rejoin}: {handle}"
        );
    }
}

// T-2642: the leftovers of the second review (T-2641), each red on 5313a8a1a.

/// A handed feature `chief` gave `owner`, its brief at the gate, its requester moved to `heir`
/// as 10b moves a removed coordinator's task (its author kept): the feature's number and id.
fn held_feature_moved_to(w: &mut World, owner: &str, heir: &str) -> (i64, i64) {
    let feature = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: "chief".into(),
                to: Some(owner.to_owned()),
                handed: true,
                body: "CANARY-TITLE\n\nCANARY-WORDS".into(),
                ..NewTask::default()
            },
        )
        .expect("a handed feature")
        .task
        .number;
    let feature_id = task_id(w, feature);
    let (chief, to) = (id(w, "chief"), id(w, heir));
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET requester_id = ?1, added_by_id = ?2 WHERE id = ?3",
            [to, chief, feature_id],
        )
        .unwrap();
    (feature, feature_id)
}

/// An ordinary task `a` gave under its feature `f`, its brief to zeus at the gate, `a` retired
/// to `b` and the task's requester moved to `b` (its author kept): the task's number and brief.
fn held_task_moved_to(w: &mut World, a: &str, b: &str) -> (i64, i64) {
    let f = feature_of(w, a, "The site");
    let created = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature: Some(f),
                from: a.to_owned(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "CANARY-TITLE\n\nCANARY-WORDS".into(),
                ..NewTask::default()
            },
        )
        .expect("a task");
    let number = created.task.number;
    let brief = w.assign(number, "zeus").message.expect("its brief");
    assert_eq!(brief.state, "gated");
    retire(w, a, &[(f, b)], b);
    let (author, to) = (id(w, a), id(w, b));
    let task = task_id(w, number);
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET requester_id = ?1, added_by_id = ?2 WHERE id = ?3",
            [to, author, task],
        )
        .unwrap();
    (number, brief.id)
}

/// 1(a): the person cancels an ordinary task whose brief no window had, its requester an
/// inheritor that did not write it: the inheritor is told the number, not the title. Red on
/// 5313a8a1a: the cancel read only a feature's held brief, and always told the requester the
/// title.
#[test]
fn a_cancel_tells_an_inheritor_an_ordinary_held_briefs_number_only() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (number, _) = held_task_moved_to(&mut w, &a, &b);
    w.ledger.cancel_task(w.project, number, "human").unwrap();
    let told = inbox_with(&w, id(&w, &b), "cancelled");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// 1(a): the same for a handed feature's held brief. Red on 5313a8a1a: the requester's note
/// carried the title whatever was held.
#[test]
fn a_cancel_tells_an_inheritor_a_held_features_number_only() {
    let mut w = gated_world();
    let owner = a_lead(&mut w);
    let heir = a_lead(&mut w);
    let (feature, _) = held_feature_moved_to(&mut w, &owner, &heir);
    w.ledger.cancel_task(w.project, feature, "human").unwrap();
    let told = inbox_with(&w, id(&w, &heir), "cancelled");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// 1(a): one who did write it is still told the title.
#[test]
fn a_cancel_tells_the_briefs_own_author_its_title() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let created = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature: Some(f),
                from: a.clone(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "CANARY-TITLE\n\nCANARY-WORDS".into(),
                ..NewTask::default()
            },
        )
        .expect("a task");
    w.assign(created.task.number, "zeus");
    w.ledger
        .cancel_task(w.project, created.task.number, "human")
        .unwrap();
    let told = inbox_with(&w, id(&w, &a), "cancelled");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("CANARY-TITLE"), "{}", told[0]);
}

/// 1(b): a chief retires with a brief of its own at the gate and a chief is added: the new
/// chief, another agent, does not see the old one's held brief. Red on 5313a8a1a: any chief saw
/// any brief no lead wrote.
#[test]
fn a_replacement_chief_does_not_see_a_retired_chiefs_held_brief() {
    let mut w = gated_world();
    let lead = a_lead(&mut w);
    let given = w.give("zeus", "CANARY-TITLE\n\nCANARY-WORDS");
    let number = given.task.number;
    assert_eq!(given.message.expect("its brief").state, "gated");
    assert!(w.ledger.sees_brief(w.project, number, "chief").unwrap());
    retire(&mut w, "chief", &[], &lead);
    w.ledger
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
    assert!(!w.ledger.sees_brief(w.project, number, "chief").unwrap());
    assert!(!w.ledger.sees_brief(w.project, number, &lead).unwrap());
    assert!(w.ledger.sees_brief(w.project, number, "human").unwrap());
}

/// 1(c): approval is switched off while a handed feature's brief waits at the gate, then the
/// person declines it: its inheritor is told the number only. Red on 5313a8a1a: whether it was
/// held was read after the decline withdrew it, when nothing was at the gate any more.
#[test]
fn a_decline_after_the_gate_went_off_still_hides_the_held_title() {
    let mut w = gated_world();
    let owner = a_lead(&mut w);
    let heir = a_lead(&mut w);
    let (_, feature_id) = held_feature_moved_to(&mut w, &owner, &heir);
    let brief: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT id FROM message WHERE task_id = ? AND kind = 'task' AND state = 'gated'",
            [feature_id],
            |row| row.get(0),
        )
        .expect("its brief at the gate");
    w.ledger.set_gate(w.project, false).unwrap();
    w.ledger.decline_message(brief, "human").unwrap();
    let told = inbox_with(&w, id(&w, &heir), "declined");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// 1(d): an ordinary brief whose delivery has begun but whose hand-over the transport has not
/// let go has reached no window: in a project the person suspended (its Close holds what has
/// not reached a window) a cancel tells an inheritor its number. One approved and not yet on
/// its way in an open project passed the gate: its title is told. Red on 5313a8a1a: the
/// cancel told the title whatever was held, and any brief `delivering` counted as reached.
#[test]
fn a_brief_on_its_way_not_handed_has_reached_no_window() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (number, brief) = held_task_moved_to(&mut w, &a, &b);
    w.ledger.approve_message(brief, "human").unwrap();
    w.begin(brief);
    assert_eq!(w.message(brief).state, "delivering");
    w.ledger.set_project_state(w.project, "suspended").unwrap();
    assert_eq!(w.message(brief).state, "delivering");
    w.ledger.cancel_task(w.project, number, "human").unwrap();
    let told = inbox_with(&w, id(&w, &b), "cancelled");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("CANARY"), "{}", told[0]);
}

/// 1(d): an approved ordinary brief in an open project passed the gate: an inheritor is told
/// its title.
#[test]
fn an_approved_brief_in_an_open_project_is_told_by_title() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let (number, brief) = held_task_moved_to(&mut w, &a, &b);
    w.ledger.approve_message(brief, "human").unwrap();
    w.ledger.cancel_task(w.project, number, "human").unwrap();
    let told = inbox_with(&w, id(&w, &b), "cancelled");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("CANARY-TITLE"), "{}", told[0]);
}

/// 2: a member's question delivered to a chief that left before step 10 (no handover row):
/// the person answers it, as before. Red on 5313a8a1a: `lead-removed`.
#[test]
fn legacy_member_question_keeps_its_answerer() {
    let mut w = world();
    let (task, zeus) = at_work(&mut w, "chief", None, "zeus");
    let q = asks(&mut w, &zeus, task, "Which option?");
    w.deliver(q.id);
    // A departure written before step 10: no handover row.
    let chief = id(&w, "chief");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07' WHERE id = ?",
            [chief],
        )
        .unwrap();
    let answer = answer_by(&mut w, q.id, "human", "First").expect("the legacy fallback answers");
    assert_eq!(answer.recipient, zeus);
}

/// 2: the fallback is a member's question's only: a coordinator's named question to a
/// coordinator that left before step 10 is answered by nobody else.
#[test]
fn a_legacy_named_question_between_coordinators_keeps_its_refusal() {
    let mut w = world();
    let a = a_lead(&mut w);
    let q = w
        .ledger
        .ask_to(
            w.project,
            &NewQuestion {
                from: Some(a.clone()),
                body: Some("Status?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::Named("chief".into()),
        )
        .unwrap();
    w.deliver(q.id);
    let chief = id(&w, "chief");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07' WHERE id = ?",
            [chief],
        )
        .unwrap();
    let refused = answer_by(&mut w, q.id, "human", "Done").unwrap_err();
    assert_eq!(refused.code(), Some("lead-removed"), "{refused}");
}

/// 3: a decline takes a tell of a chief that left twice over: its last inheritor hears which.
/// Red on 5313a8a1a: the tells were matched by the inheritor's handle, never the sender's.
#[test]
fn the_successor_hears_which_tell_a_decline_took() {
    let mut w = gated_world();
    let b = a_lead(&mut w);
    let c = a_lead(&mut w);
    let assigned = w.give("zeus", "Parser");
    let task = assigned.task.number;
    let brief = assigned.message.unwrap().id;
    let told = w
        .ledger
        .tell_queued(w.project, task, "chief", "Use grammar v2")
        .unwrap();
    retire(&mut w, "chief", &[], &b);
    retire(&mut w, &b, &[], &c);
    w.ledger.decline_message(brief, "human").unwrap();
    let notes = inbox_with(&w, id(&w, &c), "declined");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains(&format!("m-{}", told.id)),
        "missing dropped tell m-{} in {}",
        told.id,
        notes[0]
    );
    assert!(inbox_with(&w, id(&w, &b), "declined").is_empty());
}

/// 4(a): the worker answered its removed lead's pause, the answer at the gate; the person
/// declines it after the removal: the worker's next answer goes to the feature's inheritor. Red
/// on 5313a8a1a: a pause with an answer at the gate got no row, and the answer went to the chief.
#[test]
fn declined_pause_answer_goes_back_to_the_feature_heir() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Website");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let q = a_pause(&mut w, &a, task, &zeus);
    w.ledger.approve_message(q.id, "human").unwrap();
    w.deliver(q.id);
    let first = answer_by(&mut w, q.id, &zeus, "First").unwrap();
    assert_eq!(first.state, "gated");
    retire(&mut w, &a, &[(f, &b)], "chief");
    w.ledger.decline_message(first.id, "human").unwrap();
    let second = answer_by(&mut w, q.id, &zeus, "Second").unwrap();
    assert_eq!(
        second.recipient, b,
        "the feature heir should receive the new answer"
    );
}

/// 4(b): a turn's end on a removed lead's pause was noted to the lead; the task's requester
/// moves to the inheritor (10b); the same turn end again writes no second note. Red on
/// 5313a8a1a: only the current requester's inheritors were searched.
#[test]
fn retry_after_requester_transfer_keeps_one_turn_end_note() {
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
    let original = id(&w, &a);
    retire(&mut w, &a, &[(f, &b)], "chief");
    // Only the requester transfer that 10b supplies.
    let (to, row) = (id(&w, &b), task_id(&w, task));
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET requester_id = ?1, added_by_id = ?2 WHERE id = ?3",
            [to, original, row],
        )
        .unwrap();
    let retry = w
        .ledger
        .note_paused_answer(w.project, task, &zeus, q.id, None, "Stopped")
        .unwrap();
    assert!(
        retry.is_none(),
        "second note for same tell: {:?}",
        retry.map(|m| (m.id, m.recipient))
    );
}

/// 5: a question handed open, closed after the handover (a new wait); the decider's word queued
/// before the handover is delivered after the close: it ends the new wait, as it would with no
/// handover. Red on 5313a8a1a: the handover's cutoff held every wait of the question.
#[test]
fn a_new_wait_after_the_handover_ends_by_normal_delivery() {
    let mut w = world();
    let a = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Website");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let q = asks(&mut w, &zeus, task, "Which option?");
    w.deliver(q.id);
    let tell = w.note("chief", &zeus, task, "Continue with the first option");
    let notes = retire(&mut w, &a, &[(f, "chief")], "chief");
    w.deliver(summary_to(&notes, id(&w, "chief")));
    w.ledger.begin_question_engine();
    w.ledger.close_questions_of_ended_engine().unwrap();
    let close = close_notice(&w, q.id);
    w.deliver(close);
    assert!(wait_of(&w, q.id).is_some());
    w.deliver(tell.id);
    assert!(
        wait_of(&w, q.id).is_none(),
        "new wait survived the decider's delivered words"
    );
}

/// 6: a removed lead's queued reminder about a question on another owner's feature is
/// cancelled with its removal. Red on 5313a8a1a: the withdrawal kept it as another's copy of
/// that feature's mail, and it stayed queued for the lead that left.
#[test]
fn reminder_about_another_owners_feature_is_cancelled_on_handover() {
    let mut w = world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let other = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "Website");
    let topic = feature_of(&mut w, &other, "Catalogue");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let q = asks(&mut w, &zeus, topic, "Which option?");
    w.deliver(q.id);
    let wait = wait_of(&w, q.id).unwrap();
    assert_eq!((wait.task, wait.held_task), (Some(topic), Some(task)));
    let reminder = w
        .ledger
        .remind_question(
            w.project,
            q.id,
            &wait.expected(),
            &cf_ledger::NewNote {
                from: None,
                to: wait.recipient.clone(),
                task: wait.task,
                body: "Answer the open question".into(),
            },
        )
        .unwrap()
        .unwrap();
    retire(&mut w, &a, &[(f, &b)], "chief");
    assert_eq!(
        w.message(reminder.id).state,
        "cancelled",
        "old reminder to departed {a}"
    );
    // The feature's own copies of its mail stay as they were.
    let owner_mail: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM message WHERE recipient_id = ? AND state = 'cancelled'",
            [id(&w, &other)],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(owner_mail, 0);
}

/// 7: a reopened question addressed again to B and delivered to it, then B retires to D: B,
/// its recipient but no longer its holder, reads it no more; D does. Red on 5313a8a1a: B read
/// it as its recipient before the holder check.
#[test]
fn a_departed_recipient_past_its_hop_reads_nothing() {
    let mut w = gated_world();
    let a = a_lead(&mut w);
    let b = a_lead(&mut w);
    let d = a_lead(&mut w);
    let f = feature_of(&mut w, &a, "The site");
    let (task, zeus) = at_work(&mut w, &a, Some(f), "zeus");
    let question = asks(&mut w, &zeus, task, "Which grammar?").id;
    let answer = answer_by(&mut w, question, &a, "PEG").unwrap().id;
    retire(&mut w, &a, &[(f, &b)], &b);
    w.ledger.decline_message(answer, "human").unwrap();
    assert_eq!(w.message(question).recipient, b);
    w.ledger.approve_message(question, "human").unwrap();
    w.deliver(question);
    let (project, bid, did) = (w.project, id(&w, &b), id(&w, &d));
    assert!(w.ledger.may_read(project, bid, question).unwrap());
    retire(&mut w, &b, &[], &d);
    assert_eq!(w.message(question).recipient, b, "the row is not rewritten");
    assert!(!w.ledger.may_read(project, bid, question).unwrap());
    assert!(w.ledger.may_read(project, did, question).unwrap());
}
