//! A project's delete stays quick however much it holds: SQLite looks for the rows that name
//! each row it deletes, so every reference has an index, or a delete of N tasks reads the task
//! table N times.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use cf_ledger::{migrate, MIGRATIONS};
use rusqlite::Connection;

use crate::fixture::world;
use crate::migration::at_the_predecessor;

/// 12,000 cancelled tasks, copies off and no feature (the review's fixture). With the
/// references indexed it takes a fraction of a second; with one of the task's two own
/// references unindexed, half a minute. Bounded by the work SQLite does, not by the clock:
/// the clock says ten times more of a busy machine. Indexed it is under 5 million steps of
/// its machine; with a reference unindexed, hundreds of millions.
#[test]
fn a_large_project_with_no_copy_deletes_quickly() {
    const TASKS: i64 = 12_000;
    let mut w = world();
    w.ledger
        .sqlite()
        .execute(
            "WITH RECURSIVE series(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM series WHERE i < ?1)
             INSERT INTO task (project_id, number, title, body, requester_id, state, created_at, updated_at)
             SELECT ?2, i, 'Task', 'Done',
                    (SELECT id FROM participant WHERE project_id = ?2 AND handle = 'chief'),
                    'cancelled', 'x', 'x' FROM series",
            [TASKS, w.project],
        )
        .expect("the tasks");
    w.set("UPDATE project SET state = 'suspended'");
    const STEPS_A_CALL: u64 = 1000;
    let calls = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&calls);
    w.ledger
        .sqlite()
        .progress_handler(
            STEPS_A_CALL as i32,
            Some(move || {
                counted.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .expect("counting");
    let began = Instant::now();
    let deleted = w.ledger.delete_project(w.project).expect("deleted");
    let took = began.elapsed();
    let steps = calls.load(Ordering::Relaxed) * STEPS_A_CALL;
    println!("{TASKS} tasks deleted in {took:?}, {steps} steps");
    assert_eq!(deleted.tasks, TASKS);
    assert!(
        (1..20_000_000).contains(&steps),
        "{steps} steps, in {took:?}"
    );
}

/// Every reference the copies' migration made is found by an index, or by the table's key.
#[test]
fn every_new_reference_has_an_index() {
    let db = at_the_predecessor();
    let before = references(&db);
    migrate(&db, &MIGRATIONS).expect("migrated");
    let unindexed: Vec<String> = references(&db)
        .into_iter()
        .filter(|reference| !before.contains(reference))
        .filter(|(table, column)| {
            let plan: String = db
                .query_row(
                    &format!("EXPLAIN QUERY PLAN SELECT 1 FROM {table} WHERE {column} = 1"),
                    [],
                    |row| row.get(3),
                )
                .expect("a plan");
            !plan.starts_with("SEARCH")
        })
        .map(|(table, column)| format!("{table}.{column}"))
        .collect();
    assert_eq!(unindexed, Vec::<String>::new());
}

/// Each (table, column) that references another row.
fn references(db: &Connection) -> Vec<(String, String)> {
    db.prepare(
        "SELECT s.name, f.\"from\" FROM sqlite_schema s, pragma_foreign_key_list(s.name) f
          WHERE s.type = 'table' ORDER BY 1, 2",
    )
    .expect("read")
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
    .expect("read")
    .map(Result::unwrap)
    .collect()
}

/// A project's delete removes no copy: what it leaves on disk, every named copy, is listed with
/// it (D1a decision 42), a removed one with when it went, for its branch stays (D11); a copy
/// never named is not.
#[test]
fn a_projects_delete_lists_the_copies_it_leaves_on_disk() {
    let mut w = world().on();
    let (first, _) = w.at_work("worker");
    let (second, _) = w.at_work("worker");
    let (third, _) = w.at_work("worker");
    let [one, two, three] = [first, second, third].map(|number| w.work(number).expect("a copy"));
    w.name(one, "cf/T-1", true);
    w.name(two, "cf/T-2", true);
    w.set(&format!(
        "UPDATE copy SET removed_at = 'x' WHERE id = {two}"
    ));
    let _ = three;
    w.set("UPDATE project SET state = 'suspended'");
    let deleted = w.ledger.delete_project(w.project).expect("deleted");
    let left: Vec<(i64, Option<String>)> = deleted
        .copies
        .iter()
        .map(|copy| (copy.task, copy.branch.clone()))
        .collect();
    assert_eq!(
        left,
        vec![
            (first, Some("cf/T-1".to_owned())),
            (second, Some("cf/T-2".to_owned()))
        ]
    );
    let said = serde_json::to_value(&deleted).expect("json");
    assert_eq!(said["copies"][0]["folder"], "/copies/cf/T-1");
    assert!(said["copies"][0].get("removedAt").is_none());
    assert_eq!(said["copies"][1]["removedAt"], "x");
}

/// With no copy, the delete's line is today's: no `copies`.
#[test]
fn a_projects_delete_with_no_copy_says_none() {
    let mut w = world();
    w.set("UPDATE project SET state = 'suspended'");
    let deleted = w.ledger.delete_project(w.project).expect("deleted");
    assert!(serde_json::to_value(&deleted)
        .expect("json")
        .get("copies")
        .is_none());
}
