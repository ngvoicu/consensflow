//! A task its member cannot run goes to that member's backup (Gabriel on 2026-11-17: "tasks
//! that the main worker cannot do from various reasons should go to the backup; tasks should
//! never go to the backup until they fail for the main worker; new tasks are always assigned
//! to main workers if they are not in vacation"; for a task in progress: "start over if it has
//! a backup"). The task starts over on the backup in a fresh window, as a Reassign does; a task
//! given by name, a follow-up and a paused task stay; the clock is moved, the agents are
//! stand-ins.

use cf_engine::testing::Context;
use cf_harness::records::Quota;
use cf_ledger::{HoldKind, NewMember, NewTask, ParticipantView};
use serde_json::json;

use crate::fixtures::{after, exhausted, now, soon, Tiers};

const NEVER: &str = "9999-12-31T23:59:59.998Z";
const MOVED: &str = "9999-12-31T23:59:59.999Z";

fn backed(context: &Context, tiers: &Tiers<'_>, member: &str) -> ParticipantView {
    let config = NewMember {
        harness: "claude-code".to_owned(),
        model: Some("gaia".to_owned()),
        effort: None,
        model_name: None,
        designer: false,
        roles: vec!["worker".to_owned()],
        tier: "standard".to_owned(),
    };
    context
        .ledger
        .borrow_mut()
        .add_backup(tiers.project.id, member, &config)
        .expect("a backup")
}

fn out(context: &Context, tiers: &Tiers<'_>, member: &str, until: &str) {
    let id = tiers.id(member);
    context
        .ledger
        .borrow_mut()
        .mark_out_with_kind(id, until, "out of quota", HoldKind::Quota)
        .expect("marked out");
}

/// The member whose session holds task `number`.
fn with(tiers: &Tiers<'_>, number: i64) -> String {
    let session = tiers.assignee(number);
    let held = tiers.participant(&session).expect("its holder");
    let Some(owner) = held.member_id else {
        return held.handle;
    };
    tiers
        .context
        .project(tiers.project.id)
        .participants
        .into_iter()
        .find(|participant| participant.id == owner)
        .expect("its member")
        .handle
}

fn went(tiers: &Tiers<'_>) -> Vec<String> {
    tiers
        .context
        .ledger
        .borrow()
        .board(tiers.project.id)
        .unwrap()
        .lanes
        .into_iter()
        .flat_map(|lane| lane.tasks)
        .filter_map(|task| task.aside)
        .filter(|aside| aside.contains("the backup of"))
        .collect()
}

fn passes(context: &Context, count: usize) {
    for _ in 0..count {
        context.pass().unwrap();
    }
}

/// A question the chief has received from the window currently working on T-1.
fn question_at_chief(context: &Context, tiers: &Tiers<'_>) -> (i64, String) {
    tiers.open();
    passes(context, 2);
    let window = tiers.assignee(1);
    let question = context.ask(tiers.project.id, &window, "chief", 1, "Which format?");
    context.adapter.answer(&window, "I asked the chief.");
    passes(context, 2);
    assert_eq!(tiers.task(1).task.state, "waiting");
    assert_eq!(context.message(question.id).state, "delivered");
    (question.id, window)
}

fn refused_after_move(context: &Context, tiers: &Tiers<'_>, question: i64, old: &str) -> String {
    let chief = tiers.id("chief");
    let old_id = tiers.id(old);
    let error = context
        .ledger
        .borrow_mut()
        .answer(question, chief, Some(&json!("Use JSON")), None)
        .expect_err("the old window no longer waits for the answer");
    let words = error.to_string();
    assert_eq!(error.code(), Some("question-moved"), "{words}");
    assert!(
        !words.contains("starts over without the old conversation"),
        "{words}"
    );
    assert!(words.contains("cf tell T-1"), "{words}");
    assert_eq!(context.message(question).state, "cancelled");
    assert!(
        context
            .inbox(old_id)
            .iter()
            .all(|m| m.reply_to != Some(question)),
        "nothing was queued to the old window"
    );
    words
}

#[test]
fn moved_question_after_human_reassign_says_the_task_is_open_and_refuses_the_answer() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus", "diana"]);
    let (question, old) = question_at_chief(&context, &tiers);
    context.reassign_task(tiers.project.id, 1).unwrap();
    assert_eq!(tiers.task(1).task.state, "open");
    let words = refused_after_move(&context, &tiers, question, &old);
    assert!(
        words.contains("open") && words.contains("standard"),
        "{words}"
    );
}

