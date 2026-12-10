//! A feature's result belongs to its overseer, regardless of who opened it.

use crate::fixture::{refused, world, world_gated, LEAD, OTHER};
use cf_ledger::{NewCheck, NewTask};

#[test]
fn a_feature_cannot_finish_before_its_reopen_or_failed_check_arrives() {
    for checked in [false, true] {
        let mut w = world();
        let feature = w.open(LEAD).number;
        w.done(feature, LEAD, "Built").unwrap();
        if checked {
            w.ledger
                .check_feature(w.project, feature, &check("chief", false))
                .unwrap();
        } else {
            w.ledger
                .reopen_task(w.project, feature, "chief", "Fix it")
                .unwrap();
        }
        let (code, _) = refused(w.done(feature, LEAD, "Already fixed"));
        assert_eq!(code, "words-on-their-way", "check={checked}");
        w.arrives(feature);
        w.done(feature, LEAD, "Fixed after reading").unwrap();
    }
}

#[test]
fn a_self_opened_feature_failure_sends_the_decision_notice_to_its_overseer() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.ledger.give_up_task(w.project, feature, "failed").unwrap();
    let messages = w.thread(feature).messages;
    assert!(messages
        .iter()
        .any(|message| message.recipient == "chief" && message.body.contains("cf task reopen")));
    assert!(!messages
        .iter()
        .any(|message| message.recipient == LEAD && message.body.contains("cf task reopen")));
}

#[test]
fn a_feature_give_up_tells_pending_senders_without_decision_commands() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.ledger
        .note(
            w.project,
            &cf_ledger::NewNote {
                from: Some(LEAD.into()),
                to: LEAD.into(),
                task: Some(feature),
                body: "held landing".into(),
            },
        )
        .unwrap();
    w.ledger.give_up_task(w.project, feature, "failed").unwrap();
    let messages = w.thread(feature).messages;
    let pending = messages
        .iter()
        .find(|m| m.recipient == LEAD && m.body.contains("T-") && m.body.contains("failed:"))
        .expect("pending sender notice");
    assert!(
        !pending.body.contains("cf task reopen") && !pending.body.contains("cf task accept"),
        "{}",
        pending.body
    );
    assert!(messages.iter().any(|m| m.recipient == "chief"
        && m.body.contains("cf task reopen")
        && m.body.contains("cf task accept")));
}

#[test]
fn migration_0053_links_failed_checks_already_waiting_at_the_gate() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.ledger
        .check_feature(w.project, feature, &check("chief", false))
        .unwrap();
    let db = w.ledger.sqlite();
    cf_ledger::testing::undo_migration_0054(db).unwrap();
    db.execute_batch("DROP TABLE feature_check_delivery; PRAGMA user_version = 52;")
        .unwrap();
    cf_ledger::migrate(db, &cf_ledger::MIGRATIONS).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM feature_check_delivery", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
    let mut thread = w.thread(feature);
    w.ledger
        .visible_feature_checks(w.project, LEAD, &mut thread.task)
        .unwrap();
    w.ledger
        .visible_feature_messages(w.project, LEAD, &mut thread)
        .unwrap();
    assert!(thread.task.feature.unwrap().checked.is_empty());
    assert!(!thread
        .messages
        .iter()
        .any(|message| message.body.contains("A defect")));
}

fn check(by: &str, passed: bool) -> NewCheck {
    NewCheck {
        head: "0123456789012345678901234567890123456789".into(),
        passed,
        words: "A defect".into(),
        by_task: None,
        recorded_by: by.into(),
    }
}

#[test]
fn an_overseers_failed_check_records_and_reopens_atomically() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let changed = w
        .ledger
        .check_feature(w.project, feature, &check("chief", false))
        .unwrap();
    assert_eq!(changed.state, "working");
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 1);
    assert!(w
        .thread(feature)
        .messages
        .iter()
        .any(|m| m.recipient == LEAD && m.body.contains("A defect")));
}

