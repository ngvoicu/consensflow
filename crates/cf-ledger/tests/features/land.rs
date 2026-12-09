//! A feature's look and landing, the ledger's half (leads step 20): only its owner looks and
//! lands; the look is kept and a landing holds to it; one write opens the landing and marks the
//! feature's copy, one write ends it with the landing's row or without; with the project's
//! approval on, the landing waits at the gate once; a stop's mark is told once. Git is the
//! engine's: these cases write what the engine would have read.

use cf_ledger::{Landed, LandingPlan, Look, NewFeature, Seen, LANDING};

use super::accept::{begin, done_under, make, mark};
use super::fixture::{refused, world, world_gated, World, LEAD, OTHER};

/// A feature of `LEAD`'s with its copy made: its number and its copy.
fn feature(world: &mut World) -> (i64, i64) {
    let number = world.open(LEAD).number;
    let copy = world.feature_copy(number).expect("its copy");
    make(world, copy, &format!("cf/T-{number}"));
    (number, copy)
}

fn look(head: &str) -> Look {
    Look {
        head: head.into(),
        target: "h0".into(),
        branch: "main".into(),
    }
}

fn landings(world: &World, number: i64) -> Vec<(String, String, String, String)> {
    world
        .ledger
        .sqlite()
        .prepare(
            "SELECT l.head, l.branch, l.target_was, p.handle FROM feature_landing l
               JOIN task t ON t.id = l.feature_id JOIN participant p ON p.id = l.by_id
              WHERE t.number = ? ORDER BY l.id",
        )
        .unwrap()
        .query_map([number], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn land(world: &mut World, number: i64) -> (Box<cf_ledger::CopyRow>, Look) {
    match world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .expect("begun")
    {
        LandingPlan::Land { copy, look, .. } => (copy, look),
        LandingPlan::Held { .. } => panic!("T-{number}'s project has no gate"),
    }
}

fn landed(world: &World, number: i64, copy: i64, look: &Look) -> Landed {
    Landed {
        project: world.project,
        number,
        by: LEAD.into(),
        copy,
        head: look.head.clone(),
        branch: look.branch.clone(),
        target_was: look.target.clone(),
    }
}

#[test]
fn only_its_owner_looks_and_the_look_is_kept_on_the_feature() {
    let mut world = world();
    let (number, _) = feature(&mut world);
    for (by, code) in [
        (OTHER, "not-your-feature"),
        ("chief", "not-your-feature"),
        ("human", "not-your-feature"),
    ] {
        let (got, words) = refused(world.ledger.feature_to_look(world.project, number, by));
        assert_eq!(got, code, "{by}: {words}");
        let (got, _) = refused(world.ledger.looked(world.project, number, by, &look("x1")));
        assert_eq!(got, code, "{by}");
    }
    assert_eq!(
        refused(world.ledger.feature_to_look(world.project, number, OTHER)).1,
        format!("T-{number} is @{LEAD}'s feature: only @{LEAD} may look at it")
    );
    let to = world
        .ledger
        .feature_to_look(world.project, number, LEAD)
        .unwrap();
    assert_eq!(to.copy.branch.as_deref(), Some(&*format!("cf/T-{number}")));
    let view = world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let looked = view.feature.unwrap().looked.unwrap();
    assert_eq!(
        (
            looked.head.as_str(),
            looked.target.as_str(),
            looked.branch.as_str()
        ),
        ("x1", "h0", "main")
    );
}

#[test]
fn a_task_that_is_no_feature_and_a_feature_with_no_branch_are_neither_looked_at_nor_landed() {
    let mut world = world();
    let plain = world.under(LEAD, "researcher", None).unwrap().task.number;
    let (code, _) = refused(world.ledger.feature_to_look(world.project, plain, LEAD));
    assert_eq!(code, "not-a-feature");
    let (code, _) = refused(
        world
            .ledger
            .begin_landing(world.project, plain, LEAD, false),
    );
    assert_eq!(code, "not-a-feature");
    let bare = world
        .ledger
        .open_feature(
            world.project,
            &NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "Resume".into(),
                no_copy_because: Some("this project's folder is no git repository's root".into()),
                ..NewFeature::default()
            },
        )
        .unwrap()
        .number;
    for (code, words) in [
        refused(world.ledger.feature_to_look(world.project, bare, LEAD)),
        refused(world.ledger.begin_landing(world.project, bare, LEAD, false)),
    ] {
        assert_eq!(code, "no-branch-of-its-own");
        assert_eq!(
            words,
            format!("T-{bare} has no branch: this project's folder is no git repository's root")
        );
    }
}

#[test]
fn a_landing_with_no_look_is_refused_and_marks_nothing() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    let (code, words) = refused(
        world
            .ledger
            .begin_landing(world.project, number, LEAD, false),
    );
    assert_eq!(code, "look-again");
    assert_eq!(
        words,
        format!("you have not looked at T-{number} yet: cf feature look T-{number}")
    );
    assert_eq!(mark(&world, copy), (None, None));
    let (code, _) = refused(
        world
            .ledger
            .begin_landing(world.project, number, OTHER, false),
    );
    assert_eq!(code, "not-your-feature");
}

