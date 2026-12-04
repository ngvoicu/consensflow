//! One task per member session: a window opens with its task and closes with
//! it; the session and its conversation stay until the human deletes it, and
//! a follow-up brings its window back on its conversation (so does the human's
//! Resume after a restart, which `resume` holds).

use cf_engine::testing::{window_of, Context};
use cf_ledger::NewTask;

use crate::fixtures::{assert_match, finished, last_launch, last_message, native_of};
use crate::traces::held_to;

const SUITES: &[&str] = &["one task per member session"];

#[test]
fn closes_a_sessions_window_with_its_task_but_keeps_its_conversation_and_opens_a_fresh_session_for_the_next_task(
) {
    let context = Context::new();
    let tiers = finished(&context);
    let first = context.host.last("zeus").unwrap().pane;
    let session = tiers.id("zeus-amber-pine");
    assert_eq!(tiers.task(1).task.state, "done");
    assert_eq!(context.host.killed(), [first]);
    assert!(
        context
            .ledger
            .borrow()
            .current_conversation(session)
            .unwrap()
            .is_some(),
        "the conversation stays until the work is accepted, for a follow-up"
    );
    assert_eq!(
        context.dispatcher.pane(session),
        None,
        "the window went with the task"
    );

    tiers.open_body("Write the lexer");
    context.pass().unwrap();
    assert_eq!(
        last_launch(&context),
        ("zeus-brisk-birch".to_owned(), None),
        "a fresh session of the same member"
    );
    assert_match(&last_message(&context), "Write the lexer");
    let windows = context
        .host
        .opened()
        .into_iter()
        .filter(|open| window_of(&open.pane.id, "zeus"))
        .count();
    assert_eq!(windows, 2);

    context
        .ledger
        .borrow_mut()
        .accept_task(tiers.project.id, 1, "chief")
        .unwrap();
    context.pass().unwrap();
    let kept = context
        .ledger
        .borrow()
        .current_conversation(session)
        .unwrap();
    assert!(
        kept.is_some(),
        "accepted: the session keeps its conversation for the human"
    );
    context
        .end_session(tiers.project.id, "zeus-amber-pine")
        .unwrap();
    assert_eq!(
        context
            .ledger
            .borrow()
            .current_conversation(session)
            .unwrap()
            .map(|conversation| conversation.id),
        kept.map(|conversation| conversation.id),
        "deleted, it keeps its conversation for a follow-up"
    );
    assert!(tiers.participant("zeus-amber-pine").is_none());
    held_to(
        context.close(),
        SUITES,
        "closes a session's window with its task but keeps its conversation, and opens a fresh session for the next task",
    );
}

#[test]
fn opens_the_next_tasks_session_while_the_old_window_is_still_closing() {
    let context = Context::new();
    context.host.hold_exits.set(true);
    let tiers = finished(&context);
    tiers.open_body("Write the lexer");
    context.pass().unwrap();
    assert_eq!(tiers.assignee(2), "zeus-brisk-birch");
    let windows = context
        .host
        .opened()
        .into_iter()
        .filter(|open| window_of(&open.pane.id, "zeus"))
        .count();
    assert_eq!(windows, 2, "a session of its own waits for no window");
    assert_eq!(last_launch(&context).1, None);
    context.exit("zeus-amber-pine");
    context.pass().unwrap();
    assert_eq!(
        tiers.task(2).task.state,
        "working",
        "the old exit lands on the old session only"
    );
    held_to(
        context.close(),
        SUITES,
        "opens the next task's session while the old window is still closing",
    );
}

#[test]
fn never_closes_a_coordinator_the_chief_keeps_its_window_after_its_own_task() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    context.create_task(
        project.id,
        NewTask {
            from: "human".to_owned(),
            to: Some("chief".to_owned()),
            body: "Plan the week".to_owned(),
            ..NewTask::default()
        },
    );
    context.pass().unwrap();
    context.pass().unwrap();
    context.adapter.answer("chief", "Planned.");
    context
        .ledger
        .borrow_mut()
        .record_result(project.id, 1, "Planned.")
        .unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project.id, 1).task.state, "done");
    assert!(context.host.killed().is_empty());
    assert_ne!(
        context.dispatcher.pane(context.id(project.id, "chief")),
        None
    );
    held_to(
        context.close(),
        SUITES,
        "never closes a coordinator: the chief keeps its window after its own task",
    );
}