#[test]
fn a_failed_check_while_working_still_tells_the_owner() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let changed = w
        .ledger
        .check_feature(w.project, feature, &check("chief", false))
        .unwrap();
    assert_eq!(changed.state, "working");
    assert!(w
        .thread(feature)
        .messages
        .iter()
        .any(|m| m.recipient == LEAD && m.body.contains("A defect")));
}

#[test]
fn a_failed_check_rolls_back_when_the_owner_message_fails() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let before = w.count("SELECT count(*) FROM message");
    w.ledger.sqlite().execute_batch("CREATE TRIGGER reject_reopen BEFORE INSERT ON message WHEN NEW.body LIKE '%A defect%' BEGIN SELECT RAISE(ABORT, 'no'); END;").unwrap();
    assert!(w
        .ledger
        .check_feature(w.project, feature, &check("chief", false))
        .is_err());
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
    assert_eq!(w.thread(feature).task.state, "done");
    assert_eq!(w.count("SELECT count(*) FROM message"), before);
}

#[test]
fn another_coordinator_reports_a_failure_without_reopening() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let changed = w
        .ledger
        .check_feature(w.project, feature, &check(OTHER, false))
        .unwrap();
    assert_eq!(changed.state, "done");
    for who in [LEAD, "chief"] {
        assert_eq!(
            w.thread(feature)
                .messages
                .iter()
                .filter(|m| m.kind == "note" && m.recipient == who && m.body.contains("A defect"))
                .count(),
            1
        );
    }
}

#[test]
fn a_check_by_the_owner_is_recorded_but_not_independent() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let view = w
        .ledger
        .check_feature(w.project, feature, &check(LEAD, true))
        .unwrap();
    let check = &view.feature.unwrap().checked[0];
    assert_eq!(check.by, LEAD);
    assert!(!check.independent);
}

#[test]
fn only_a_finished_review_or_test_can_be_evidence() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let worker = w.under(LEAD, "worker", Some(feature)).unwrap().task.number;
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    for evidence in [worker, review, 9999] {
        let mut asked = check("chief", true);
        asked.by_task = Some(evidence);
        let (code, words) = refused(w.ledger.check_feature(w.project, feature, &asked));
        assert_eq!(code, "not-a-check");
        assert_eq!(words, format!("T-{evidence} is no finished review or test"));
    }
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
    w.assign(review);
    let mut asked = check("chief", true);
    asked.by_task = Some(review);
    for state in ["working", "failed", "cancelled"] {
        w.ledger
            .sqlite()
            .execute(
                "UPDATE task SET state = ? WHERE number = ?",
                rusqlite::params![state, review],
            )
            .unwrap();
        let (code, words) = refused(w.ledger.check_feature(w.project, feature, &asked));
        assert_eq!(code, "not-a-check", "{state}");
        assert_eq!(words, format!("T-{review} is no finished review or test"));
    }
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
    for state in ["done", "accepted"] {
        w.ledger
            .sqlite()
            .execute(
                "UPDATE task SET state = ? WHERE number = ?",
                rusqlite::params![state, review],
            )
            .unwrap();
        w.ledger.check_feature(w.project, feature, &asked).unwrap();
    }
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 2);
}

#[test]
fn an_owner_who_reports_a_failure_tells_the_overseer_once_not_itself() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.ledger
        .check_feature(w.project, feature, &check(LEAD, false))
        .unwrap();
    let messages = w.thread(feature).messages;
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.kind == "note" && m.body.contains("A defect") && m.recipient == "chief")
            .count(),
        1
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.kind == "note" && m.body.contains("A defect") && m.recipient == LEAD)
            .count(),
        0
    );
}

