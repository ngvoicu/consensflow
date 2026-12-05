//! A task's accept into its feature, the ledger's half (leads step 19: D1a's C04b with the
//! target a parameter): the guard that only the bring-in accepts a task with work in a copy,
//! the mark one write opens and one write ends, what the mark keeps out, and a stop's mark told
//! once. Git is the engine's: these cases write what the engine would have read.

use cf_ledger::{AcceptPlan, Brought, Named, NewTask, Seen};

use super::fixture::{refused, world, world_gated, World, LEAD, OTHER};

/// A feature of `LEAD`'s with its copy made, and a worker's task under it whose window has
/// its own copy, made, and whose result is in: the feature's and the task's numbers.
pub(super) fn done_under(world: &mut World) -> (i64, i64) {
    let feature = world.open(LEAD).number;
    let fcopy = world.feature_copy(feature).expect("its copy");
    make(world, fcopy, &format!("cf/T-{feature}"));
    let task = world
        .under(LEAD, "worker", Some(feature))
        .expect("added")
        .task
        .number;
    let session = world.assign(task);
    let copy = work(world, task).expect("its copy");
    make(world, copy, &format!("cf/T-{task}"));
    world.arrives(task);
    world.done(task, &session, "Built").expect("done");
    (feature, task)
}

pub(super) fn make(world: &mut World, copy: i64, branch: &str) {
    world
        .ledger
        .copy_named(
            copy,
            &Named {
                folder: format!("/copies/{branch}"),
                branch: branch.into(),
                base: "b0".into(),
            },
        )
        .expect("named");
    world.ledger.copy_made(copy, &[]).expect("made");
}

pub(super) fn work(world: &World, number: i64) -> Option<i64> {
    world
        .ledger
        .sqlite()
        .query_row(
            "SELECT copy_id FROM task WHERE number = ?",
            [number],
            |row| row.get(0),
        )
        .expect("the task")
}

pub(super) fn mark(world: &World, copy: i64) -> (Option<String>, Option<i64>) {
    world
        .ledger
        .sqlite()
        .query_row(
            "SELECT busy, busy_task FROM copy WHERE id = ?",
            [copy],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the copy")
}

fn state(world: &World, number: i64) -> String {
    world.thread(number).task.state
}

pub(super) fn begin(world: &mut World, number: i64, by: &str) -> cf_ledger::Bring {
    match world
        .ledger
        .begin_accept(world.project, number, by, None)
        .expect("begun")
    {
        AcceptPlan::Bring(bring) => *bring,
        AcceptPlan::Plain => panic!("T-{number} has work to bring in"),
    }
}

fn brought(world: &World, bring: &cf_ledger::Bring, by: &str) -> Brought {
    Brought {
        project: world.project,
        number: bring.number,
        by: by.into(),
        checked: None,
        copy: bring.copy.id,
        result: bring.result,
        head: "h1".into(),
        into: bring
            .into
            .as_ref()
            .and_then(|into| into.branch.clone())
            .unwrap_or_else(|| "main".into()),
    }
}

#[test]
fn only_the_bring_in_accepts_a_task_with_work_in_a_copy_plain_failed_batch_and_plan() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    assert!(world.ledger.needs_bring_in(world.project, task).unwrap());
    let (code, _) = refused(world.ledger.accept_task(world.project, task, LEAD));
    assert_eq!(code, "needs-bring-in");
    let (code, _) = refused(
        world
            .ledger
            .decide_tasks(world.project, &[task], LEAD, "accept", ""),
    );
    assert_eq!(code, "needs-bring-in");
    assert_eq!(state(&world, task), "done");
    // Failed, with the words of what was checked.
    world
        .ledger
        .sqlite()
        .execute("UPDATE task SET state = 'failed' WHERE number = ?", [task])
        .unwrap();
    let (code, _) = refused(world.ledger.accept_failed_task(
        world.project,
        task,
        LEAD,
        "I read it",
    ));
    assert_eq!(code, "needs-bring-in");
    assert_eq!(state(&world, task), "failed");
    assert_eq!(mark(&world, work(&world, task).unwrap()), (None, None));
}

