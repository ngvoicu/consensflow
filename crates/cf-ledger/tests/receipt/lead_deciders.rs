//! Who decides a task, and who gives it (the leads design, step 3): a task's decider is its
//! requester where that is a coordinator still in the project, and otherwise the chief; only a
//! window is held to it, in the write; the person and ConsensFlow itself are never refused. A
//! lead is made through the ledger's own private `add_lead`: no route makes one yet.

use super::fixture::{world, World};
use cf_ledger::{LedgerError, NewLead, NewTask, TaskEdit};

fn a_lead(w: &mut World) -> String {
    w.ledger
        .add_lead(
            w.project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the pages".into(),
                own_hands: false,
            },
        )
        .expect("a lead")
        .handle
}

/// A task `from` gives for a standard worker, still open.
fn open_for(w: &mut World, from: &str) -> i64 {
    w.ledger
        .create_task(
            w.project,
            &NewTask {
                from: from.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .expect("a task for the tier")
        .task
        .number
}

/// A task `from` gave, at work in zeus with its brief delivered.
fn at_work(w: &mut World, from: &str) -> i64 {
    let task = open_for(w, from);
    let moved = w.assign(task, "zeus");
    w.deliver(moved.message.expect("its brief").id);
    task
}

/// A task `from` gave, whose window answered it: done, its result waiting for a decision.
fn done(w: &mut World, from: &str) -> i64 {
    let task = at_work(w, from);
    w.ledger
        .record_result(w.project, task, "It is done")
        .expect("the window finishes it");
    task
}

fn refused(result: Result<impl std::fmt::Debug, LedgerError>) -> (String, String) {
    let error = result.expect_err("the move is refused");
    (
        error.code().expect("a refusal").to_owned(),
        error.to_string(),
    )
}

const NOT_YOURS: &str = "not-yours-to-decide";

#[test]
fn only_the_lead_that_gave_a_task_accepts_its_result_and_the_chief_has_no_override() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let task = done(&mut w, &lead);
    let (code, words) = refused(w.ledger.accept_task(w.project, task, "chief"));
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!(
            "T-{task} was added by @{lead}: only @{lead} may accept it"
        )),
        "{words}"
    );
    assert_eq!(w.state(task), "done", "the task is as it was");
    w.ledger
        .accept_task(w.project, task, &lead)
        .expect("the lead that gave it accepts it");
    assert_eq!(w.state(task), "accepted");
}

#[test]
fn a_lead_does_not_decide_the_chief_s_task_nor_the_human_s() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chiefs = done(&mut w, "chief");
    let (code, words) = refused(w.ledger.accept_task(w.project, chiefs, &lead));
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!(
            "T-{chiefs} was added by @chief: only @chief may accept it"
        )),
        "{words}"
    );
    let humans = open_for(&mut w, "human");
    let (code, words) = refused(w.ledger.cancel_task(w.project, humans, &lead));
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!(
            "T-{humans} was added by @human: only @chief may cancel it"
        )),
        "{words}"
    );
    assert_eq!(w.state(humans), "open");
    w.ledger
        .cancel_task(w.project, humans, "chief")
        .expect("the chief decides the human's task");
}

#[test]
fn each_move_of_a_decider_is_refused_to_a_window_that_is_not_one_and_leaves_the_task_as_it_was() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;

    // Open: edit, retitle, tell, cancel.
    let open = open_for(&mut w, &lead);
    let edit = TaskEdit {
        body: Some("Other words".into()),
        ..TaskEdit::default()
    };
    for (verb, result) in [
        (
            "edit",
            w.ledger
                .edit_task_with(project, open, "chief", &edit)
                .map(drop),
        ),
        (
            "edit",
            w.ledger
                .retitle_task(project, open, "chief", "New")
                .map(drop),
        ),
        (
            "tell",
            w.ledger
                .tell_open(project, open, "chief", "Also this")
                .map(drop),
        ),
        (
            "cancel",
            w.ledger.cancel_task(project, open, "chief").map(drop),
        ),
    ] {
        let (code, words) = refused(result);
        assert_eq!(code, NOT_YOURS, "{verb}");
        assert!(
            words.contains(&format!("only @{lead} may {verb} it")),
            "{verb}: {words}"
        );
    }
    assert_eq!(w.state(open), "open");

    // At work: pause, tell, then paused: resume.
    let working = at_work(&mut w, &lead);
    let (code, words) = refused(w.ledger.pause_task(project, working, Some("chief"), None));
    assert_eq!(code, NOT_YOURS);
    assert!(words.contains("may pause it"), "{words}");
    let (code, _) = refused(w.ledger.tell_queued(project, working, "chief", "Careful"));
    assert_eq!(code, NOT_YOURS);
    assert_eq!(w.state(working), "working");
    w.ledger
        .pause_task(project, working, Some(&lead), None)
        .expect("its lead pauses it");
    let (code, words) = refused(w.ledger.resume_task(project, working, Some("chief"), "Go"));
    assert_eq!(code, NOT_YOURS);
    assert!(words.contains("may resume it"), "{words}");
    assert_eq!(w.state(working), "paused");
    w.ledger
        .resume_task(project, working, Some(&lead), "Go on")
        .expect("its lead resumes it");

    // Done: reopen.
    let finished = done(&mut w, &lead);
    let (code, words) = refused(w.ledger.reopen_task(project, finished, "chief", "Again"));
    assert_eq!(code, NOT_YOURS);
    assert!(words.contains("may reopen it"), "{words}");
    assert_eq!(w.state(finished), "done");
}