#[test]
fn moved_question_after_backup_takes_the_task_names_the_backup_and_refuses_the_answer() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    let (question, old) = question_at_chief(&context, &tiers);
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_ne!(tiers.assignee(1), old);
    let words = refused_after_move(&context, &tiers, question, &old);
    assert!(words.contains(&backup.handle), "{words}");
}

#[test]
fn a_window_that_finishes_its_task_no_longer_waits_for_its_old_question() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let (question, old) = question_at_chief(&context, &tiers);
    context
        .ledger
        .borrow_mut()
        .record_result(tiers.project.id, 1, "Done after all")
        .unwrap();
    passes(&context, 4);
    assert_eq!(tiers.task(1).task.state, "done");
    let chief = tiers.id("chief");
    let error = context
        .ledger
        .borrow_mut()
        .answer(question, chief, Some(&json!("Use JSON")), None)
        .expect_err("a completed task's old window no longer waits");
    assert!(error.to_string().contains("T-1"));
    assert_eq!(context.message(question).state, "cancelled");
    assert!(context
        .inbox(tiers.id(&old))
        .iter()
        .all(|m| m.reply_to != Some(question)));
}

#[test]
fn a_backup_added_after_a_member_is_held_takes_its_waiting_queued_task() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    tiers.open();
    context.pass().unwrap();
    assert_eq!(tiers.task(1).task.state, "queued");
    assert_eq!(with(&tiers, 1), "zeus");
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 3);
    assert_eq!(with(&tiers, 1), "zeus", "waits with no backup");
    let backup = backed(&context, &tiers, "zeus");
    passes(&context, 3);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_eq!(went(&tiers).len(), 1);
}

#[test]
fn a_backup_added_after_a_real_quota_refusal_takes_the_held_task() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    context.adapter.refuse(
        &session,
        exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
    );
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), "zeus");
    assert_eq!(tiers.task(1).task.state, "paused");
    assert!(tiers.task(1).task.held_until.is_some());
    let backup = backed(&context, &tiers, "zeus");
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_eq!(went(&tiers).len(), 1);
}

#[test]
fn a_backup_added_later_takes_waiting_work_for_each_member_failure() {
    for why in ["quota", "account", "moved", "edit"] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        tiers.open();
        tiers.open_body("Second task");
        context.pass().unwrap();
        assert_eq!(with(&tiers, 1), "zeus", "{why}");
        assert_eq!(with(&tiers, 2), "zeus", "{why}");
        let id = tiers.id("zeus");
        if why == "edit" {
            context
                .ledger
                .borrow()
                .sqlite()
                .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [id])
                .unwrap();
        } else {
            let (until, kind) = match why {
                "account" => (NEVER.to_owned(), HoldKind::Account),
                "moved" => (MOVED.to_owned(), HoldKind::Moved),
                _ => (soon(&context, 3), HoldKind::Quota),
            };
            context
                .ledger
                .borrow_mut()
                .mark_out_with_kind(id, &until, why, kind)
                .unwrap();
        }
        passes(&context, 3);
        let backup = backed(&context, &tiers, "zeus");
        passes(&context, 4);
        for number in [1, 2] {
            assert_eq!(with(&tiers, number), backup.handle, "{why}, T-{number}");
        }
        assert_eq!(went(&tiers).len(), 2, "{why}: {:?}", tiers.notes("chief"));
        passes(&context, 2);
        assert_eq!(went(&tiers).len(), 2, "{why}, one route per task");
    }
}

#[test]
fn a_later_replacement_or_return_from_vacation_takes_waiting_work() {
    for change in ["replace", "return"] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        let old = backed(&context, &tiers, "zeus");
        context
            .send_on_vacation(tiers.project.id, &old.handle)
            .unwrap();
        tiers.open();
        context.pass().unwrap();
        out(&context, &tiers, "zeus", &soon(&context, 3));
        passes(&context, 3);
        assert_eq!(with(&tiers, 1), "zeus", "{change}: waits");
        let backup = if change == "return" {
            context
                .bring_back_from_vacation(tiers.project.id, &old.handle)
                .unwrap()
        } else {
            context
                .change_backup(
                    tiers.project.id,
                    "zeus",
                    NewMember {
                        harness: "claude-code".to_owned(),
                        model: Some("new-backup".to_owned()),
                        effort: None,
                        model_name: None,
                        designer: false,
                        roles: vec!["worker".to_owned()],
                        tier: "standard".to_owned(),
                    },
                )
                .unwrap()
        };
        passes(&context, 4);
        assert_eq!(with(&tiers, 1), backup.handle, "{change}");
        assert_eq!(went(&tiers).len(), 1, "{change}");
    }
}

