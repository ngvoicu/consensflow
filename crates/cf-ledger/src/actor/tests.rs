//! The heir of a recipient (leads step 3, T-2451's finding 6).

#![allow(clippy::unwrap_used)]

use crate::{open_ledger, Ledger, NewChief, NewLead, NewMember, NewProject, Options};

fn a_project() -> (tempfile::TempDir, Ledger, i64) {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = open_ledger(&dir.path().join("consensflow.db"), Options::default()).unwrap();
    let project = ledger
        .create_project(&NewProject {
            directory: "/work/app".to_owned(),
            name: "app".to_owned(),
            chief: Some(NewChief {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
            }),
            leads: Vec::new(),
            staff: vec![NewMember {
                model: None,
                effort: None,
                model_name: Some("zeus".to_owned()),
                harness: "claude-code".to_owned(),
                designer: false,
                roles: vec!["worker".to_owned()],
                tier: "standard".to_owned(),
            }],
            gate: false,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .unwrap()
        .id;
    (dir, ledger, project)
}

fn heir(ledger: &Ledger, project: i64, handle: &str) -> String {
    let who = ledger
        .store_for_tests()
        .participant_by_handle(project, handle)
        .unwrap();
    super::heir_of(ledger.store_for_tests(), &who)
        .unwrap()
        .handle
}

/// The heir of a participant still in the project is itself, whatever its seat; a lead that
/// left is answered for by the chief (T-2451's finding 6).
#[test]
fn a_recipient_in_the_project_is_its_own_heir_and_a_removed_lead_s_is_the_chief() {
    let (_dir, mut ledger, project) = a_project();
    let lead = ledger
        .add_lead(
            project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    for handle in ["chief", lead.as_str(), "zeus", "human"] {
        assert_eq!(heir(&ledger, project, handle), handle, "{handle}");
    }
    // A row read before the lead's removal: the heir is asked of the row as it is now.
    let read = ledger
        .store_for_tests()
        .participant_by_handle(project, &lead)
        .unwrap();
    ledger
        .store_for_tests()
        .db
        .execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [read.id],
        )
        .unwrap();
    assert_eq!(
        super::heir_of(ledger.store_for_tests(), &read)
            .unwrap()
            .handle,
        "chief"
    );
}

/// A project its two leads coordinate, with no chief, and the human's task in it.
fn leads_only_with_the_humans_task() -> (tempfile::TempDir, Ledger, i64, i64) {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = open_ledger(&dir.path().join("consensflow.db"), Options::default()).unwrap();
    let lead = |scope: &str| NewLead {
        harness: "codex".into(),
        model: None,
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    };
    let project = ledger
        .create_project(&NewProject {
            directory: "/work/app".to_owned(),
            name: "app".to_owned(),
            chief: None,
            leads: vec![lead("the site"), lead("the api")],
            staff: Vec::new(),
            gate: false,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .unwrap()
        .id;
    let task = ledger
        .create_task(
            project,
            &crate::NewTask {
                from: "human".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..crate::NewTask::default()
            },
        )
        .unwrap()
        .task
        .id;
    (dir, ledger, project, task)
}

/// `decider_sql!` and `decider_of` name the same participant for the human's task in a project
/// with no chief: the human, never NULL (a NULL drops a closed question's wait, and makes `!=`
/// unknown, `waiting_questions.rs`).
#[test]
fn the_sql_decider_of_the_humans_task_with_no_chief_is_the_human_as_the_rust_one_is() {
    let (_dir, ledger, project, task) = leads_only_with_the_humans_task();
    let store = ledger.store_for_tests();
    let row = store
        .task_row(
            project,
            store
                .db
                .query_row("SELECT number FROM task WHERE id = ?", [task], |r| r.get(0))
                .unwrap(),
        )
        .unwrap();
    let rust = super::decider_of(store, &row).unwrap();
    let sql: Option<i64> = store
        .db
        .query_row(
            concat!(
                "SELECT ",
                super::decider_sql!(),
                " FROM task t WHERE t.id = ?"
            ),
            [task],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rust.handle, "human");
    assert_eq!(sql, Some(rust.id));
    let unequal: Option<bool> = store
        .db
        .query_row(
            concat!(
                "SELECT (SELECT p.id FROM participant p WHERE p.handle = 'lead-1' AND p.project_id = t.project_id) != ",
                super::decider_sql!(),
                " FROM task t WHERE t.id = ?"
            ),
            [task],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        unequal,
        Some(true),
        "a lead is known to be another than the decider"
    );
}

/// `heir_of` a lead that left a project with no chief is its human (step 10 names the inheritor).
#[test]
fn a_removed_leads_heir_with_no_chief_is_the_human() {
    let (_dir, ledger, project, _) = leads_only_with_the_humans_task();
    let store = ledger.store_for_tests();
    let read = store.participant_by_handle(project, "lead-1").unwrap();
    store
        .db
        .execute(
            "UPDATE participant SET left_at = '2026-11-01T00:00:00.000Z' WHERE id = ?",
            [read.id],
        )
        .unwrap();
    assert_eq!(super::heir_of(store, &read).unwrap().handle, "human");
}

/// H1: the heir of a coordinator is walked along its handovers' rest rows to the first one
/// still in the project; rows with no rest row are a broken ledger, never the chief; a
/// departure from before step 10 (no row) still falls to the chief. Red on main: `heir_of` of
/// a removed lead is always the chief.
#[test]
fn a_removed_coordinators_heir_is_walked_along_its_handovers_to_one_still_here() {
    let (_dir, mut ledger, project) = a_project();
    let lead = |scope: &str| NewLead {
        harness: "claude-code".into(),
        model: None,
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    };
    let one = ledger.add_lead(project, &lead("the site")).unwrap();
    let two = ledger.add_lead(project, &lead("the api")).unwrap();
    let three = ledger.add_lead(project, &lead("the docs")).unwrap();
    ledger
        .retire_for_tests(project, one.id, &[], two.id)
        .unwrap();
    assert_eq!(heir_by_id(&ledger, one.id), two.handle);
    ledger
        .retire_for_tests(project, two.id, &[], three.id)
        .unwrap();
    assert_eq!(heir_by_id(&ledger, one.id), three.handle, "two hops");
    assert_eq!(heir_by_id(&ledger, two.id), three.handle);

    // A lead gone with handover rows and none of them the rest: refused, not the chief.
    let four = ledger.add_lead(project, &lead("the cli")).unwrap();
    let store = ledger.store_for_tests();
    store
        .db
        .execute_batch(&format!(
            "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({}, {}, 0, 0);
             UPDATE participant SET left_at = '2026-12-07T00:00:00.000Z' WHERE id = {};",
            four.id, three.id, four.id
        ))
        .unwrap();
    let read = store.participant_row(four.id).unwrap();
    let Err(broken) = super::heir_of(store, &read) else {
        panic!("no heir for a broken handover")
    };
    assert_eq!(broken.code(), Some("handover-broken"), "{broken}");

    // Gone before step 10: no row, the chief.
    let five = ledger.add_lead(project, &lead("the app")).unwrap();
    ledger
        .store_for_tests()
        .db
        .execute(
            "UPDATE participant SET left_at = '2026-12-07T00:00:00.000Z' WHERE id = ?",
            [five.id],
        )
        .unwrap();
    assert_eq!(heir_by_id(&ledger, five.id), "chief");
}

/// H1: a retired chief's handle `chief-N` is never a member's, and a member's numbering never
/// lands on one, so a project's `chief` can be added again.
#[test]
fn no_member_takes_a_retired_chiefs_handle_and_the_numbering_ends() {
    let (_dir, ledger, project) = a_project();
    let db = &ledger.store_for_tests().db;
    for handle in ["chief-1", "chief-2", "chief-17"] {
        assert!(
            crate::handles::handle_unavailable(db, project, handle).unwrap(),
            "{handle}"
        );
    }
    assert!(!crate::handles::handle_unavailable(db, project, "chief-x").unwrap());
    let mut asked = 0;
    let made = crate::handles::member_handle("chief", None, None, "", |handle| {
        asked += 1;
        assert!(asked < 1000, "the numbering never ends");
        crate::handles::handle_unavailable(db, project, handle).unwrap()
    });
    assert!(!crate::handles::retired_chief(&made), "{made}");
    assert_eq!(
        crate::leads::retired_chief_handle(db, project).unwrap(),
        "chief-1"
    );
}

fn heir_by_id(ledger: &Ledger, id: i64) -> String {
    let store = ledger.store_for_tests();
    super::heir_of(store, &store.participant_row(id).unwrap())
        .unwrap()
        .handle
}
