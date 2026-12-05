//! What waits for what, between owners (the leads design, section 4; step 6 of the build). Every
//! edge an edit adds or takes away is on a waiter its author decides: `--needs` may name anyone's
//! task, since it orders the author's own; `--before` and `--after` on another's task are
//! refused, alone and inside a plan; an edit's whole difference is checked, so replacing one's own
//! `--before` list cannot drop another owner's need. A lead is made through the ledger's
//! `add_lead`, as the page's `lead.add` makes one.

use super::fixture::{world, World};
use cf_ledger::{LedgerError, Links, NewLead, NewTask, PlanTask, TaskEdit};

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

/// `asked`, a lead's under a feature of its own: a lead's task that changes files must.
fn asked_in(w: &mut World, from: &str, needs: &[i64], before: &[i64]) -> NewTask {
    NewTask {
        feature: w.feature_of(from),
        ..asked(from, needs, before)
    }
}

fn asked(from: &str, needs: &[i64], before: &[i64]) -> NewTask {
    let numbers = |list: &[i64]| {
        list.iter()
            .map(|n| u64::try_from(*n).expect("a number"))
            .collect()
    };
    NewTask {
        from: from.into(),
        pool: Some("worker".into()),
        tier: Some("standard".into()),
        body: "Parser".into(),
        needs: numbers(needs),
        before: numbers(before),
        ..NewTask::default()
    }
}

/// A task `from` gives for a standard worker, open, needing `needs`.
fn open_for(w: &mut World, from: &str, needs: &[i64]) -> i64 {
    let task = asked_in(w, from, needs, &[]);
    w.ledger
        .create_task(w.project, &task)
        .expect("a task for the tier")
        .task
        .number
}

/// A task `from` gave, at work in zeus with its brief delivered.
fn at_work(w: &mut World, from: &str) -> i64 {
    let task = open_for(w, from, &[]);
    let moved = w.assign(task, "zeus");
    w.deliver(moved.message.expect("its brief").id);
    task
}

fn refused(result: Result<impl std::fmt::Debug, LedgerError>) -> (String, String) {
    let error = result.expect_err("the move is refused");
    (
        error.code().expect("a refusal").to_owned(),
        error.to_string(),
    )
}

/// The words of a refused edge on `waiter`, which `author` added and `decider` decides.
fn not_yours(waiter: i64, author: &str, decider: &str) -> (String, String) {
    (
        "not-yours-to-decide".to_owned(),
        format!("T-{waiter} was added by @{author}: only @{decider} changes what it waits for"),
    )
}

/// The tasks `number` needs, by number.
fn needs_of(w: &World, number: i64) -> Vec<i64> {
    let mut needs: Vec<i64> = w
        .ledger
        .task(w.project, number)
        .expect("a read")
        .expect("the task")
        .task
        .needs
        .iter()
        .map(|need| need.number)
        .collect();
    needs.sort_unstable();
    needs
}

/// How many tasks, edges, messages and events the ledger holds: a refused write leaves each.
fn counts(w: &mut World) -> [i64; 4] {
    let counts = std::cell::Cell::new([0; 4]);
    w.edit(|db| {
        let count = |table: &str| {
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("a count")
        };
        counts.set([
            count("task"),
            count("task_need"),
            count("message"),
            count("event"),
        ]);
    });
    counts.get()
}

fn edit_links(needs: Option<Links>, before: Option<Links>) -> TaskEdit {
    TaskEdit {
        needs,
        before,
        ..TaskEdit::default()
    }
}

#[test]
fn a_need_on_another_s_task_waits_for_it_and_its_owner_takes_it_away() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chiefs = open_for(&mut w, "chief", &[]);
    let mine = open_for(&mut w, &lead, &[chiefs]);
    assert_eq!(
        needs_of(&w, mine),
        [chiefs],
        "the lead's task waits for the chief's"
    );
    w.ledger
        .edit_task_with(
            w.project,
            mine,
            &lead,
            &edit_links(
                Some(Links::Change {
                    add: Vec::new(),
                    remove: vec![chiefs],
                }),
                None,
            ),
        )
        .expect("its owner takes its need away");
    assert!(needs_of(&w, mine).is_empty());
    // And the chief's own task may wait for the lead's in the same way.
    let theirs = open_for(&mut w, "chief", &[mine]);
    assert_eq!(needs_of(&w, theirs), [mine]);
}