#[test]
fn reopens_a_finished_task_on_its_own_session_resumed_with_the_follow_up_and_nothing_else() {
    let context = Context::new();
    let tiers = finished(&context);
    let native = native_of(&context, tiers.id("zeus-amber-pine"));
    context
        .ledger
        .borrow_mut()
        .reopen_task(tiers.project.id, 1, "chief", "Handle empty input too")
        .unwrap();
    context.pass().unwrap();
    assert_eq!(
        last_launch(&context),
        ("zeus-amber-pine".to_owned(), native),
        "the same window comes back on its own conversation"
    );
    assert_match(
        &last_message(&context),
        r"^\[ConsensFlow m-\d+ · T-1 · task from @chief\]\nHandle empty input too$",
    );
    context.pass().unwrap();
    assert_eq!(tiers.task(1).task.state, "working");
    held_to(
        context.close(),
        SUITES,
        "reopens a finished task on its own session, resumed with the follow-up and nothing else",
    );
}

#[test]
fn continues_a_finished_tasks_session_with_after_the_same_window_comes_back_on_its_conversation() {
    let context = Context::new();
    // The host proves each window's program gone, as the app's does: the follow-up, another
    // task, goes on with the session's conversation (`ownership`).
    context.host.exits_showing(Some(0), None, None);
    let tiers = finished(&context);
    let native = native_of(&context, tiers.id("zeus-amber-pine"));
    context.accept_if_done(tiers.project.id, 1);
    context.create_task(
        tiers.project.id,
        NewTask {
            from: "chief".to_owned(),
            after: Some(1),
            body: "Now the lexer, in the same style".to_owned(),
            ..NewTask::default()
        },
    );
    context.pass().unwrap();
    assert_eq!(
        last_launch(&context),
        ("zeus-amber-pine".to_owned(), native),
        "the session that did T-1, on its own conversation"
    );
    assert_match(
        &last_message(&context),
        r"^\[ConsensFlow m-\d+ · T-2 · task from @chief\]\nNow the lexer, in the same style$",
    );
    context.pass().unwrap();
    assert_eq!(tiers.task(2).task.state, "working");
    context.adapter.answer("zeus-amber-pine", "Lexer done");
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(tiers.task(2).task.state, "done");
    assert_eq!(
        context.host.killed().len(),
        2,
        "the window closed after each task"
    );
    held_to(
        context.close(),
        SUITES,
        "continues a finished task's session with --after: the same window comes back on its conversation",
    );
}

#[test]
fn a_closed_session_retires_after_its_last_finished_card_is_deleted_and_can_continue() {
    let context = Context::new();
    let tiers = finished(&context);
    let project = tiers.project.id;
    let handle = tiers.assignee(1);
    let id = tiers.id(&handle);
    let before = context
        .ledger
        .borrow()
        .current_conversation(id)
        .unwrap()
        .unwrap()
        .id;
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    context.pass().unwrap();
    assert!(
        tiers.participant(&handle).is_some(),
        "accepted card keeps the session"
    );
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[1])
        .unwrap();
    context.pass().unwrap();
    assert!(
        tiers.participant(&handle).is_none(),
        "deleting the last card retires the closed session"
    );
    assert_eq!(
        context
            .ledger
            .borrow()
            .current_conversation(id)
            .unwrap()
            .unwrap()
            .id,
        before
    );
    context.create_task(
        project,
        NewTask {
            from: "chief".to_owned(),
            after: Some(1),
            body: "Continue".to_owned(),
            ..NewTask::default()
        },
    );
    assert!(
        tiers.participant(&handle).is_some(),
        "follow-up brings it back"
    );
}

