//! A 3.0.7 feature's task read by its task columns alone (no-git §4 and §5.3): opened by its
//! coordinator (shape A) it is an own step; handed by one coordinator to another (shape B) it
//! is finished by the one it was given to, and decided by `decider_of`; under a feature (shape
//! C) it is a plain task. A 3.0.7 removal's several heirs still read, and a removal now writes
//! one handover row, the rest, whatever it hands.

use cf_ledger::{Handover, NewQuestion, NewTask};

use super::{world, World, LEAD, OTHER};

/// The task a chief handed `lead` in 3.0.7 (`--lead`), at work: the chief's task given to the
/// lead, its `feature` row beside it; its number.
fn handed(w: &mut World, lead: &str) -> i64 {
    let number = cf_ledger::testing::put_coordinator_task(
        &w.ledger,
        w.project,
        "chief",
        lead,
        "working",
        "Build Resume",
    );
    cf_ledger::testing::make_feature(&w.ledger, w.project, number, false);
    number
}

/// A worker's task from `from` under the 3.0.7 feature `feature`; its number.
fn under(w: &mut World, from: &str, feature: i64) -> i64 {
    let number = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: from.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Build a part".into(),
                ..NewTask::default()
            },
        )
        .expect("a task")
        .task
        .number;
    cf_ledger::testing::put_under(&w.ledger, w.project, number, feature);
    number
}

/// Task `number`'s state.
fn state(w: &World, number: i64) -> String {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT state FROM task WHERE project_id = ? AND number = ?",
            rusqlite::params![w.project, number],
            |row| row.get(0),
        )
        .unwrap()
}

