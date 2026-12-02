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

/// A task `from` gives for a standard worker, still open; a lead's goes under a feature of
/// its own, which a lead's task that changes files must.
fn open_for(w: &mut World, from: &str) -> i64 {
    let feature = from.starts_with("lead-").then(|| feature_of(w, from));
    w.ledger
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
        .number
}

/// The feature `lead` has, opened where it has none yet, with no copy.
fn feature_of(w: &mut World, lead: &str) -> i64 {
    let open: Option<i64> = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT t.number FROM feature f JOIN task t ON t.id = f.task_id
               JOIN participant p ON p.id = t.assignee_id WHERE p.handle = ?",
            [lead],
            |row| row.get(0),
        )
        .ok();
    open.unwrap_or_else(|| {
        w.ledger
            .open_feature(
                w.project,
                &cf_ledger::NewFeature {
                    owner: lead.into(),
                    requester: lead.into(),
                    brief: "The pages".into(),
                    // Who decides is asked here, not git: no copy, so its tasks are accepted
                    // on today's route (a copy's accept is step 19's, `features/accept.rs`).
                    no_copy_because: Some(
                        "this project's folder is no git repository's root".into(),
                    ),
                    ..cf_ledger::NewFeature::default()
                },
            )
            .expect("its feature")
            .number
    })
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

/// What a refused move must leave as it was: the task's thread, and how many messages and events
/// the ledger holds.
fn as_it_was(w: &mut World, task: i64) -> (String, i64, i64) {
    let thread = format!("{:?}", w.ledger.task(w.project, task).expect("a read"));
    let counts = std::cell::Cell::new((0, 0));
    w.edit(|db| {
        let count = |table: &str| {
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("a count")
        };
        counts.set((count("message"), count("event")));
    });
    let (messages, events) = counts.get();
    (thread, messages, events)
}

/// The words of a refused decision on `task`, which `author` added and `decider` decides.
fn not_yours(task: i64, author: &str, decider: &str, verb: &str) -> (String, String) {
    (
        NOT_YOURS.to_owned(),
        format!("T-{task} was added by @{author}: only @{decider} may {verb} it"),
    )
}

/// The session a task was given to.
fn session_of(w: &World, task: i64) -> String {
    w.ledger
        .task(w.project, task)
        .expect("a read")
        .expect("the task")
        .task
        .assignee
        .expect("a session")
}

/// A window's urgent question (a pause with words) to `task`'s window.
fn pauses_with_words(
    w: &mut World,
    from: &str,
    task: i64,
) -> Result<cf_ledger::MessageView, LedgerError> {
    let window = session_of(w, task);
    w.ledger.ask(
        w.project,
        &cf_ledger::NewQuestion {
            from: Some(from.into()),
            to: window,
            body: Some("Stop: the grammar changed".into()),
            task: Some(task),
            urgent: true,
            ..cf_ledger::NewQuestion::default()
        },
    )
}