#[test]
fn a_backup_added_after_a_hold_leaves_named_follow_up_and_human_paused_tasks() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let project = tiers.project.id;
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    context
        .ledger
        .borrow_mut()
        .record_result(project, 1, "Parser done")
        .unwrap();
    context.create_task(
        project,
        NewTask {
            from: "chief".to_owned(),
            after: Some(1),
            body: "Follow up".to_owned(),
            ..NewTask::default()
        },
    );
    context.create_task(
        project,
        NewTask {
            from: "chief".to_owned(),
            to: Some("zeus".to_owned()),
            body: "Named".to_owned(),
            ..NewTask::default()
        },
    );
    tiers.open_body("Pause this task");
    tiers.open_body("Move this task");
    passes(&context, 2);
    context.pause_task(project, 4);
    let paused_with = tiers.assignee(4);
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 3);
    let backup = backed(&context, &tiers, "zeus");
    passes(&context, 4);
    assert_eq!(tiers.assignee(2), session, "follow-up stays in its window");
    assert_eq!(with(&tiers, 3), "zeus", "named task stays");
    assert_eq!(tiers.assignee(4), paused_with, "human-paused task stays");
    assert_eq!(tiers.task(4).task.state, "paused");
    assert_eq!(with(&tiers, 5), backup.handle, "ordinary task moves");
    assert_eq!(went(&tiers).len(), 1, "only the ordinary task is moved");
}

#[test]
fn a_queued_task_of_a_member_refused_for_its_quota_goes_to_its_free_backup() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    context.pass().unwrap();
    assert_eq!(tiers.task(1).task.state, "queued");
    assert_eq!(with(&tiers, 1), "zeus");
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 3);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_eq!(tiers.task(1).task.state, "working");
    assert_eq!(went(&tiers).len(), 1, "{:?}", tiers.notes("chief"));
}

#[test]
fn a_working_task_of_a_member_out_of_quota_starts_over_on_its_backup_in_a_fresh_window_with_the_warning(
) {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    assert_eq!(tiers.task(1).task.state, "working");
    let first = tiers.assignee(1);
    let window = context.host.last(&first).expect("its window").pane;
    context.adapter.refuse(
        "zeus",
        exhausted(Some(&now(&context)), Some(&after(&context, 20 * 60_000))),
    );
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    let second = tiers.assignee(1);
    assert_ne!(second, first);
    assert!(
        context.host.killed().contains(&window),
        "the old window closed"
    );
    assert!(
        context.host.last(&second).is_some(),
        "a fresh window opened"
    );
    let body = tiers.task(1).task.body;
    assert!(
        body.contains("check the working tree for partial changes"),
        "{body}"
    );
    assert_eq!(
        went(&tiers).len(),
        1,
        "one route: {:?}",
        tiers.notes("chief")
    );
}

#[test]
fn a_refusal_with_a_free_backup_neither_posts_a_wait_nor_clutters_the_inbox() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    let first = tiers.assignee(1);
    context.adapter.refuse(
        &first,
        exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
    );
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    let thread = tiers.task(1);
    assert!(
        thread
            .messages
            .iter()
            .all(|m| !m.body.contains("waits with @")),
        "{:?}",
        thread.messages
    );
    let readable = context
        .ledger
        .borrow()
        .readable_inbox(tiers.id("chief"), 100)
        .unwrap();
    assert!(
        readable.iter().all(|m| !m.body.contains("the backup of")),
        "{readable:?}"
    );
    assert!(
        thread
            .task
            .aside
            .as_deref()
            .is_some_and(|s| s.contains(&backup.handle)),
        "{:?}",
        thread.task.aside
    );
}