#[test]
fn a_bulk_decision_with_a_task_of_another_writes_nothing() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let mine = open_for(&mut w, "chief");
    let theirs = open_for(&mut w, &lead);
    let (code, words) =
        refused(
            w.ledger
                .decide_tasks(w.project, &[mine, theirs], "chief", "cancel", ""),
        );
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!("T-{theirs} was added by @{lead}")),
        "{words}"
    );
    assert_eq!(
        (w.state(mine), w.state(theirs)),
        ("open".to_owned(), "open".to_owned()),
        "all or none"
    );
}

#[test]
fn the_person_and_consensflow_are_never_refused_on_a_lead_s_task() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;
    let task = at_work(&mut w, &lead);
    // The person pauses and resumes from the page; ConsensFlow pauses and resumes in its own name.
    w.ledger
        .pause_task(project, task, Some("human"), None)
        .expect("the person pauses it");
    w.ledger
        .resume_task(project, task, Some("human"), "Go on")
        .expect("the person resumes it");
    w.ledger
        .pause_task(project, task, None, Some("its window went"))
        .expect("ConsensFlow pauses it");
    w.ledger
        .resume_task(project, task, None, "Go on")
        .expect("ConsensFlow resumes it");
    w.ledger
        .cancel_task(project, task, "human")
        .expect("the person cancels it");
    assert_eq!(w.state(task), "cancelled");
}

#[test]
fn the_chief_decides_the_task_of_a_lead_that_left() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let task = done(&mut w, &lead);
    let gone = w.id(&lead);
    w.edit(|db| {
        db.execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [gone],
        )
        .expect("the lead leaves");
    });
    w.ledger
        .accept_task(w.project, task, "chief")
        .expect("its requester is not in the project: the chief decides");
    assert_eq!(w.state(task), "accepted");
}

#[test]
fn a_member_that_decides_is_refused_in_the_write_too() {
    let mut w = world();
    let task = done(&mut w, "chief");
    let (code, words) = refused(w.ledger.accept_task(w.project, task, "zeus"));
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!(
            "T-{task} was added by @chief: only @chief may accept it"
        )),
        "{words}"
    );
}

#[test]
fn cf_task_done_is_the_assignee_s_alone_and_checked_in_the_write() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let task = at_work(&mut w, &lead);
    let project = w.project;
    let (chief, lead_id) = (w.id("chief"), w.id(&lead));
    let assigned = w
        .ledger
        .task(project, task)
        .expect("the task")
        .expect("it is there")
        .task
        .assignee
        .expect("a session");
    let session = w.id(&assigned);
    for other in [chief, lead_id] {
        let (code, words) = refused(w.ledger.record_result_by(project, task, other, "I did it"));
        assert_eq!(code, "not-yours");
        assert_eq!(words, format!("T-{task} is assigned to @{assigned}"));
    }
    assert_eq!(w.state(task), "working", "nothing moved");
    w.ledger
        .record_result_by(project, task, session, "It is done")
        .expect("its assignee finishes it");
    assert_eq!(w.state(task), "done");
}

#[test]
fn a_window_that_left_between_the_route_and_the_write_does_not_finish_its_task() {
    let mut w = world();
    let task = at_work(&mut w, "chief");
    let project = w.project;
    let session = w.id(&w
        .ledger
        .task(project, task)
        .expect("the task")
        .expect("it is there")
        .task
        .assignee
        .expect("a session"));
    // The assignee is a member's session that was seated; its row leaves while its `done` is on
    // its way.
    w.edit(|db| {
        db.execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [session],
        )
        .expect("the window leaves");
    });
    let (code, _) = refused(
        w.ledger
            .record_result_by(project, task, session, "It is done"),
    );
    assert_eq!(code, "not-yours");
    assert_eq!(w.state(task), "working");
}

#[test]
fn a_finish_at_a_word_is_the_decider_s_and_the_person_s() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;
    let task = at_work(&mut w, &lead);
    let (code, words) =
        refused(
            w.ledger
                .record_finished_by(project, task, "chief", "What it said", (0, 0)),
        );
    assert_eq!(code, NOT_YOURS);
    assert!(
        words.contains(&format!("only @{lead} may finish it")),
        "{words}"
    );
    assert_eq!(w.state(task), "working");
    w.ledger
        .record_finished_by(project, task, "human", "What it said", (0, 0))
        .expect("the person finishes it");
    assert_eq!(w.state(task), "done");
}

#[test]
fn the_human_or_a_coordinator_gives_a_task_and_a_member_does_not() {
    let mut w = world();
    let lead = a_lead(&mut w);
    for from in ["human", "chief", lead.as_str()] {
        let task = open_for(&mut w, from);
        let thread = w
            .ledger
            .task(w.project, task)
            .expect("the task")
            .expect("it is there");
        assert_eq!(thread.task.requester, from);
        assert_eq!(thread.task.added_by, None);
    }
    let (code, _) = refused(w.ledger.create_task(
        w.project,
        &NewTask {
            from: "zeus".into(),
            pool: Some("worker".into()),
            tier: Some("standard".into()),
            body: "A member's".into(),
            ..NewTask::default()
        },
    ));
    assert_eq!(code, "not-a-coordinator");
}