#[test]
fn a_landing_marks_the_copy_and_its_end_writes_one_row_a_line_and_clears_the_look() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let (row, seen) = land(&mut world, number);
    assert_eq!(row.id, copy);
    assert_eq!(seen, look("x1"));
    assert_eq!(mark(&world, copy), (Some("land".into()), Some(number)));
    // A second landing while it is marked.
    let (code, _) = refused(
        world
            .ledger
            .begin_landing(world.project, number, LEAD, false),
    );
    assert_eq!(code, "copy-busy");
    let view = world
        .ledger
        .landed(&landed(&world, number, copy, &seen))
        .unwrap();
    let feature = view.feature.unwrap();
    assert!(feature.looked.is_none(), "the look is cleared");
    assert_eq!(feature.landed.len(), 1);
    assert_eq!(
        (
            feature.landed[0].head.as_str(),
            feature.landed[0].target_was.as_str(),
            feature.landed[0].by.as_str()
        ),
        ("x1", "h0", LEAD)
    );
    assert_eq!(
        landings(&world, number),
        vec![("x1".into(), "main".into(), "h0".into(), LEAD.into())]
    );
    assert_eq!(mark(&world, copy), (None, None));
    let line = world
        .thread(number)
        .messages
        .into_iter()
        .rfind(|message| message.kind == "note")
        .unwrap();
    assert_eq!(
        line.body,
        "Landed T-1: main from h0 to x1, by a fast-forward."
    );
    assert_eq!(line.state, "read");
    // The look went with the landing: the next needs its own.
    let (code, _) = refused(
        world
            .ledger
            .begin_landing(world.project, number, LEAD, false),
    );
    assert_eq!(code, "look-again");
    // A landing's end with no mark of its own writes nothing.
    let (code, _) = refused(
        world
            .ledger
            .landed(&landed(&world, number, copy, &look("x2"))),
    );
    assert_eq!(code, "not-marked");
    assert_eq!(landings(&world, number).len(), 1);
}

#[test]
fn a_landing_with_an_attempt_but_the_wrong_mark_is_not_recorded() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let (_, seen) = land(&mut world, number);
    world
        .ledger
        .sqlite()
        .execute("UPDATE copy SET busy_task = -1 WHERE id = ?", [copy])
        .unwrap();
    let (code, _) = refused(world.ledger.landed(&landed(&world, number, copy, &seen)));
    assert_eq!(code, "not-marked");
    assert!(landings(&world, number).is_empty());
}

