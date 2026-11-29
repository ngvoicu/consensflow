//! A project's delete stays quick however much it holds: SQLite looks for the rows that name
//! each row it deletes, so every reference has an index, or a delete of N tasks reads the task
//! table N times.

use std::time::{Duration, Instant};

use cf_ledger::{migrate, MIGRATIONS};
use rusqlite::Connection;

use crate::fixture::world;
use crate::migration::at_the_predecessor;

/// 12,000 cancelled tasks, copies off and no feature (the review's fixture). With the
/// references indexed it takes a fraction of a second; with one of the task's two own
/// references unindexed, half a minute. The bound sits between, for a slow runner.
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
    let began = Instant::now();
    let deleted = w.ledger.delete_project(w.project).expect("deleted");
    let took = began.elapsed();
    println!("{TASKS} tasks deleted in {took:?}");
    assert_eq!(deleted.tasks, TASKS);
    assert!(took < Duration::from_secs(5), "{took:?}");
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