#[test]
fn deleting_the_last_card_keeps_an_open_window_until_it_exits() {
    let context = Context::new();
    let tiers = finished(&context);
    let project = tiers.project.id;
    let handle = tiers.assignee(1);
    let id = tiers.id(&handle);
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    context.open_window(project, &handle).unwrap();
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[1])
        .unwrap();
    context.pass().unwrap();
    assert!(tiers.participant(&handle).is_some());
    assert!(context.dispatcher.pane(id).is_some());
    context.exit(&handle);
    assert!(
        tiers.participant(&handle).is_none(),
        "exit of its last window retires it without waiting for another pass"
    );
}

fn retirement_review_start(context: &Context) -> (i64, String, i64) {
    context.host.exits_showing(Some(0), None, None);
    let project = context.with_tiers(&["zeus"]).id;
    context.pool_task(project, "worker", "Work");
    for _ in 0..2 {
        context.pass().unwrap();
    }
    let task = context.task(project, 1).task;
    assert_eq!(task.state, "working");
    let handle = task.assignee.unwrap();
    let id = context.id(project, &handle);
    context.open_window(project, &handle).unwrap();
    context.adapter.answer(&handle, "Result 1");
    for _ in 0..2 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 1).task.state, "done");
    (project, handle, id)
}

fn retirement_review_visible(context: &Context, project: i64, id: i64) -> bool {
    context
        .project(project)
        .participants
        .iter()
        .any(|p| p.id == id)
}

#[test]
fn retirement_review_waits_for_an_older_generations_pending_kill() {
    let context = Context::new();
    let (project, handle, id) = retirement_review_start(&context);
    let first = context.host.last(&handle).unwrap().pane;
    let kill = cf_engine::testing::Gate::default();
    *context.host.hold_kill.borrow_mut() = Some((first.generation, kill.clone()));
    let ending = context.begin_end_session(project, &handle);
    context.settle();
    assert!(!retirement_review_visible(&context, project, id));
    context
        .ledger
        .borrow_mut()
        .reopen_task(project, 1, "chief", "Continue")
        .unwrap();
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let second = context.host.last(&handle).unwrap().pane;
    assert_ne!(first, second);
    context.open_window(project, &handle).unwrap();
    context.adapter.answer(&handle, "Result 2");
    for _ in 0..2 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 1).task.state, "done");
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[1])
        .unwrap();
    context.pass().unwrap();
    assert!(retirement_review_visible(&context, project, id));
    assert!(!context.host.killed().contains(&first));
    context.exit(&handle);
    let kept_while_old_kill_waited = retirement_review_visible(&context, project, id);
    kill.open();
    context.finish(ending).unwrap();
    context.settle();
    context.pass().unwrap();
    assert!(
        kept_while_old_kill_waited,
        "an older generation still has a kill in flight"
    );
    assert!(
        !retirement_review_visible(&context, project, id),
        "retire after every generation settles"
    );
}

fn retirement_leaving_edge(via_pass: bool, missing_exit: bool) {
    let context = Context::new();
    let (project, handle, id) = retirement_review_start(&context);
    let first = context.host.last(&handle).unwrap().pane;
    let kill = cf_engine::testing::Gate::default();
    *context.host.hold_kill.borrow_mut() = Some((first.generation, kill.clone()));
    let ending = context.begin_end_session(project, &handle);
    context.settle();
    context
        .ledger
        .borrow_mut()
        .reopen_task(project, 1, "chief", "Continue")
        .unwrap();
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let second = context.host.last(&handle).unwrap().pane;
    assert_ne!(first, second);
    context.open_window(project, &handle).unwrap();
    context.adapter.answer(&handle, "Result 2");
    for _ in 0..2 {
        context.pass().unwrap();
    }
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    context.host.hold_exits.set(true);
    if !missing_exit {
        let host = context.host.clone();
        let pane = first.clone();
        context.run(async move {
            host.exited(pane).await;
        });
    }
    if via_pass {
        context.exit(&handle);
        context
            .ledger
            .borrow_mut()
            .delete_tasks(project, &[1])
            .unwrap();
        context.pass().unwrap();
    } else {
        context
            .ledger
            .borrow_mut()
            .delete_tasks(project, &[1])
            .unwrap();
        context.pass().unwrap();
        context.exit(&handle);
    }
    assert!(
        retirement_review_visible(&context, project, id),
        "old kill is still in flight"
    );
    assert_eq!(context.dispatcher.leaving_count(), 1);
    kill.open();
    context.finish(ending).unwrap();
    context.settle();
    if missing_exit {
        context.advance(29_999);
        context.pass().unwrap();
        assert!(
            retirement_review_visible(&context, project, id),
            "exit grace still running"
        );
        context.advance(1);
    }
    context.pass().unwrap();
    assert!(
        !retirement_review_visible(&context, project, id),
        "retire after older generation settles"
    );
    assert_eq!(
        context.dispatcher.leaving_count(),
        0,
        "settled records must be released"
    );
}