#[test]
fn a_refusal_still_notifies_the_requester_when_the_backup_cannot_take_work() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    out(&context, &tiers, &backup.handle, &soon(&context, 4));
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    context.adapter.refuse(
        &session,
        exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
    );
    passes(&context, 3);
    assert_eq!(tiers.assignee(1), session);
    assert_eq!(tiers.task(1).task.state, "paused");
    assert!(tiers
        .notes("chief")
        .iter()
        .any(|note| note.contains("T-1 waits with @")));
}

#[test]
fn a_bound_follow_up_names_the_backup_and_explains_the_context_tradeoff() {
    for billing in [false, true] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        let backup = backed(&context, &tiers, "zeus");
        tiers.open();
        passes(&context, 2);
        let session = tiers.assignee(1);
        context
            .ledger
            .borrow_mut()
            .record_result(tiers.project.id, 1, "Done")
            .unwrap();
        context.accept_if_done(tiers.project.id, 1);
        context.create_task(
            tiers.project.id,
            NewTask {
                from: "chief".to_owned(),
                after: Some(1),
                body: "Follow up".to_owned(),
                ..NewTask::default()
            },
        );
        passes(&context, 2);
        let refusal = if billing {
            Quota::Unavailable {
                at: Some(now(&context)),
                because: "credit_balance_too_low".to_owned(),
            }
        } else {
            exhausted(Some(&now(&context)), Some(&soon(&context, 3)))
        };
        context.adapter.refuse(&session, refusal);
        passes(&context, 3);
        assert_eq!(tiers.assignee(2), session);
        let related: Vec<_> = tiers
            .notes("chief")
            .into_iter()
            .filter(|note| note.starts_with("T-2 "))
            .collect();
        assert_eq!(related.len(), 1, "{related:?}");
        let notes = related.join("\n");
        assert!(notes.contains(&backup.handle), "{notes}");
        assert!(notes.contains("conversation"), "{notes}");
        assert!(notes.contains("depend"), "{notes}");
    }
}

#[test]
fn a_backup_added_after_a_follow_up_is_held_is_named_once_without_moving_it() {
    for on_vacation in [false, true] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        tiers.open();
        passes(&context, 2);
        let session = tiers.assignee(1);
        context
            .ledger
            .borrow_mut()
            .record_result(tiers.project.id, 1, "Done")
            .unwrap();
        context.accept_if_done(tiers.project.id, 1);
        context.create_task(
            tiers.project.id,
            NewTask {
                from: "chief".to_owned(),
                after: Some(1),
                body: "Follow up".to_owned(),
                ..NewTask::default()
            },
        );
        passes(&context, 2);
        context.adapter.refuse(
            &session,
            exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
        );
        passes(&context, 3);
        let backup = backed(&context, &tiers, "zeus");
        if on_vacation {
            context
                .ledger
                .borrow_mut()
                .send_on_vacation(tiers.project.id, &backup.handle, &[])
                .unwrap();
        }
        passes(&context, 3);
        assert_eq!(tiers.assignee(2), session);
        let relevant = |notes: Vec<String>| {
            notes
                .into_iter()
                .filter(|note| note.contains(&backup.handle) && note.contains("conversation"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            relevant(tiers.notes("chief")).len(),
            1,
            "{:?}",
            tiers.notes("chief")
        );
        passes(&context, 3);
        assert_eq!(relevant(tiers.notes("chief")).len(), 1, "not repeated");
        // A member edit can rename the same backup row. Its old notice does not name it now.
        context
            .ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE participant SET handle='fresh-backup' WHERE id=?",
                [backup.id],
            )
            .unwrap();
        passes(&context, 3);
        assert_eq!(
            tiers
                .notes("chief")
                .iter()
                .filter(|note| note.contains("@fresh-backup") && note.contains("conversation"))
                .count(),
            1
        );
        let restarted = context.make();
        for _ in 0..3 {
            restarted.pass().unwrap();
        }
        assert_eq!(
            relevant(tiers.notes("chief")).len(),
            1,
            "not repeated after restart"
        );
    }
}