#[test]
fn bulk_accept_checks_the_overseer_for_each_feature() {
    let mut w = world();
    let first = w.open(LEAD).number;
    let second = w.open(OTHER).number;
    w.done(first, LEAD, "Built").unwrap();
    w.done(second, OTHER, "Built").unwrap();
    let (code, _) = refused(
        w.ledger
            .decide_tasks(w.project, &[first, second], LEAD, "accept", ""),
    );
    assert_eq!(code, "not-yours-to-decide");
    assert_eq!(w.thread(first).task.state, "done");
    assert_eq!(w.thread(second).task.state, "done");
    let accepted = w
        .ledger
        .decide_tasks(w.project, &[first, second], "chief", "accept", "")
        .unwrap();
    assert_eq!(accepted.len(), 2);
    assert!(accepted.iter().all(|task| task.state == "accepted"));
}

#[test]
fn a_failed_check_of_an_accepted_feature_reopens_it() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    w.ledger.accept_task(w.project, feature, "chief").unwrap();
    let reopened = w
        .ledger
        .check_feature(w.project, feature, &check("chief", false))
        .unwrap();
    assert_eq!(reopened.state, "working");
    assert!(w
        .thread(feature)
        .messages
        .iter()
        .any(|message| message.recipient == LEAD && message.body.contains("A defect")));
}

#[test]
fn a_failed_check_by_a_chief_obeys_the_project_gate() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.ledger
        .check_feature(w.project, feature, &check("chief", false))
        .unwrap();
    let message = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|message| message.body.contains("A defect"))
        .unwrap();
    assert_eq!(message.recipient, LEAD);
    assert_eq!(message.state, "gated");
}

#[test]
fn a_testers_evidence_is_independent_when_the_member_did_not_write_under_the_feature() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let tester = w.under(LEAD, "tester", Some(feature)).unwrap().task.number;
    let session = w.assign(tester);
    w.arrives(tester);
    w.done(tester, &session, "Tested").unwrap();
    let mut asked = check("chief", true);
    asked.by_task = Some(tester);
    let view = w.ledger.check_feature(w.project, feature, &asked).unwrap();
    let result = &view.feature.unwrap().checked[0];
    assert!(result.independent);
    assert_eq!(result.task.as_deref(), Some(format!("T-{tester}").as_str()));
    assert_ne!(result.by, "chief");
}

#[test]
fn unchecked_features_and_plain_tasks_omit_check_history() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let plain = w.under("chief", "researcher", None).unwrap().task.number;
    let feature = serde_json::to_value(w.thread(feature).task).unwrap();
    let plain = serde_json::to_value(w.thread(plain).task).unwrap();
    assert!(feature["feature"].get("checked").is_none());
    assert!(plain.get("feature").is_none());
}

#[test]
fn reopening_a_failed_handed_feature_carries_the_undelivered_brief() {
    let mut w = world();
    let feature = w.hand(LEAD).unwrap().task.number;
    w.ledger
        .fail_task(w.project, feature, "its window never opened")
        .unwrap();
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Try again")
        .unwrap();
    let words = moved.message.unwrap().body;
    assert!(words.contains("Build Resume"), "{words}");
    assert!(words.contains("Try again"), "{words}");
}

#[test]
fn the_chief_decides_a_leads_own_feature() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    for by in [LEAD, OTHER] {
        let (code, words) = refused(w.ledger.accept_task(w.project, feature, by));
        assert_eq!(code, "not-yours-to-decide");
        assert_eq!(
            words,
            format!("T-{feature} is @{LEAD}'s feature: only @chief may accept it")
        );
    }
    w.ledger.accept_task(w.project, feature, "chief").unwrap();
}

#[test]
fn the_chief_reopens_a_leads_own_feature_to_the_owner() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let (code, _) = refused(w.ledger.reopen_task(w.project, feature, LEAD, "Defect"));
    assert_eq!(code, "not-yours-to-decide");
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Defect")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    let message = moved.message.unwrap();
    assert_eq!(message.recipient, LEAD);
    assert!(message.body.contains("Defect"));
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
}

#[test]
fn the_person_decides_the_chiefs_feature() {
    let mut w = world();
    let feature = w.open("chief").number;
    w.done(feature, "chief", "Built").unwrap();
    let (code, words) = refused(w.ledger.accept_task(w.project, feature, "chief"));
    assert_eq!(code, "not-yours-to-decide");
    assert_eq!(
        words,
        format!("T-{feature} is @chief's feature: only the person may accept it")
    );
    w.ledger.accept_task(w.project, feature, "human").unwrap();
}