#[test]
fn retirement_leaving_exit_before_kill_then_newer_exit() {
    retirement_leaving_edge(false, false);
}

#[test]
fn retirement_leaving_exit_before_kill_then_pass() {
    retirement_leaving_edge(true, false);
}

#[test]
fn retirement_leaving_missing_exit_times_out() {
    retirement_leaving_edge(false, true);
}

fn retirement_review_followups(via_pass: bool) {
    let context = Context::new();
    let (project, handle, id) = retirement_review_start(&context);
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    if via_pass {
        context.exit(&handle);
        assert!(retirement_review_visible(&context, project, id));
    }
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[1])
        .unwrap();
    if via_pass {
        context.pass().unwrap();
    } else {
        context.exit(&handle);
    }
    assert!(!retirement_review_visible(&context, project, id));
    context.create_task(
        project,
        NewTask {
            from: "chief".into(),
            after: Some(1),
            body: "Continue".into(),
            ..NewTask::default()
        },
    );
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 2).task.state, "working");
    context.adapter.answer(&handle, "Result 2");
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 2).task.state, "done");
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 2, "chief")
        .unwrap();
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[2])
        .unwrap();
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let old_pin_kept_the_window = context.dispatcher.pane(id).is_some();
    context.create_task(
        project,
        NewTask {
            from: "chief".into(),
            after: Some(2),
            body: "Third task".into(),
            ..NewTask::default()
        },
    );
    for _ in 0..5 {
        context.pass().unwrap();
    }
    let state = context.task(project, 3).task.state;
    assert!(
        !old_pin_kept_the_window,
        "the first follow-up window must close"
    );
    assert_eq!(state, "working", "the second follow-up must not stall");
}

#[test]
fn retirement_review_exit_drops_show_pin_before_two_follow_ups() {
    retirement_review_followups(false);
}

#[test]
fn retirement_review_pass_drops_show_pin_before_two_follow_ups() {
    retirement_review_followups(true);
}

#[test]
fn retirement_review_keeps_the_late_exit_proof_for_a_follow_up() {
    let context = Context::new();
    let (project, handle, id) = retirement_review_start(&context);
    let pane = context.host.last(&handle).unwrap().pane;
    let conversation = context
        .ledger
        .borrow()
        .current_conversation(id)
        .unwrap()
        .unwrap()
        .id;
    context
        .ledger
        .borrow_mut()
        .accept_task(project, 1, "chief")
        .unwrap();
    context
        .ledger
        .borrow_mut()
        .delete_tasks(project, &[1])
        .unwrap();
    context.host.hold_exits.set(true);
    context.close_project(project).unwrap();
    context.pass().unwrap();
    assert!(!retirement_review_visible(&context, project, id));
    context
        .ledger
        .borrow_mut()
        .set_program_gone(conversation, false)
        .unwrap();
    context.host.hold_exits.set(false);
    let host = std::rc::Rc::clone(&context.host);
    context.run(async move { host.exited(pane).await });
    assert!(
        context.ledger.borrow().program_gone(conversation).unwrap(),
        "the late host proof reaches the kept conversation"
    );
    context.resume_project(project).unwrap();
    context.create_task(
        project,
        NewTask {
            from: "chief".into(),
            after: Some(1),
            body: "Continue".into(),
            ..NewTask::default()
        },
    );
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 2).task.state, "working");
    assert_eq!(
        context
            .ledger
            .borrow()
            .current_conversation(id)
            .unwrap()
            .unwrap()
            .id,
        conversation
    );
}