#[test]
fn a_later_hold_can_announce_the_same_backup_again() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    context
        .ledger
        .borrow_mut()
        .record_result(tiers.project.id, 1, "Done")
        .unwrap();
    context.accept_if_done(tiers.project.id, 1);
    context.create_task(
        tiers.project.id,
        NewTask {
            from: "chief".into(),
            after: Some(1),
            body: "Follow up".into(),
            ..NewTask::default()
        },
    );
    passes(&context, 2);
    context.adapter.refuse(
        &session,
        exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
    );
    passes(&context, 3);
    let backup = backed(&context, &tiers, "zeus");
    passes(&context, 3);
    context.back_from_quota(tiers.project.id, "zeus").unwrap();
    // The stand-in fixture does not retain a native conversation through this resume. Put it
    // back at work, then use the real ledger hold transition to model a distinct later hold.
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE task SET state='working', held_until=NULL WHERE project_id=? AND number=2",
            [tiers.project.id],
        )
        .unwrap();
    out(&context, &tiers, "zeus", &soon(&context, 3));
    context
        .ledger
        .borrow_mut()
        .hold_task(tiers.project.id, 2, &soon(&context, 3), "out of quota")
        .unwrap();
    passes(&context, 3);
    let notes = tiers.notes("chief");
    let mentioned = notes
        .iter()
        .filter(|note| note.contains(&backup.handle) && note.contains("conversation"))
        .count();
    assert_eq!(mentioned, 2, "{notes:?}");
}

#[test]
fn a_new_task_goes_to_the_backup_when_the_member_is_out_for_what_does_not_pass_by_itself() {
    for what in ["moved", "needs an edit", "account"] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        let backup = backed(&context, &tiers, "zeus");
        let zeus = tiers.id("zeus");
        match what {
            "moved" => {
                context
                    .ledger
                    .borrow_mut()
                    .mark_out_with_kind(zeus, MOVED, "model moved", HoldKind::Moved)
                    .unwrap();
            }
            "account" => {
                context
                    .ledger
                    .borrow_mut()
                    .mark_out_with_kind(zeus, NEVER, "account", HoldKind::Account)
                    .unwrap();
            }
            _ => {
                context
                    .ledger
                    .borrow()
                    .sqlite()
                    .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [zeus])
                    .unwrap();
            }
        }
        tiers.open();
        passes(&context, 2);
        assert_eq!(with(&tiers, 1), backup.handle, "{what}");
        assert_eq!(went(&tiers).len(), 1, "{what}: {:?}", tiers.notes("chief"));
    }
}

#[test]
fn a_working_task_of_a_member_that_needs_an_edit_or_whose_model_moved_goes_to_its_backup() {
    for what in ["moved", "needs an edit"] {
        let context = Context::new();
        let tiers = Tiers::new(&context, &["zeus"]);
        let backup = backed(&context, &tiers, "zeus");
        tiers.open();
        passes(&context, 2);
        let zeus = tiers.id("zeus");
        if what == "moved" {
            context
                .ledger
                .borrow_mut()
                .mark_out_with_kind(zeus, MOVED, "model moved", HoldKind::Moved)
                .unwrap();
        } else {
            context
                .ledger
                .borrow()
                .sqlite()
                .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [zeus])
                .unwrap();
        }
        passes(&context, 4);
        assert_eq!(with(&tiers, 1), backup.handle, "{what}");
    }
}

#[test]
fn a_task_by_name_a_follow_up_and_a_paused_task_stay_with_their_member() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    let project = tiers.project.id;
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    // T-1 finishes; T-2 follows it up in the same window; T-3 is given by name; T-4 is paused.
    context
        .ledger
        .borrow_mut()
        .record_result(project, 1, "Parser done")
        .unwrap();
    context.create_task(
        project,
        NewTask {
            from: "chief".to_owned(),
            after: Some(1),
            body: "Now the lexer".to_owned(),
            ..NewTask::default()
        },
    );
    context.create_task(
        project,
        NewTask {
            from: "chief".to_owned(),
            to: Some("zeus".to_owned()),
            body: "By name".to_owned(),
            ..NewTask::default()
        },
    );
    tiers.open_body("To pause");
    passes(&context, 2);
    context.pause_task(project, 4);
    let paused_with = tiers.assignee(4);
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 4);
    for number in [2, 3] {
        assert_eq!(with(&tiers, number), "zeus", "T-{number} stays");
    }
    assert_eq!(tiers.assignee(2), session);
    assert_eq!(tiers.assignee(4), paused_with);
    assert_eq!(tiers.task(4).task.state, "paused");
    assert_ne!(with(&tiers, 4), backup.handle);
}