/// Task `number`'s (requester, assignee), by participant id.
fn whose(w: &World, number: i64) -> (i64, Option<i64>) {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT requester_id, assignee_id FROM task WHERE project_id = ? AND number = ?",
            rusqlite::params![w.project, number],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

/// The (recipient, state) of each message of `kind` on task `number`, oldest first.
fn mail(w: &World, number: i64, kind: &str) -> Vec<(i64, String)> {
    let db = w.ledger.sqlite();
    let mut read = db
        .prepare(
            "SELECT m.recipient_id, m.state FROM message m JOIN task t ON t.id = m.task_id
              WHERE t.project_id = ?1 AND t.number = ?2 AND m.kind = ?3 ORDER BY m.id",
        )
        .unwrap();
    read.query_map(rusqlite::params![w.project, number, kind], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// The project's person.
fn human(w: &World) -> i64 {
    w.id("human")
}

/// The code and the words of a refusal.
#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, cf_ledger::LedgerError>) -> (String, String) {
    match result {
        Ok(value) => panic!("not refused: {value:?}"),
        Err(failed) => (failed.code().unwrap_or("-").to_owned(), failed.to_string()),
    }
}

/// Shape A: a feature its lead opened for itself is that lead's own step in every state. In a
/// state that moves, the lead's removal counts it among its own steps and never as a task to
/// decide; the lead's `cf task done` accepts it at once with no result to anyone; a `done` one
/// (3.0.7 sent its result to the chief) is decided by its owner, and the chief's accept is
/// refused naming the owner.
#[test]
fn an_opened_feature_is_an_own_step_in_every_state() {
    for at in [
        "open",
        "queued",
        "working",
        "waiting",
        "paused",
        "done",
        "accepted",
        "cancelled",
        "failed",
    ] {
        let mut w = world(false);
        let number = cf_ledger::testing::put_coordinator_task(
            &w.ledger, w.project, LEAD, LEAD, at, "Resume",
        );
        cf_ledger::testing::make_feature(&w.ledger, w.project, number, false);
        let lead = w.id(LEAD);
        let leaving = w.ledger.leaving(w.project, lead).unwrap();
        let moves = !["accepted", "cancelled"].contains(&at);
        assert_eq!(
            (leaving.own_steps, leaving.tasks, leaving.to_decide),
            (u32::from(moves), 0, 0),
            "{at}: an own step"
        );
        match at {
            "working" => {
                w.ledger
                    .record_result_by(w.project, number, lead, "Built")
                    .unwrap_or_else(|failed| panic!("{at}: {failed}"));
                assert_eq!(state(&w, number), "accepted", "{at}: its own, accepted");
                assert_eq!(
                    mail(&w, number, "result"),
                    vec![(lead, "read".into())],
                    "{at}: its result is its own, read, to nobody else"
                );
            }
            "done" => {
                let (code, words) = refused(w.ledger.accept_task(w.project, number, "chief"));
                assert_eq!(code, "not-yours-to-decide", "{at}: {words}");
                assert!(words.contains("@lead-1"), "{at}: names the owner: {words}");
                assert_eq!(state(&w, number), "done");
                w.ledger
                    .accept_task(w.project, number, LEAD)
                    .unwrap_or_else(|failed| panic!("{at}: {failed}"));
                assert_eq!(state(&w, number), "accepted");
            }
            _ => {}
        }
    }
}

/// Shape B: a feature the chief handed a lead is finished by the lead's `cf task done`, its
/// result queued to the chief (its decider), who accepts it; sent back, the words go to the lead
/// as a `task` message and the task is at work again at once, never queued for a window; the
/// chief may cancel it.
#[test]
fn a_handed_feature_is_finished_by_its_lead_and_decided_by_the_chief() {
    let mut w = world(false);
    let (chief, lead) = (w.id("chief"), w.id(LEAD));
    let first = handed(&mut w, LEAD);
    w.ledger
        .record_result_by(w.project, first, lead, "Built")
        .expect("done by its lead");
    assert_eq!(state(&w, first), "done");
    assert_eq!(mail(&w, first, "result"), vec![(chief, "queued".into())]);
    let (code, _) = refused(w.ledger.accept_task(w.project, first, LEAD));
    assert_eq!(code, "not-yours-to-decide", "the lead does not decide it");
    w.ledger
        .accept_task(w.project, first, "chief")
        .expect("accepted by the chief");
    assert_eq!(state(&w, first), "accepted");

    let second = handed(&mut w, LEAD);
    w.ledger
        .record_result_by(w.project, second, lead, "Built")
        .expect("done by its lead");
    let before = mail(&w, second, "task").len();
    w.ledger
        .reopen_task(w.project, second, "chief", "Add the tests")
        .expect("sent back");
    assert_eq!(state(&w, second), "working", "at work again, not queued");
    let words: Vec<(i64, String)> = {
        let db = w.ledger.sqlite();
        let mut read = db
            .prepare(
                "SELECT m.recipient_id, m.body FROM message m JOIN task t ON t.id = m.task_id
                  WHERE t.project_id = ?1 AND t.number = ?2 AND m.kind = 'task' ORDER BY m.id",
            )
            .unwrap();
        read.query_map(rusqlite::params![w.project, second], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    assert_eq!(words.len(), before + 1, "one task message: {words:?}");
    let (to, body) = words.last().unwrap();
    assert_eq!(*to, lead, "the words go to the lead");
    assert!(body.contains("Add the tests"), "{body}");
    let result = mail(&w, second, "result");
    assert_eq!(result.len(), 1);
    assert_ne!(result[0].1, "queued", "the result sent back is withdrawn");

    let third = handed(&mut w, LEAD);
    w.ledger
        .cancel_task(w.project, third, "chief")
        .expect("cancelled by the chief");
    assert_eq!(state(&w, third), "cancelled");
}

/// Shape B after a 3.0.7 removal of the chief that handed it: `chief-1` gave T-n to lead-1 and
/// left, naming lead-1 its rest heir, with T-n skipped (its requester still `chief-1`). Done by
/// lead-1 now, the result goes to who decides it today: the chief added since, or the person
/// with none; never to lead-1, though the removal's rest row names lead-1.
#[test]
fn a_handed_feature_of_a_removed_chief_reaches_the_current_overseer() {
    for with_chief in [true, false] {
        let mut w = world(false);
        let (old, lead) = (w.id("chief"), w.id(LEAD));
        let number = handed(&mut w, LEAD);
        w.ledger
            .sqlite()
            .execute_batch(&format!(
                "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({old}, {lead}, 1, 0);
                 UPDATE participant SET left_at = 'x', handle = 'chief-1' WHERE id = {old};"
            ))
            .unwrap();
        let decider = if with_chief {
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
            w.id("chief")
        } else {
            human(&w)
        };
        w.ledger
            .record_result_by(w.project, number, lead, "Built")
            .expect("done by its lead");
        assert_eq!(
            mail(&w, number, "result"),
            vec![(decider, "queued".into())],
            "chief now: {with_chief}"
        );
        let (code, _) = refused(w.ledger.accept_task(w.project, number, LEAD));
        assert_eq!(code, "not-yours-to-decide", "chief now: {with_chief}");
        if with_chief {
            w.ledger
                .accept_task(w.project, number, "chief")
                .expect("the chief now decides it");
            assert_eq!(state(&w, number), "accepted");
        }
    }
}

/// Shape C: a task under a 3.0.7 feature is a plain task: done by its worker, decided by its
/// requester, sent back, done again, accepted; another cancelled; nothing it does reads or
/// writes the `feature` rows.
#[test]
fn a_task_under_a_feature_is_a_plain_task() {
    let mut w = world(false);
    let lead = w.id(LEAD);
    let feature = handed(&mut w, LEAD);
    let features = w.rows("feature");
    let number = under(&mut w, LEAD, feature);
    w.at_work(number, w.zeus, "working");
    w.ledger
        .record_result_by(w.project, number, w.zeus, "Built")
        .expect("done by its worker");
    assert_eq!(mail(&w, number, "result"), vec![(lead, "queued".into())]);
    let (code, _) = refused(w.ledger.accept_task(w.project, number, "chief"));
    assert_eq!(code, "not-yours-to-decide", "its requester decides it");
    w.ledger
        .reopen_task(w.project, number, LEAD, "Add the tests")
        .expect("sent back");
    assert_eq!(
        state(&w, number),
        "queued",
        "back to its window, as any task"
    );
    w.at_work(number, w.zeus, "working");
    w.ledger
        .record_result_by(w.project, number, w.zeus, "Built again")
        .expect("done again");
    w.ledger
        .accept_task(w.project, number, LEAD)
        .expect("accepted by its requester");
    assert_eq!(state(&w, number), "accepted");
    let other = under(&mut w, LEAD, feature);
    w.ledger
        .cancel_task(w.project, other, LEAD)
        .expect("cancelled by its requester");
    assert_eq!(state(&w, other), "cancelled");
    assert_eq!(
        state(&w, feature),
        "working",
        "the feature's task untouched"
    );
    assert_eq!(w.rows("feature"), features, "no feature row written");
}

/// A lead with every shape of 3.0.7 feature is removed to one heir: one `handover` row, the rest;
/// the feature it opened is the heir's own step, the one the chief handed it is the heir's to do
/// for the chief, the tasks under them are the heir's to decide; one summary, one
/// `coordinator.removed` that names the one heir.
#[test]
fn removing_a_lead_with_legacy_features_hands_everything_to_one_heir() {
    let mut w = world(false);
    let (lead, other, chief) = (w.id(LEAD), w.id(OTHER), w.id("chief"));
    let opened = w.feature(LEAD);
    let given = handed(&mut w, LEAD);
    let child = under(&mut w, LEAD, opened);
    let grandchild = under(&mut w, LEAD, given);
    let removed = w
        .ledger
        .remove_coordinator(
            w.project,
            lead,
            &Handover {
                to: Some(OTHER.into()),
            },
        )
        .expect("removed");
    let rows: Vec<(i64, i64)> = {
        let db = w.ledger.sqlite();
        let mut read = db
            .prepare("SELECT to_id, rest FROM handover WHERE left_id = ?")
            .unwrap();
        read.query_map([lead], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(rows, vec![(other, 1)], "one handover row, the rest");
    assert_eq!(whose(&w, opened), (other, Some(other)), "an own step");
    assert_eq!(
        whose(&w, given),
        (chief, Some(other)),
        "the heir does it for the chief"
    );
    // Each was at work in lead-1's window: it comes again, briefed to its heir.
    for number in [opened, given] {
        assert_eq!(state(&w, number), "queued", "T-{number}");
        assert_eq!(
            mail(&w, number, "task"),
            vec![(other, "queued".into())],
            "T-{number}: its brief to the heir"
        );
    }
    assert_eq!(whose(&w, child), (other, None));
    assert_eq!(whose(&w, grandchild), (other, None));
    assert_eq!(removed.notes.len(), 1, "one summary");
    assert_eq!(removed.notes[0].recipient_id, other);
    let data: String = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT data FROM event WHERE kind = 'coordinator.removed' ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(data["inheritors"], serde_json::json!([other]), "{data}");
    assert_eq!(data["rest"], serde_json::json!(other), "{data}");
}

/// A 3.0.7 removal of lead-1 that split its work: a feature row to lead-2 (`rest = 0`), the rest
/// to the chief (`rest = 1`), and a member's question to lead-1 inherited by lead-2. Each heir
/// still reads its summary of lead-1; the question is lead-2's to answer, not the chief's; and
/// lead-1's own urgent question, answered now, goes to its rest heir, the chief.
#[test]
fn a_307_multi_heir_handover_still_reads() {
    let mut w = world(false);
    let (lead, other, chief) = (w.id(LEAD), w.id(OTHER), w.id("chief"));
    let zeus: String = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT handle FROM participant WHERE id = ?",
            [w.zeus],
            |row| row.get(0),
        )
        .unwrap();
    let asked = w
        .ledger
        .ask(
            w.project,
            &NewQuestion {
                from: Some(zeus.clone()),
                to: LEAD.into(),
                body: Some("Which port?".into()),
                ..NewQuestion::default()
            },
        )
        .expect("asked");
    w.ledger
        .sqlite()
        .execute(
            "INSERT INTO message (project_id, recipient_id, sender_id, kind, body, state, urgent,
                                  created_at)
             VALUES (?1, ?2, ?3, 'question', 'Go on with the API?', 'delivered', 1, 'x')",
            rusqlite::params![w.project, w.zeus, lead],
        )
        .unwrap();
    let urgent = w.ledger.sqlite().last_insert_rowid();
    w.ledger
        .sqlite()
        .execute_batch(&format!(
            "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({lead}, {other}, 0, 0);
             INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({lead}, {chief}, 1, 0);
             INSERT INTO inherited (question_id, hop, left_id, to_id)
               VALUES ({}, 1, {lead}, {other});
             UPDATE participant SET left_at = 'x' WHERE id = {lead};",
            asked.id
        ))
        .unwrap();

    for heir in [other, chief] {
        let summaries = w.ledger.summaries_for(w.project, heir).unwrap();
        assert_eq!(
            summaries
                .iter()
                .map(|s| (s.left, s.handle.as_str()))
                .collect::<Vec<_>>(),
            vec![(lead, LEAD)],
            "participant {heir}: one entry for its row"
        );
    }
    let (code, words) =
        refused(
            w.ledger
                .answer(asked.id, chief, Some(&serde_json::json!("8080")), None),
        );
    assert_eq!(code, "not-your-question", "{words}");
    assert!(words.contains("lead-2"), "{words}");
    w.ledger
        .answer(asked.id, other, Some(&serde_json::json!("8080")), None)
        .expect("lead-2 holds it");
    let answer = w
        .ledger
        .answer(urgent, w.zeus, Some(&serde_json::json!("Yes")), None)
        .expect("answered");
    assert_eq!(answer.recipient_id, chief, "to lead-1's rest heir");
}