#[test]
fn landed_again_is_a_second_row_and_the_first_stays_as_it_was() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    for head in ["x1", "x2"] {
        world
            .ledger
            .looked(
                world.project,
                number,
                LEAD,
                &Look {
                    head: head.into(),
                    target: format!("before-{head}"),
                    branch: "main".into(),
                },
            )
            .unwrap();
        let (_, seen) = land(&mut world, number);
        world
            .ledger
            .landed(&landed(&world, number, copy, &seen))
            .unwrap();
    }
    assert_eq!(
        landings(&world, number),
        vec![
            ("x1".into(), "main".into(), "before-x1".into(), LEAD.into()),
            ("x2".into(), "main".into(), "before-x2".into(), LEAD.into()),
        ]
    );
    assert!(world
        .ledger
        .sqlite()
        .execute("UPDATE feature_landing SET head = 'x9'", [])
        .is_err());
    assert!(world
        .ledger
        .sqlite()
        .execute("DELETE FROM feature_landing", [])
        .is_err());
}

#[test]
fn an_end_that_landed_nothing_clears_the_mark_and_keeps_the_look() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    land(&mut world, number);
    world.ledger.end_landing(copy).unwrap();
    assert_eq!(mark(&world, copy), (None, None));
    assert!(landings(&world, number).is_empty());
    assert!(world.thread(number).task.feature.unwrap().looked.is_some());
}

#[test]
fn an_accept_into_the_feature_and_its_landing_keep_each_other_out() {
    let mut world = world();
    let (feature, task) = done_under(&mut world);
    let fcopy = world.feature_copy(feature).unwrap();
    world
        .ledger
        .looked(world.project, feature, LEAD, &look("x1"))
        .unwrap();
    // An accept is bringing a task's work in: no landing.
    let bring = begin(&mut world, task, LEAD);
    let (code, words) = refused(
        world
            .ledger
            .begin_landing(world.project, feature, LEAD, false),
    );
    assert_eq!(code, "copy-busy");
    assert!(
        words.contains(&format!("T-{task}'s work is being brought into")),
        "{words}"
    );
    assert_eq!(mark(&world, fcopy), (None, None));
    world.ledger.end_accept(bring.copy.id).unwrap();
    // A landing is under way: no accept into the feature.
    land(&mut world, feature);
    let (code, _) = refused(world.ledger.begin_accept(world.project, task, LEAD, None));
    assert_eq!(code, "copy-busy");
    assert_eq!(state_of(&world, task), "done");
}

#[test]
fn the_landings_mark_keeps_a_task_out_of_the_features_folder() {
    let mut world = world();
    let (feature, _) = feature(&mut world);
    let review = world
        .under(LEAD, "reviewer", Some(feature))
        .unwrap()
        .task
        .number;
    world.assign(review);
    world
        .ledger
        .looked(world.project, feature, LEAD, &look("x1"))
        .unwrap();
    assert_eq!(
        world
            .ledger
            .held_by_an_accept(world.project, review)
            .unwrap(),
        None
    );
    land(&mut world, feature);
    assert_eq!(
        world
            .ledger
            .held_by_an_accept(world.project, review)
            .unwrap(),
        Some(feature),
        "the reviewer's window works in the feature's folder"
    );
}

#[test]
fn with_approval_on_a_landing_waits_at_the_gate_once_and_the_persons_approval_lands_it() {
    let mut world = world_gated(true);
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let held = match world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    {
        LandingPlan::Held { message } => message,
        LandingPlan::Land { .. } => panic!("the gate holds it"),
    };
    assert_eq!(
        (
            held.kind.as_str(),
            held.state.as_str(),
            held.reason.as_deref()
        ),
        ("note", "gated", Some(LANDING))
    );
    assert!(held.body.contains("main from h0 to x1"), "{}", held.body);
    assert_eq!(
        mark(&world, copy),
        (None, None),
        "nothing is marked while held"
    );
    // Given again: the same held landing, no second.
    match world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    {
        LandingPlan::Held { message } => assert_eq!(message.id, held.id),
        LandingPlan::Land { .. } => panic!("still held"),
    }
    // The plain approval would deliver a note: a landing is the engine's to approve.
    let (code, _) = refused(world.ledger.approve_message(held.id, "human"));
    assert_eq!(code, "a-landing");
    assert!(world.ledger.is_held_landing(held.id).unwrap());
    let approved = world.ledger.approve_landing(held.id, "human").unwrap();
    let (project, feature, owner, proposed, row) = (
        approved.project,
        approved.number,
        approved.owner,
        approved.look,
        approved.copy,
    );
    assert_eq!(proposed, look("x1"));
    assert_eq!(row.id, copy);
    assert_eq!(
        (project, feature, owner.as_str()),
        (world.project, number, LEAD)
    );
    assert!(!world.ledger.is_held_landing(held.id).unwrap());
    let read = world.ledger.message(held.id).unwrap().unwrap();
    assert_eq!(read.state, "read");
    assert_eq!(mark(&world, copy), (Some("land".into()), Some(number)));
}