#[test]
fn with_the_backup_out_too_the_task_waits_and_goes_to_the_backup_when_it_is_free_first() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    out(&context, &tiers, "zeus", &soon(&context, 3));
    out(&context, &tiers, &backup.handle, &soon(&context, 1));
    passes(&context, 3);
    assert_eq!(with(&tiers, 1), "zeus", "waits with its member");
    assert_eq!(went(&tiers).len(), 0);
    context.advance(61 * 60_000);
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_eq!(went(&tiers).len(), 1);
}

#[test]
fn a_new_task_with_member_and_backup_out_waits_then_goes_to_the_backup_free_first() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    out(&context, &tiers, "zeus", &soon(&context, 3));
    out(&context, &tiers, &backup.handle, &soon(&context, 1));
    tiers.open();
    passes(&context, 3);
    assert_eq!(tiers.task(1).task.assignee, None);
    context.advance(61 * 60_000);
    passes(&context, 3);
    assert_eq!(with(&tiers, 1), backup.handle);
}

#[test]
fn a_member_on_vacation_keeps_its_task_and_its_backup_takes_nothing_for_it() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    context.send_on_vacation(tiers.project.id, "zeus").unwrap();
    out(&context, &tiers, "zeus", &soon(&context, 3));
    // An edit it needs does not make it a failure its backup covers while it rests.
    let zeus = tiers.id("zeus");
    context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [zeus])
        .unwrap();
    tiers.open_body("Lexer");
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), "zeus");
    assert_eq!(tiers.task(2).task.assignee, None);
    assert_eq!(went(&tiers).len(), 0);
}

#[test]
fn a_task_whose_models_busy_tries_are_spent_goes_to_the_backup_not_before() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    for wait in [60_000, 120_000, 240_000] {
        context.adapter.refuse(
            "zeus",
            Quota::Busy {
                at: Some(now(&context)),
                because: "Selected model is at capacity.".to_owned(),
            },
        );
        passes(&context, 2);
        assert_eq!(with(&tiers, 1), "zeus", "tried again");
        context.advance(wait + 1_000);
        passes(&context, 2);
    }
    context.adapter.refuse(
        "zeus",
        Quota::Busy {
            at: Some(now(&context)),
            because: "Selected model is at capacity.".to_owned(),
        },
    );
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
}

#[test]
fn a_busy_model_past_its_tries_goes_to_the_backup_before_another_free_member() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus", "diana"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    assert_eq!(with(&tiers, 1), "zeus");
    for wait in [60_000, 120_000, 240_000] {
        context.adapter.refuse(
            "zeus",
            Quota::Busy {
                at: Some(now(&context)),
                because: "Selected model is at capacity.".to_owned(),
            },
        );
        passes(&context, 2);
        context.advance(wait + 1_000);
        passes(&context, 2);
    }
    context.adapter.refuse(
        "zeus",
        Quota::Busy {
            at: Some(now(&context)),
            because: "Selected model is at capacity.".to_owned(),
        },
    );
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle, "its backup, not diana");
}

#[test]
fn with_no_member_able_a_new_task_goes_to_the_backup_of_the_one_that_does_not_come_back() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus", "diana"]);
    let first = backed(&context, &tiers, "zeus");
    let second = backed(&context, &tiers, "diana");
    out(&context, &tiers, "zeus", &soon(&context, 3));
    let diana = tiers.id("diana");
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET needs_edit = 1 WHERE id = ?",
            [diana],
        )
        .unwrap();
    tiers.open();
    passes(&context, 2);
    assert_eq!(
        with(&tiers, 1),
        second.handle,
        "an edit is the latest of resets"
    );
    assert_ne!(with(&tiers, 1), first.handle);
}

#[test]
fn a_member_on_vacation_that_needs_an_edit_leaves_a_new_task_waiting_and_its_backup_rests() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    backed(&context, &tiers, "zeus");
    context.send_on_vacation(tiers.project.id, "zeus").unwrap();
    let zeus = tiers.id("zeus");
    context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [zeus])
        .unwrap();
    tiers.open();
    passes(&context, 3);
    assert_eq!(tiers.task(1).task.assignee, None);
    assert_eq!(went(&tiers).len(), 0);
}

fn busy_refusal(context: &Context) -> Quota {
    Quota::Busy {
        at: Some(now(context)),
        because: "Selected model is at capacity.".to_owned(),
    }
}