#[test]
fn a_copy_that_brings_nothing_in_and_a_task_with_no_copy_are_accepted_as_today() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    let copy = work(&world, task).unwrap();
    world
        .ledger
        .sqlite()
        .execute("UPDATE copy SET brings_in = 0 WHERE id = ?", [copy])
        .unwrap();
    assert!(!world.ledger.needs_bring_in(world.project, task).unwrap());
    assert_eq!(
        world
            .ledger
            .begin_accept(world.project, task, LEAD, None)
            .unwrap(),
        AcceptPlan::Plain
    );
    assert_eq!(mark(&world, copy), (None, None));
    world.ledger.accept_task(world.project, task, LEAD).unwrap();
    assert_eq!(state(&world, task), "accepted");
}

#[test]
fn begin_accept_refuses_a_wrong_state_a_gated_result_another_decider_and_marks_nothing() {
    let mut world = world_gated(true);
    let feature = world.open(LEAD).number;
    let fcopy = world.feature_copy(feature).unwrap();
    make(&mut world, fcopy, &format!("cf/T-{feature}"));
    let task = world
        .under(LEAD, "worker", Some(feature))
        .unwrap()
        .task
        .number;
    let session = world.assign(task);
    let copy = work(&world, task).unwrap();
    make(&mut world, copy, &format!("cf/T-{task}"));
    // Not done yet.
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "invalid-transition");
    // Its brief waits at the person's gate: the person passes it on.
    let gated: Vec<i64> = world
        .thread(task)
        .messages
        .iter()
        .filter(|message| message.kind == "task" && message.state == "gated")
        .map(|message| message.id)
        .collect();
    for brief in gated {
        world.ledger.approve_message(brief, "human").unwrap();
    }
    world.arrives(task);
    world.done(task, &session, "Built").unwrap();
    // The result waits at the person's gate.
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "result-gated");
    // Another lead, and the chief: not theirs to decide (step 6).
    for by in [OTHER, "chief"] {
        let (code, _) = refused(world.ledger.begin_accept(world.project, task, by, None));
        assert_eq!(code, "not-yours-to-decide", "{by}");
    }
    assert_eq!(mark(&world, copy), (None, None));
}