/// Each decision of the leads contracts' §5 Decide row, by a sibling lead and by the chief on a
/// lead's task: refused in the exact words, the task, its messages and the events as they were.
#[test]
fn a_sibling_lead_and_the_chief_are_refused_every_decision_on_a_lead_s_task_and_nothing_is_written()
{
    let mut w = world();
    let lead = a_lead(&mut w);
    let sibling = a_lead(&mut w);
    let project = w.project;
    for other in [sibling.as_str(), "chief"] {
        let open = open_for(&mut w, &lead);
        let working = at_work(&mut w, &lead);
        let paused = at_work(&mut w, &lead);
        w.ledger
            .pause_task(project, paused, Some(&lead), None)
            .expect("its lead pauses it");
        let finished = done(&mut w, &lead);
        let failed = at_work(&mut w, &lead);
        w.ledger
            .fail_task(project, failed, "its window went")
            .expect("it fails");
        let edit = TaskEdit {
            body: Some("Other words".into()),
            ..TaskEdit::default()
        };
        type Move<'a> = Box<dyn Fn(&mut World) -> Result<(), LedgerError> + 'a>;
        let moves: Vec<(i64, &str, Move)> = vec![
            (
                open,
                "edit",
                Box::new(|w: &mut World| {
                    w.ledger
                        .edit_task_with(project, open, other, &edit)
                        .map(drop)
                }),
            ),
            (
                open,
                "edit",
                Box::new(|w: &mut World| {
                    w.ledger.retitle_task(project, open, other, "New").map(drop)
                }),
            ),
            (
                open,
                "tell",
                Box::new(|w: &mut World| {
                    w.ledger
                        .tell_open(project, open, other, "Also this")
                        .map(drop)
                }),
            ),
            (
                open,
                "cancel",
                Box::new(|w: &mut World| w.ledger.cancel_task(project, open, other).map(drop)),
            ),
            (
                open,
                "cancel",
                Box::new(|w: &mut World| {
                    w.ledger
                        .decide_tasks(project, &[open], other, "cancel", "")
                        .map(drop)
                }),
            ),
            (
                working,
                "pause",
                Box::new(|w: &mut World| {
                    w.ledger
                        .pause_task(project, working, Some(other), None)
                        .map(drop)
                }),
            ),
            (
                working,
                "pause",
                Box::new(|w: &mut World| pauses_with_words(w, other, working).map(drop)),
            ),
            (
                working,
                "tell",
                Box::new(|w: &mut World| {
                    w.ledger
                        .tell_queued(project, working, other, "Careful")
                        .map(drop)
                }),
            ),
            (
                working,
                "finish",
                Box::new(|w: &mut World| {
                    w.ledger
                        .record_finished_by(project, working, other, "What it said", (0, 0))
                        .map(drop)
                }),
            ),
            (
                paused,
                "resume",
                Box::new(|w: &mut World| {
                    w.ledger
                        .resume_task(project, paused, Some(other), "Go on")
                        .map(drop)
                }),
            ),
            (
                paused,
                "pause",
                Box::new(|w: &mut World| pauses_with_words(w, other, paused).map(drop)),
            ),
            (
                finished,
                "accept",
                Box::new(|w: &mut World| w.ledger.accept_task(project, finished, other).map(drop)),
            ),
            (
                finished,
                "accept",
                Box::new(|w: &mut World| {
                    w.ledger
                        .decide_tasks(project, &[finished], other, "accept", "")
                        .map(drop)
                }),
            ),
            (
                finished,
                "reopen",
                Box::new(|w: &mut World| {
                    w.ledger
                        .reopen_task(project, finished, other, "Again")
                        .map(drop)
                }),
            ),
            (
                failed,
                "accept",
                Box::new(|w: &mut World| {
                    w.ledger
                        .accept_failed_task(project, failed, other, "I checked the files")
                        .map(drop)
                }),
            ),
            (
                failed,
                "accept",
                Box::new(|w: &mut World| {
                    w.ledger
                        .decide_tasks(project, &[failed], other, "accept", "I checked the files")
                        .map(drop)
                }),
            ),
        ];
        for (task, verb, decide) in &moves {
            let before = as_it_was(&mut w, *task);
            assert_eq!(
                refused(decide(&mut w)),
                not_yours(*task, &lead, &lead, verb),
                "{other} {verb}s T-{task}"
            );
            assert_eq!(
                as_it_was(&mut w, *task),
                before,
                "{other} {verb}s T-{task}: nothing written"
            );
        }
    }
}

/// A pause with words on a task paused already takes its pause over without a pause's own
/// check: the check holds on that branch too (T-2451's finding 2), so a project-close pause is
/// never taken from its Resume by a coordinator that does not decide the task.
#[test]
fn a_pause_with_words_on_a_paused_task_is_the_decider_s_alone_and_a_close_s_pause_stays_the_resume_s(
) {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;
    let task = at_work(&mut w, &lead);
    w.ledger
        .set_project_state(project, "suspended")
        .expect("closed");
    w.ledger
        .pause_with_project(project, task, "ConsensFlow closed")
        .expect("paused with the project");
    let before = as_it_was(&mut w, task);
    assert_eq!(
        refused(pauses_with_words(&mut w, "chief", task)),
        not_yours(task, &lead, &lead, "pause")
    );
    assert_eq!(
        as_it_was(&mut w, task),
        before,
        "no question, the pause still the Resume's"
    );
    pauses_with_words(&mut w, &lead, task).expect("its lead's words take its pause over");
}

/// A member's pause and its tell are its own only for the task its window holds (T-2451's
/// finding 1): never an unassigned task, nor another member's.
#[test]
fn a_member_pauses_and_tells_only_the_task_its_own_window_holds() {
    let mut w = world();
    let project = w.project;
    let unassigned = open_for(&mut w, "chief");
    let others = at_work(&mut w, "chief");
    let others_window = session_of(&w, others);
    let mine = w.give("diana", "Lexer").task.number;
    for (task, by) in [
        (unassigned, "diana"),
        (others, "diana"),
        (mine, others_window.as_str()),
    ] {
        let before = as_it_was(&mut w, task);
        let (code, _) = refused(w.ledger.pause_task(project, task, Some(by), None));
        assert_eq!(code, "not-yours", "{by} pauses T-{task}");
        let (code, _) = refused(
            w.ledger
                .tell_queued(project, task, by, "Keep the old tests"),
        );
        assert_eq!(code, "not-yours", "{by} tells T-{task}");
        assert_eq!(as_it_was(&mut w, task), before, "{by} on T-{task}");
    }
    w.ledger
        .tell_queued(project, others, &others_window, "Keep the old tests")
        .expect("its own window's words");
    w.ledger
        .tell_queued(project, others, "zeus", "And the new ones")
        .expect("its member's words to its own session's window");
}