#[test]
fn a_busy_model_moves_only_the_task_whose_own_tries_are_spent_not_the_one_at_work() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    tiers.open_body("Lexer");
    passes(&context, 3);
    let (first, second) = (tiers.assignee(1), tiers.assignee(2));
    assert_ne!(first, second, "two sessions of zeus");
    assert_eq!(with(&tiers, 1), "zeus");
    assert_eq!(with(&tiers, 2), "zeus");
    for wait in [60_000, 120_000, 240_000] {
        context.adapter.refuse(&first, busy_refusal(&context));
        passes(&context, 2);
        context.advance(wait + 1_000);
        passes(&context, 2);
    }
    context.adapter.refuse(&first, busy_refusal(&context));
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle, "its tries are spent");
    assert_eq!(with(&tiers, 2), "zeus", "the window at work keeps its task");
    assert_eq!(tiers.assignee(2), second);
}

/// A pending read of one session's window does not hold the pass: a sweep that waited on it
/// kept every other step, and an unrelated note to the chief, queued.
#[test]
fn a_pending_read_of_one_session_does_not_hold_the_pass_when_another_session_goes_out() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    backed(&context, &tiers, "zeus");
    tiers.open();
    tiers.open_body("Lexer");
    passes(&context, 3);
    let (first, second) = (tiers.assignee(1), tiers.assignee(2));
    assert_ne!(first, second);
    let launch = context.adapter.agent(&first).launch;
    let gate = context
        .adapter
        .observe_holds
        .hold(move |args| args[0]["launch"]["launchId"] == launch);
    context.adapter.refuse(
        &second,
        exhausted(Some(&now(&context)), Some(&soon(&context, 3))),
    );
    context.pass().unwrap();
    let note = context.note(tiers.project.id, "zeus", "chief", "hello");
    let pass = context.begin_pass();
    context.settle();
    context.advance(60_000);
    context.settle();
    let ended = pass.ended();
    let state = context.message(note.id).state;
    gate.open();
    context.settle();
    assert!(
        ended,
        "the pass waited on one session's read; the note is {state}"
    );
}

/// A task the human pauses is never moved to the backup. The sweep awaits nothing, so no pause
/// can come between its look at the task and its move (a sweep that stopped the window first
/// moved a task the human paused meanwhile).
#[test]
fn a_task_the_human_pauses_is_never_moved_to_the_backup() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    let session = tiers.assignee(1);
    context
        .ledger
        .borrow_mut()
        .pause_task(tiers.project.id, 1, Some("human"), None)
        .unwrap();
    let zeus = tiers.id("zeus");
    context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [zeus])
        .unwrap();
    passes(&context, 4);
    assert_eq!(tiers.task(1).task.state, "paused");
    assert_ne!(with(&tiers, 1), backup.handle);
    assert_eq!(tiers.assignee(1), session);
}

#[test]
fn the_task_shows_its_backup_without_a_note_to_the_giver() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    tiers.open();
    passes(&context, 2);
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    let about: Vec<String> = tiers
        .notes("chief")
        .into_iter()
        .filter(|note| {
            note.contains("T-1 ") && (note.contains("went to") || note.contains("taken back"))
        })
        .collect();
    assert!(about.is_empty(), "{about:?}");
    assert!(tiers
        .task(1)
        .task
        .aside
        .unwrap()
        .contains("the backup of @zeus"));
}

#[test]
fn t1813_answer_returned_on_backup_move_names_the_backup() {
    let context = Context::new();
    let tiers = Tiers::new(&context, &["zeus"]);
    let backup = backed(&context, &tiers, "zeus");
    let (question, _) = question_at_chief(&context, &tiers);
    let chief = tiers.id("chief");
    let answer = context
        .ledger
        .borrow_mut()
        .answer(question, chief, Some(&json!("Backup answer words")), None)
        .unwrap()
        .id;
    out(&context, &tiers, "zeus", &soon(&context, 3));
    passes(&context, 4);
    assert_eq!(with(&tiers, 1), backup.handle);
    assert_eq!(context.message(answer).state, "cancelled");
    let notices: Vec<_> = context
        .inbox(chief)
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains("Backup answer words"))
        .collect();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].body.contains(&backup.handle),
        "{}",
        notices[0].body
    );
}