#[test]
fn a_held_landing_stays_held_when_the_project_turns_approval_off() {
    let mut world = world_gated(true);
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let LandingPlan::Held { message } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("the first request must be held");
    };
    world
        .ledger
        .sqlite()
        .execute("UPDATE project SET gate = 0 WHERE id = ?", [world.project])
        .unwrap();
    let LandingPlan::Held { message: again } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("the original request still waits for the person");
    };
    assert_eq!(again.id, message.id);
    assert_eq!(mark(&world, copy), (None, None));
    assert_eq!(
        world.ledger.message(message.id).unwrap().unwrap().state,
        "gated"
    );
    assert!(landings(&world, number).is_empty());
}

#[test]
fn approving_a_landing_leaves_a_restartable_record_before_returning() {
    let mut world = world_gated(true);
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let LandingPlan::Held { message } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("held")
    };
    world.ledger.approve_landing(message.id, "human").unwrap();
    let stopped = world.ledger.stopped().unwrap();
    assert!(
        world.ledger.is_held_landing(message.id).unwrap()
            || stopped.iter().any(|row| row.id == copy),
        "approval was consumed with nothing restartable"
    );
    let attempt: (String, String, String, String) = world
        .ledger
        .sqlite()
        .query_row(
            "SELECT owner, head, target, branch FROM landing_attempt WHERE message_id = ?",
            [message.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        attempt,
        (LEAD.into(), "x1".into(), "h0".into(), "main".into())
    );
}

#[test]
fn a_held_landing_declined_is_withdrawn_and_its_owner_told() {
    let mut world = world_gated(true);
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let LandingPlan::Held { message } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("held");
    };
    let declined = world.ledger.decline_message(message.id, "human").unwrap();
    assert_eq!(declined.state, "cancelled");
    let told: Vec<(String, String)> = world
        .ledger
        .sqlite()
        .prepare(
            "SELECT p.handle, m.body FROM message m JOIN participant p ON p.id = m.recipient_id
              JOIN task t ON t.id = m.task_id WHERE t.number = ? AND m.id > ? ORDER BY m.id",
        )
        .unwrap()
        .query_map([number, message.id], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        told,
        vec![(
            LEAD.to_owned(),
            format!("@human declined T-{number}'s landing: nothing landed.")
        )]
    );
    assert_eq!(mark(&world, copy), (None, None));
    assert!(landings(&world, number).is_empty());
}