#[test]
fn the_handed_feature_is_sent_back_to_its_lead() {
    let mut w = world();
    let feature = w.hand(LEAD).unwrap().task.number;
    w.arrives(feature);
    w.done(feature, LEAD, "Built").unwrap();
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Fix it")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    let message = moved.message.unwrap();
    assert_eq!(message.recipient, LEAD);
    assert_eq!(message.body, "Fix it");
    assert_eq!(w.count("SELECT count(*) FROM feature_check"), 0);
}

#[test]
fn a_coordinators_reopen_uses_the_project_gate() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let result = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .unwrap();
    w.ledger.approve_message(result.id, "human").unwrap();
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Fix it")
        .unwrap();
    assert_eq!(moved.task.state, "working");
    assert_eq!(moved.message.unwrap().state, "gated");
}

#[test]
fn a_declined_reopen_tells_the_sender_and_owner_of_a_self_opened_feature() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Built").unwrap();
    let result = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .unwrap();
    w.ledger.approve_message(result.id, "human").unwrap();
    let reopen = w
        .ledger
        .reopen_task(w.project, feature, "chief", "Fix it")
        .unwrap()
        .message
        .unwrap();
    w.ledger.decline_message(reopen.id, "human").unwrap();
    let messages = w.thread(feature).messages;
    for who in ["chief", LEAD] {
        assert!(
            messages
                .iter()
                .any(|m| m.kind == "note" && m.recipient == who && m.body.contains("declined")),
            "{who} was not told: {messages:?}"
        );
    }
}

#[test]
fn the_task_view_includes_the_checks_and_their_independence() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let task_id = w.thread(feature).task.id;
    let chief = w.id("chief");
    let lead = w.id(LEAD);
    for (by, result) in [(chief, "passed"), (lead, "failed")] {
        w.ledger.sqlite().execute(
            "INSERT INTO feature_check (feature_id, head, result, by_id, evidence_task_id, words, recorded_by_id, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![task_id, "0123456789012345678901234567890123456789", result, by, None::<i64>, "ran it", chief, "2026-01-01"],
        ).unwrap();
    }
    let view = serde_json::to_value(w.thread(feature).task).unwrap();
    let checks = view["feature"]["checked"]
        .as_array()
        .expect("check history");
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0]["by"], "chief");
    assert_eq!(checks[0]["independent"], true);
    assert_eq!(checks[1]["by"], LEAD);
    assert_eq!(checks[1]["independent"], false);
}

#[test]
fn the_view_recognizes_the_same_writer_in_a_second_session() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let worker = w.under(LEAD, "worker", Some(feature)).unwrap().task.number;
    let first = w.assign(worker);
    w.arrives(worker);
    w.done(worker, &first, "Built").unwrap();
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    let second = w.assign(review);
    assert_ne!(w.id(&first), w.id(&second));
    w.arrives(review);
    w.done(review, &second, "Reviewed").unwrap();
    let mut recorded = check("chief", true);
    recorded.by_task = Some(review);
    w.ledger
        .check_feature(w.project, feature, &recorded)
        .unwrap();
    let view = serde_json::to_value(w.thread(feature).task).unwrap();
    assert_eq!(view["feature"]["checked"][0]["independent"], false);
    let independent: bool = w.ledger.sqlite().query_row("SELECT json_extract(data, '$.independent') FROM event WHERE kind = 'feature.checked' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert!(!independent);
}