#[test]
fn begin_accept_refuses_while_another_task_is_in_hand_in_the_copy() {
    let mut world = world();
    let (feature, task) = done_under(&mut world);
    let copy = work(&world, task).unwrap();
    // A reviewer --of the task works in its copy.
    let review = world
        .create(NewTask {
            from: LEAD.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            feature: Some(feature),
            of: Some(task),
            body: "Review it".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    let reviewer = world.assign(review);
    assert_eq!(
        world
            .ledger
            .sqlite()
            .query_row(
                "SELECT copy_id FROM participant WHERE handle = ?",
                [&reviewer],
                |row| row.get::<_, Option<i64>>(0)
            )
            .unwrap(),
        Some(copy)
    );
    let (code, words) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "copy-in-use", "{words}");
    assert_eq!(mark(&world, copy), (None, None));
}

#[test]
fn the_mark_keeps_out_a_follow_up_a_reopen_a_resume_a_cancel_and_an_of_until_it_clears() {
    let mut world = world();
    let (feature, task) = done_under(&mut world);
    let bring = begin(&mut world, task, LEAD);
    assert_eq!(
        mark(&world, bring.copy.id),
        (Some("accept".into()), Some(task))
    );
    // A second accept, a follow-up given now, a reopen and a cancel: copy-busy.
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "copy-busy");
    let (code, _) = refused(world.create(NewTask {
        from: LEAD.into(),
        after: Some(task),
        body: "Next".into(),
        ..NewTask::default()
    }));
    assert_eq!(code, "copy-busy");
    let (code, _) = refused(world.ledger.reopen_task(world.project, task, LEAD, "again"));
    assert_eq!(code, "copy-busy");
    let (code, _) = refused(world.ledger.cancel_task(world.project, task, LEAD));
    assert_eq!(code, "copy-busy");
    // A review --of it, given now, reads as held and is given no window.
    let review = world
        .create(NewTask {
            from: LEAD.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            feature: Some(feature),
            of: Some(task),
            body: "Review it".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    assert_eq!(
        world
            .ledger
            .held_by_an_accept(world.project, review)
            .unwrap(),
        Some(task)
    );
    // The accept ends, refused: the mark is gone and so is the hold.
    world.ledger.end_accept(bring.copy.id).unwrap();
    assert_eq!(mark(&world, bring.copy.id), (None, None));
    assert_eq!(
        world
            .ledger
            .held_by_an_accept(world.project, review)
            .unwrap(),
        None
    );
    assert_eq!(state(&world, task), "done");
}

#[test]
fn a_paused_task_in_the_copy_is_not_resumed_into_it_while_marked() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    let bring = begin(&mut world, task, LEAD);
    // A paused task of the same window (a ledger an older run left): its resume is refused.
    world
        .ledger
        .sqlite()
        .execute("UPDATE task SET state = 'paused' WHERE number = ?", [task])
        .unwrap();
    let (code, _) = refused(
        world
            .ledger
            .resume_task(world.project, task, Some(LEAD), "go on"),
    );
    assert_eq!(code, "copy-busy");
    world.ledger.end_accept(bring.copy.id).unwrap();
}

#[test]
fn accept_brought_writes_the_head_the_cleared_mark_and_the_accept_in_one_write() {
    let mut world = world();
    let (feature, task) = done_under(&mut world);
    let bring = begin(&mut world, task, LEAD);
    let fcopy = world.feature_copy(feature).unwrap();
    assert_eq!(bring.into.as_ref().map(|into| into.id), Some(fcopy));
    let done = world
        .ledger
        .accept_brought(&brought(&world, &bring, LEAD))
        .unwrap();
    assert_eq!(done.state, "accepted");
    let view = world.thread(task).task.brought.expect("brought");
    assert_eq!((view.head.as_str(), view.into.as_str()), ("h1", "cf/T-1"));
    assert_eq!(mark(&world, bring.copy.id), (None, None));
}

#[test]
fn accept_brought_is_refused_unless_the_mark_names_this_task_and_this_result() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    // No mark at all.
    let bring = begin(&mut world, task, LEAD);
    world.ledger.end_accept(bring.copy.id).unwrap();
    let (code, _) = refused(world.ledger.accept_brought(&brought(&world, &bring, LEAD)));
    assert_eq!(code, "not-marked");
    // A mark of an older result.
    let bring = begin(&mut world, task, LEAD);
    let mut older = brought(&world, &bring, LEAD);
    older.result = bring.result.map(|id| id - 1);
    let (code, _) = refused(world.ledger.accept_brought(&older));
    assert_eq!(code, "not-marked");
    // A mark of another task.
    let mut other = brought(&world, &bring, LEAD);
    other.number = task - 1;
    assert!(world.ledger.accept_brought(&other).is_err());
    assert_eq!(state(&world, task), "done");
    assert_eq!(
        mark(&world, bring.copy.id),
        (Some("accept".into()), Some(task))
    );
    assert!(world.thread(task).task.brought.is_none());
}

#[test]
fn a_failure_inside_accept_brought_leaves_none_of_it() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    let bring = begin(&mut world, task, LEAD);
    world
        .ledger
        .sqlite()
        .execute_batch(
            "CREATE TEMP TRIGGER no_accept BEFORE UPDATE OF state ON task
               WHEN NEW.state = 'accepted' BEGIN SELECT RAISE(ABORT, 'broken for the test'); END;",
        )
        .unwrap();
    assert!(world
        .ledger
        .accept_brought(&brought(&world, &bring, LEAD))
        .is_err());
    world
        .ledger
        .sqlite()
        .execute_batch("DROP TRIGGER no_accept;")
        .unwrap();
    assert_eq!(state(&world, task), "done");
    assert_eq!(
        mark(&world, bring.copy.id),
        (Some("accept".into()), Some(task))
    );
    assert!(world.thread(task).task.brought.is_none());
}