#[test]
fn an_edit_that_would_drop_another_owner_s_need_is_refused_and_the_need_stays() {
    let mut w = world();
    let first = a_lead(&mut w);
    let second = a_lead(&mut w);
    let blocker = open_for(&mut w, &first, &[]);
    let own = open_for(&mut w, &first, &[]);
    let waiter = open_for(&mut w, &second, &[blocker]);
    let before = counts(&mut w);
    for edit in [
        Links::Set(Vec::new()),
        Links::Set(vec![own]),
        Links::Change {
            add: Vec::new(),
            remove: vec![waiter],
        },
    ] {
        assert_eq!(
            refused(w.ledger.edit_task_with(
                w.project,
                blocker,
                &first,
                &edit_links(None, Some(edit.clone())),
            )),
            not_yours(waiter, &second, &second),
            "{edit:?}"
        );
        assert_eq!(needs_of(&w, waiter), [blocker], "the need stays: {edit:?}");
        assert_eq!(counts(&mut w), before, "nothing is written: {edit:?}");
    }
    // Its own waiter added, another's kept: the difference is all its own.
    w.ledger
        .edit_task_with(
            w.project,
            blocker,
            &first,
            &edit_links(None, Some(Links::Set(vec![own, waiter]))),
        )
        .expect("an edge on its own waiter");
    assert_eq!(needs_of(&w, own), [blocker]);
    assert_eq!(needs_of(&w, waiter), [blocker]);
    // The chief decides neither waiter: it has no override.
    assert_eq!(
        refused(w.ledger.edit_task_with(
            w.project,
            blocker,
            "chief",
            &edit_links(None, Some(Links::Set(Vec::new()))),
        ))
        .0,
        "not-yours-to-decide"
    );
}

#[test]
fn a_before_on_another_s_task_is_refused_when_a_task_is_added_and_when_one_is_edited() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chiefs = open_for(&mut w, "chief", &[]);
    let humans = open_for(&mut w, "human", &[]);
    let mine = open_for(&mut w, &lead, &[]);
    let before = counts(&mut w);
    let task = asked_in(&mut w, &lead, &[], &[chiefs]);
    assert_eq!(
        refused(w.ledger.create_task(w.project, &task)),
        not_yours(chiefs, "chief", "chief")
    );
    let task = asked_in(&mut w, &lead, &[], &[humans]);
    assert_eq!(
        refused(w.ledger.create_task(w.project, &task)),
        not_yours(humans, "human", "chief")
    );
    assert_eq!(
        refused(w.ledger.edit_task_with(
            w.project,
            mine,
            &lead,
            &edit_links(
                None,
                Some(Links::Change {
                    add: vec![chiefs],
                    remove: Vec::new()
                })
            ),
        )),
        not_yours(chiefs, "chief", "chief")
    );
    assert_eq!(counts(&mut w), before, "nothing is written");
    assert!(needs_of(&w, chiefs).is_empty() && needs_of(&w, humans).is_empty());
    // The chief puts its own task, and the human's, behind the lead's in the same words it
    // always could, but not the lead's behind its own.
    w.ledger
        .create_task(w.project, &asked("chief", &[], &[chiefs, humans]))
        .expect("the chief's before on its own task and the human's");
    assert_eq!(
        refused(
            w.ledger
                .create_task(w.project, &asked("chief", &[], &[mine]))
        ),
        not_yours(mine, &lead, &lead)
    );
}

#[test]
fn an_after_on_another_s_task_is_refused_and_its_decider_s_is_given() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chiefs = at_work(&mut w, "chief");
    let follow_up = |from: &str, after: i64| NewTask {
        from: from.into(),
        after: Some(after),
        body: "Next".into(),
        ..NewTask::default()
    };
    let before = counts(&mut w);
    assert_eq!(
        refused(w.ledger.create_task(w.project, &follow_up(&lead, chiefs))),
        (
            "not-yours-to-decide".to_owned(),
            format!(
                "T-{chiefs} was added by @chief: a follow-up for its window is @chief's to add"
            )
        )
    );
    assert_eq!(counts(&mut w), before, "nothing is written");
    w.ledger
        .create_task(w.project, &follow_up("chief", chiefs))
        .expect("the chief follows its own task up");
    let leads = at_work(&mut w, &lead);
    assert_eq!(
        refused(w.ledger.create_task(w.project, &follow_up("chief", leads))),
        (
            "not-yours-to-decide".to_owned(),
            format!(
                "T-{leads} was added by @{lead}: a follow-up for its window is @{lead}'s to add"
            )
        )
    );
    // An unknown task is refused as on main, before whose it is is asked.
    assert_eq!(
        refused(w.ledger.create_task(w.project, &follow_up(&lead, 99))).0,
        "unknown-task"
    );
}