#[test]
fn a_released_writer_is_not_independent_of_its_later_review() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let work = w.under(LEAD, "worker", Some(feature)).unwrap().task.number;
    w.assign(work);
    w.arrives(work);
    w.ledger
        .release_task(w.project, work, "try another member")
        .unwrap();
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    let reviewer = w.assign(review);
    w.arrives(review);
    w.done(review, &reviewer, "Reviewed").unwrap();
    let mut asked = check("chief", true);
    asked.by_task = Some(review);
    let result = w.ledger.check_feature(w.project, feature, &asked).unwrap();
    assert!(!result.feature.unwrap().checked[0].independent);
    let independent: bool = w.ledger.sqlite().query_row("SELECT json_extract(data, '$.independent') FROM event WHERE kind = 'feature.checked' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert!(!independent);
}

#[test]
fn a_finished_review_follow_up_is_valid_evidence() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    let session = w.assign(review);
    w.arrives(review);
    w.done(review, &session, "Reviewed").unwrap();
    w.ledger.accept_task(w.project, review, LEAD).unwrap();
    let next = w
        .create(NewTask {
            from: LEAD.into(),
            after: Some(review),
            body: "Check again".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    w.arrives(next);
    w.done(next, &session, "Checked again").unwrap();
    let mut asked = check("chief", true);
    asked.by_task = Some(next);
    let result = w.ledger.check_feature(w.project, feature, &asked).unwrap();
    assert!(result.feature.unwrap().checked[0].independent);
}

#[test]
fn a_reassigned_writers_original_member_is_not_independent() {
    let mut w = world();
    let primary: String = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT handle FROM participant WHERE id = ?",
            [w.zeus],
            |r| r.get(0),
        )
        .unwrap();
    let backup = w
        .ledger
        .add_backup(
            w.project,
            &primary,
            &cf_ledger::NewMember {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: Some("backup".into()),
                designer: false,
                roles: vec!["worker".into()],
                tier: "standard".into(),
            },
        )
        .unwrap();
    let feature = w.open(LEAD).number;
    let work = w.under(LEAD, "worker", Some(feature)).unwrap().task.number;
    w.assign(work);
    w.arrives(work);
    w.ledger
        .release_task(w.project, work, "Please reassign")
        .unwrap();
    w.ledger.assign_task(w.project, work, backup.id).unwrap();
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    let reviewer = w.assign(review);
    w.arrives(review);
    w.done(review, &reviewer, "Reviewed").unwrap();
    let mut asked = check("chief", true);
    asked.by_task = Some(review);
    let result = w.ledger.check_feature(w.project, feature, &asked).unwrap();
    assert!(!result.feature.unwrap().checked[0].independent);
    let independent: bool = w.ledger.sqlite().query_row("SELECT json_extract(data, '$.independent') FROM event WHERE kind = 'feature.checked' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert!(!independent);
}

#[test]
fn a_writer_follow_up_with_no_pool_disqualifies_its_member() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let work = w.under(LEAD, "worker", Some(feature)).unwrap().task.number;
    let writer = w.assign(work);
    w.arrives(work);
    w.done(work, &writer, "Built").unwrap();
    // The engine normally brings in the copy before accepting it.
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET state = 'accepted' WHERE project_id = ? AND number = ?",
            rusqlite::params![w.project, work],
        )
        .unwrap();
    let follow = w
        .create(NewTask {
            from: LEAD.into(),
            after: Some(work),
            body: "Follow up".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    w.arrives(follow);
    w.done(follow, &writer, "Done").unwrap();
    // Isolate the follow-up: otherwise the original worker task by itself disqualifies
    // this member, masking a bug in NULL-pool role resolution.
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET feature_id = NULL WHERE project_id = ? AND number = ?",
            rusqlite::params![w.project, work],
        )
        .unwrap();
    let review = w
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    let reviewer = w.assign(review);
    w.arrives(review);
    w.done(review, &reviewer, "Reviewed").unwrap();
    let mut asked = check("chief", true);
    asked.by_task = Some(review);
    let result = w.ledger.check_feature(w.project, feature, &asked).unwrap();
    assert!(!result.feature.unwrap().checked[0].independent);
    let independent: bool = w.ledger.sqlite().query_row("SELECT json_extract(data, '$.independent') FROM event WHERE kind = 'feature.checked' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert!(!independent);
}