/// The window entry of `cf task done` takes a window's id alone: the person's row is no window
/// and no assignee (T-2451's finding 3).
#[test]
fn cf_task_done_by_the_person_s_row_is_refused_in_the_write() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let task = at_work(&mut w, &lead);
    let human = w.id("human");
    let before = as_it_was(&mut w, task);
    let (code, words) = refused(w.ledger.record_result_by(w.project, task, human, "Done"));
    assert_eq!(code, "not-yours");
    assert_eq!(
        words,
        format!("T-{task} is assigned to @{}", session_of(&w, task))
    );
    assert_eq!(as_it_was(&mut w, task), before);
}

/// A decision a lead sent before its removal landed is refused `lead-removed` in the write, as
/// its `cf task done` is (T-2451's finding 4; the contracts, section 3).
#[test]
fn a_removed_lead_s_decision_on_its_way_is_refused_as_removed() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;
    let open = open_for(&mut w, &lead);
    let working = at_work(&mut w, &lead);
    let finished = done(&mut w, &lead);
    let gone = w.id(&lead);
    w.edit(|db| {
        db.execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [gone],
        )
        .expect("the lead is removed");
    });
    let removed = ("lead-removed".to_owned(), format!("@{lead} was removed"));
    let results: Vec<(&str, Result<(), LedgerError>)> = vec![
        (
            "accept",
            w.ledger.accept_task(project, finished, &lead).map(drop),
        ),
        (
            "reopen",
            w.ledger
                .reopen_task(project, finished, &lead, "Again")
                .map(drop),
        ),
        (
            "cancel",
            w.ledger.cancel_task(project, open, &lead).map(drop),
        ),
        (
            "edit",
            w.ledger.retitle_task(project, open, &lead, "New").map(drop),
        ),
        (
            "pause",
            w.ledger
                .pause_task(project, working, Some(&lead), None)
                .map(drop),
        ),
        (
            "tell",
            w.ledger
                .tell_queued(project, working, &lead, "Careful")
                .map(drop),
        ),
        (
            "finish",
            w.ledger
                .record_finished_by(project, working, &lead, "Said", (0, 0))
                .map(drop),
        ),
        (
            "bulk",
            w.ledger
                .decide_tasks(project, &[finished], &lead, "accept", "")
                .map(drop),
        ),
        (
            "done",
            w.ledger
                .record_result_by(project, working, gone, "Done")
                .map(drop),
        ),
    ];
    for (verb, result) in results {
        assert_eq!(refused(result), removed, "{verb}");
    }
}

/// A refused bulk decision names the first foreign task as it was named, in the ordinary
/// words, whatever order the batch would cancel in (T-2451's finding 5).
#[test]
fn a_refused_bulk_decision_names_the_first_foreign_task_as_named_in_the_ordinary_words() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let project = w.project;
    let blocker = open_for(&mut w, &lead);
    let feature = Some(feature_of(&mut w, &lead));
    let waiter = w
        .ledger
        .create_task(
            project,
            &NewTask {
                feature,
                from: lead.clone(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "After the parser".into(),
                needs: vec![u64::try_from(blocker).expect("a number")],
                ..NewTask::default()
            },
        )
        .expect("a waiter")
        .task
        .number;
    let mine = open_for(&mut w, "chief");
    for (numbers, first) in [
        (vec![blocker, waiter], blocker),
        (vec![mine, waiter, blocker], waiter),
    ] {
        assert_eq!(
            refused(
                w.ledger
                    .decide_tasks(project, &numbers, "chief", "cancel", "")
            ),
            not_yours(first, &lead, &lead, "cancel"),
            "{numbers:?}"
        );
    }
    assert_eq!(
        (w.state(blocker), w.state(waiter), w.state(mine)),
        ("open".to_owned(), "open".to_owned(), "open".to_owned())
    );
}

/// A task whose requester moved to the chief keeps its author for the refusal's words: the
/// lead that added it no longer decides it, nor does a sibling; the chief does.
#[test]
fn a_task_moved_to_the_chief_names_its_author_and_is_the_chief_s_to_decide() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let sibling = a_lead(&mut w);
    let task = done(&mut w, &lead);
    let (author, chief) = (w.id(&lead), w.id("chief"));
    w.edit(|db| {
        db.execute(
            "UPDATE task SET requester_id = ?, added_by_id = ? WHERE number = ?",
            [chief, author, task],
        )
        .expect("the task moves to the chief");
    });
    for other in [lead.as_str(), sibling.as_str()] {
        assert_eq!(
            refused(w.ledger.accept_task(w.project, task, other)),
            not_yours(task, &lead, "chief", "accept"),
            "{other}"
        );
    }
    w.ledger
        .accept_task(w.project, task, "chief")
        .expect("the chief decides it now");
    assert_eq!(w.state(task), "accepted");
}