#[test]
fn a_plan_with_a_before_or_an_after_on_another_s_task_adds_nothing() {
    let mut w = world();
    let lead = a_lead(&mut w);
    w.feature_of(&lead);
    let chiefs = at_work(&mut w, "chief");
    let open = open_for(&mut w, "chief", &[]);
    let section = |name: &str, task: NewTask| PlanTask {
        name: name.into(),
        task,
        needs: Vec::new(),
        before: Vec::new(),
    };
    let before = counts(&mut w);
    let plans = [
        vec![
            section("first", asked_in(&mut w, &lead, &[], &[])),
            section("second", asked_in(&mut w, &lead, &[], &[open])),
        ],
        vec![
            section("first", asked_in(&mut w, &lead, &[], &[])),
            section(
                "second",
                NewTask {
                    from: lead.clone(),
                    after: Some(chiefs),
                    body: "Next".into(),
                    ..NewTask::default()
                },
            ),
        ],
    ];
    for plan in &plans {
        let (code, words) = refused(w.ledger.create_plan(w.project, plan, None, "plan"));
        assert_eq!(code, "not-yours-to-decide", "{words}");
        assert!(words.contains("was added by @chief"), "{words}");
        assert_eq!(counts(&mut w), before, "the plan adds nothing: {words}");
    }
    // Its sections may wait for the chief's task: that orders its own.
    let waits = [
        section("first", asked_in(&mut w, &lead, &[open], &[])),
        PlanTask {
            needs: vec!["first".into()],
            ..section("second", asked_in(&mut w, &lead, &[], &[]))
        },
    ];
    let made = w
        .ledger
        .create_plan(w.project, &waits, None, "plan")
        .expect("a plan that waits for another's task");
    assert_eq!(made.tasks.len(), 2);
}

#[test]
fn cancelling_another_s_blocker_is_refused_and_its_waiter_still_waits() {
    let mut w = world();
    let lead = a_lead(&mut w);
    let chiefs = open_for(&mut w, "chief", &[]);
    let mine = open_for(&mut w, &lead, &[chiefs]);
    assert_eq!(
        refused(w.ledger.cancel_task(w.project, chiefs, &lead)),
        (
            "not-yours-to-decide".to_owned(),
            format!("T-{chiefs} was added by @chief: only @chief may cancel it")
        )
    );
    assert_eq!(w.state(chiefs), "open");
    assert_eq!(needs_of(&w, mine), [chiefs]);
}

/// A project with no lead: the chief changes what its own tasks and the human's wait for, adds a
/// follow-up of the human's task, and puts the human's task behind its own, as before.
#[test]
fn with_no_lead_the_chief_moves_every_edge_of_its_tasks_and_the_human_s() {
    let mut w = world();
    let humans = open_for(&mut w, "human", &[]);
    let chiefs = open_for(&mut w, "chief", &[]);
    w.ledger
        .edit_task_with(
            w.project,
            humans,
            "chief",
            &edit_links(Some(Links::Set(vec![chiefs])), None),
        )
        .expect("the chief puts the human's task behind its own");
    assert_eq!(needs_of(&w, humans), [chiefs]);
    w.ledger
        .edit_task_with(
            w.project,
            chiefs,
            "chief",
            &edit_links(None, Some(Links::Set(Vec::new()))),
        )
        .expect("and takes the edge away from its own side");
    assert!(needs_of(&w, humans).is_empty());
    w.ledger
        .create_task(w.project, &asked("chief", &[], &[humans]))
        .expect("a new task before the human's");
    let worked = at_work(&mut w, "human");
    w.ledger
        .create_task(
            w.project,
            &NewTask {
                from: "chief".into(),
                after: Some(worked),
                body: "Next".into(),
                ..NewTask::default()
            },
        )
        .expect("the chief follows the human's task up");
}