#[test]
fn a_failed_task_is_accepted_through_its_bring_in_on_the_words_of_what_was_checked() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    world
        .ledger
        .sqlite()
        .execute("UPDATE task SET state = 'failed' WHERE number = ?", [task])
        .unwrap();
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "checked-needed");
    let AcceptPlan::Bring(bring) = world
        .ledger
        .begin_accept(world.project, task, LEAD, Some("I ran it"))
        .unwrap()
    else {
        panic!("a bring-in");
    };
    let mut done = brought(&world, &bring, LEAD);
    done.checked = Some("I ran it".into());
    assert_eq!(
        world.ledger.accept_brought(&done).unwrap().state,
        "accepted"
    );
    assert!(world
        .thread(task)
        .messages
        .iter()
        .any(|message| message.kind == "result" && message.body == "I ran it"));
}

#[test]
fn a_copy_is_brought_only_into_its_own_features_branch() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    // Another feature, and the task's copy pointing into it: a row nothing but raw SQL makes.
    let other = world.open(OTHER).number;
    let ocopy = world.feature_copy(other).unwrap();
    let copy = work(&world, task).unwrap();
    let sql = |world: &World, text: &str| world.ledger.sqlite().execute_batch(text).unwrap();
    sql(&world, "DROP TRIGGER copy_target_fixed;");
    sql(
        &world,
        &format!("UPDATE copy SET into_copy_id = {ocopy} WHERE id = {copy}"),
    );
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "not-its-feature");
    // Into the project's branch, under a feature: refused the same.
    sql(
        &world,
        &format!("UPDATE copy SET into_copy_id = NULL WHERE id = {copy}"),
    );
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "not-its-feature");
    assert_eq!(mark(&world, copy), (None, None));
}

#[test]
fn a_stop_midway_is_told_once_to_the_person_and_the_decider_and_the_mark_cleared() {
    let mut world = world();
    let (_, task) = done_under(&mut world);
    let bring = begin(&mut world, task, LEAD);
    let stopped = world.ledger.stopped().unwrap();
    assert_eq!(
        stopped.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![bring.copy.id]
    );
    let notes = |world: &World| {
        world.count(&format!(
            "SELECT count(*) FROM message m JOIN task t ON t.id = m.task_id
              WHERE t.number = {task} AND m.kind = 'note' AND m.body LIKE 'ConsensFlow stopped while%'"
        ))
    };
    // A failure inside the write leaves the mark and no note.
    world
        .ledger
        .sqlite()
        .execute_batch(
            "CREATE TEMP TRIGGER no_clear BEFORE UPDATE OF busy ON copy
               WHEN NEW.busy IS NULL BEGIN SELECT RAISE(ABORT, 'broken for the test'); END;",
        )
        .unwrap();
    let seen = Seen {
        copy: "no file changed".into(),
        target: "no merge under way".into(),
    };
    assert!(world.ledger.tell_stopped(bring.copy.id, &seen).is_err());
    world
        .ledger
        .sqlite()
        .execute_batch("DROP TRIGGER no_clear;")
        .unwrap();
    assert_eq!(notes(&world), 0);
    assert_eq!(
        mark(&world, bring.copy.id),
        (Some("accept".into()), Some(task))
    );
    world.ledger.tell_stopped(bring.copy.id, &seen).unwrap();
    let told: Vec<String> = world
        .ledger
        .sqlite()
        .prepare(
            "SELECT p.handle FROM message m JOIN participant p ON p.id = m.recipient_id
               JOIN task t ON t.id = m.task_id
              WHERE t.number = ? AND m.kind = 'note' AND m.body LIKE 'ConsensFlow stopped while%'
              ORDER BY p.handle",
        )
        .unwrap()
        .query_map([task], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(told, vec!["human".to_owned(), LEAD.to_owned()]);
    assert_eq!(mark(&world, bring.copy.id), (None, None));
    assert_eq!(state(&world, task), "done");
    // Told once: a second look finds nothing.
    assert!(world.ledger.stopped().unwrap().is_empty());
    world.ledger.tell_stopped(bring.copy.id, &seen).unwrap();
    assert_eq!(notes(&world), 2);
}