/// The gate's decline is the person's: a lead's brief held at the gate and declined cancels the
/// lead's task, as the chief's does (the leads design, section 1, point 2).
#[test]
fn the_person_s_decline_at_the_gate_cancels_a_lead_s_task() {
    let mut w = super::fixture::gated_world();
    let lead = a_lead(&mut w);
    let created = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                from: lead.clone(),
                to: Some("zeus".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .expect("a task");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    assert_eq!(w.message(brief).state, "gated");
    w.ledger
        .decline_message(brief, "human")
        .expect("the person declines it");
    assert_eq!(w.state(task), "cancelled");
}

/// The same sixteen decisions by the lead that gave the task: each passes, on a task of its own
/// made in that state (T-2465's finding on 3.7: a refusal of the owner went unseen).
#[test]
fn the_lead_that_gave_a_task_makes_every_decision_on_it() {
    type Move = fn(&mut World, &str, i64) -> Result<(), LedgerError>;
    let moves: [(&str, &str, Move); 16] = [
        ("open", "edit", |w, by, t| {
            let edit = TaskEdit {
                body: Some("Other words".into()),
                ..TaskEdit::default()
            };
            w.ledger.edit_task_with(w.project, t, by, &edit).map(drop)
        }),
        ("open", "retitle", |w, by, t| {
            w.ledger.retitle_task(w.project, t, by, "New").map(drop)
        }),
        ("open", "tell open", |w, by, t| {
            w.ledger.tell_open(w.project, t, by, "Also this").map(drop)
        }),
        ("open", "cancel", |w, by, t| {
            w.ledger.cancel_task(w.project, t, by).map(drop)
        }),
        ("open", "bulk cancel", |w, by, t| {
            w.ledger
                .decide_tasks(w.project, &[t], by, "cancel", "")
                .map(drop)
        }),
        ("working", "pause", |w, by, t| {
            w.ledger.pause_task(w.project, t, Some(by), None).map(drop)
        }),
        ("working", "pause with words", |w, by, t| {
            pauses_with_words(w, by, t).map(drop)
        }),
        ("working", "tell", |w, by, t| {
            w.ledger.tell_queued(w.project, t, by, "Careful").map(drop)
        }),
        ("working", "finish", |w, by, t| {
            w.ledger
                .record_finished_by(w.project, t, by, "What it said", (0, 0))
                .map(drop)
        }),
        ("paused", "resume", |w, by, t| {
            w.ledger
                .resume_task(w.project, t, Some(by), "Go on")
                .map(drop)
        }),
        ("paused", "pause with words", |w, by, t| {
            pauses_with_words(w, by, t).map(drop)
        }),
        ("done", "accept", |w, by, t| {
            w.ledger.accept_task(w.project, t, by).map(drop)
        }),
        ("done", "bulk accept", |w, by, t| {
            w.ledger
                .decide_tasks(w.project, &[t], by, "accept", "")
                .map(drop)
        }),
        ("done", "reopen", |w, by, t| {
            w.ledger.reopen_task(w.project, t, by, "Again").map(drop)
        }),
        ("failed", "accept", |w, by, t| {
            w.ledger
                .accept_failed_task(w.project, t, by, "I checked the files")
                .map(drop)
        }),
        ("failed", "bulk accept", |w, by, t| {
            w.ledger
                .decide_tasks(w.project, &[t], by, "accept", "I checked the files")
                .map(drop)
        }),
    ];
    for (state, verb, decide) in moves {
        let mut w = world();
        let lead = a_lead(&mut w);
        let project = w.project;
        let task = match state {
            "open" => open_for(&mut w, &lead),
            "working" => at_work(&mut w, &lead),
            "paused" => {
                let task = at_work(&mut w, &lead);
                w.ledger
                    .pause_task(project, task, Some(&lead), None)
                    .expect("its lead pauses it");
                task
            }
            "done" => done(&mut w, &lead),
            _ => {
                let task = at_work(&mut w, &lead);
                w.ledger
                    .fail_task(project, task, "its window went")
                    .expect("it fails");
                task
            }
        };
        let before = as_it_was(&mut w, task);
        decide(&mut w, &lead, task)
            .unwrap_or_else(|error| panic!("its lead's {verb} on a {state} task: {error}"));
        assert_ne!(
            as_it_was(&mut w, task),
            before,
            "its lead's {verb} wrote something"
        );
    }
}