#[test]
fn a_stop_in_the_middle_of_a_landing_is_told_once_to_the_person_and_the_owner_and_keeps_the_look() {
    let mut world = world();
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    land(&mut world, number);
    let stopped = world.ledger.stopped().unwrap();
    assert_eq!(
        stopped.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![copy]
    );
    let seen = Seen {
        copy: "0 files not committed".into(),
        target: "0 files not committed".into(),
    };
    world.ledger.tell_stopped(copy, &seen).unwrap();
    let told: Vec<String> = world
        .ledger
        .sqlite()
        .prepare(
            "SELECT p.handle FROM message m JOIN participant p ON p.id = m.recipient_id
               JOIN task t ON t.id = m.task_id
              WHERE t.number = ? AND m.kind = 'note' AND m.body LIKE 'ConsensFlow stopped while it was landing%'
              ORDER BY p.handle",
        )
        .unwrap()
        .query_map([number], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(told, vec!["human".to_owned(), LEAD.to_owned()]);
    assert_eq!(mark(&world, copy), (None, None));
    assert!(world.ledger.stopped().unwrap().is_empty());
    world.ledger.tell_stopped(copy, &seen).unwrap();
    assert!(world.thread(number).task.feature.unwrap().looked.is_some());
    // Given again, it lands on the look it kept.
    let (_, seen) = land(&mut world, number);
    assert_eq!(seen, look("x1"));
}

fn state_of(world: &World, number: i64) -> String {
    world.thread(number).task.state
}

#[test]
fn idle_retirement_preserves_a_held_and_approved_landing() {
    let mut world = world_gated(true);
    let (number, copy) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let LandingPlan::Held { message } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("held")
    };
    assert_eq!(world.ledger.retire_idle_sessions(&[]).unwrap(), 0);
    let proposal: i64 = world
        .ledger
        .sqlite()
        .query_row(
            "SELECT count(*) FROM landing_proposal WHERE message_id = ?",
            [message.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(proposal, 1);
    world.ledger.approve_landing(message.id, "human").unwrap();
    assert_eq!(world.ledger.retire_idle_sessions(&[]).unwrap(), 0);
    let db = world.ledger.sqlite();
    let attempt: i64 = db
        .query_row(
            "SELECT count(*) FROM landing_attempt WHERE copy_id = ?",
            [copy],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(attempt, 1);
    let active_owner: i64 = db.query_row("SELECT count(*) FROM participant WHERE project_id = ? AND handle = ? AND member_id IS NULL AND left_at IS NULL", rusqlite::params![world.project, LEAD], |r| r.get(0)).unwrap();
    assert_eq!(active_owner, 1);
    assert_eq!(mark(&world, copy).0.as_deref(), Some("land"));
}

/// A held landing is its owner's own note to itself: while it waits at the gate its owner reads
/// it as on main (not at all); declined, its owner, who sent it, still reads it, in full and in
/// its inbox list. An answer declined on its way to that owner from another stays unread by it.
#[test]
fn a_declined_landing_stays_its_owners_to_read_and_anothers_declined_answer_does_not() {
    let mut world = world_gated(true);
    let (number, _) = feature(&mut world);
    world
        .ledger
        .looked(world.project, number, LEAD, &look("x1"))
        .unwrap();
    let LandingPlan::Held { message } = world
        .ledger
        .begin_landing(world.project, number, LEAD, false)
        .unwrap()
    else {
        panic!("held");
    };
    let (lead, chief) = (world.id(LEAD), world.id("chief"));
    let inbox = |world: &World, id: i64| {
        world
            .ledger
            .readable_inbox(lead, 100)
            .unwrap()
            .iter()
            .any(|m| m.id == id)
    };
    assert!(!world
        .ledger
        .may_read(world.project, lead, message.id)
        .unwrap());
    assert!(!inbox(&world, message.id));

    world.ledger.decline_message(message.id, "human").unwrap();
    assert!(world
        .ledger
        .may_read(world.project, lead, message.id)
        .unwrap());
    assert!(inbox(&world, message.id));

    let asked = world
        .ledger
        .ask_named(
            world.project,
            lead,
            &cf_ledger::Address::Chief,
            "Which branch?",
        )
        .unwrap();
    if asked.state == "gated" {
        world.ledger.approve_message(asked.id, "human").unwrap();
    }
    world.ledger.begin_delivery(asked.id).unwrap();
    world.ledger.confirm_delivery(asked.id, None).unwrap();
    let answer = world
        .ledger
        .answer(
            asked.id,
            chief,
            Some(&serde_json::json!("Declined words")),
            None,
        )
        .unwrap()
        .id;
    world.ledger.decline_message(answer, "human").unwrap();
    assert!(!world.ledger.may_read(world.project, lead, answer).unwrap());
    assert!(!inbox(&world, answer));
    assert!(world.ledger.may_read(world.project, chief, answer).unwrap());
}
