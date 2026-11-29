//! What the tables themselves hold, whatever operation writes them: each constraint, trigger
//! and default, on a migrated ledger with a project, a feature and its rows.

use cf_ledger::{migrate, MIGRATIONS};
use rusqlite::Connection;

use crate::migration::at_the_predecessor;

/// The populated ledger migrated, with foreign keys on as the ledger keeps them, and: copy 1
/// (the feature's, made for T-4), copy 2 (a task's, from and into it), the feature T-4 owned
/// by lead-1, a review T-5, T-6 under T-4, a landing and two checks (one naming T-5).
fn seeded() -> Connection {
    let db = at_the_predecessor();
    migrate(&db, &MIGRATIONS).expect("migrated");
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO task (id, project_id, number, title, body, requester_id, assignee_id, state, created_at, updated_at)
           VALUES (4, 1, 4, 'Feature', 'The feature', 2, 3, 'working', 'x', 'x');
         INSERT INTO copy (id, project_id, task_number, created_at) VALUES (1, 1, 4, 'x');
         INSERT INTO copy (id, project_id, task_number, from_copy_id, into_copy_id, created_at)
           VALUES (2, 1, 6, 1, 1, 'x');
         INSERT INTO feature (task_id, copy_id) VALUES (4, 1);
         INSERT INTO task (id, project_id, number, title, body, requester_id, state, pool, tier, created_at, updated_at, feature_id)
           VALUES (5, 1, 5, 'Review', 'Review', 2, 'cancelled', 'reviewer', 'complex', 'x', 'x', NULL),
                  (6, 1, 6, 'Part', 'A part', 3, 'open', 'worker', 'complex', 'x', 'x', 4);
         UPDATE task SET copy_id = 2, of_task = 4 WHERE id = 6;
         UPDATE participant SET left_at = NULL WHERE id = 7;
         INSERT INTO participant (id, project_id, handle, role, roles, member_id, copy_id, created_at)
           VALUES (20, 1, 'opus-high-new', 'worker', '[\"worker\"]', 4, 2, 'x');
         INSERT INTO feature_landing (id, feature_id, head, branch, target_was, by_id, at)
           VALUES (1, 4, 'abc', 'main', 'def', 3, 'x');
         INSERT INTO feature_check (id, feature_id, head, result, by_id, evidence_task_id, words, recorded_by_id, at)
           VALUES (1, 4, 'abc', 'passed', 2, 5, 'ran it', 2, 'x'),
                  (2, 4, 'abc', 'failed', 2, NULL, 'broke', 2, 'x');",
    )
    .expect("the rows");
    db
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .expect("read")
}

/// The statement is refused, with these words among what SQLite says.
fn refused(db: &Connection, sql: &str, words: &str) {
    let failed = db.execute_batch(sql).expect_err(sql).to_string();
    assert!(failed.contains(words), "{sql}: {failed}");
}

#[test]
fn the_defaults_and_checks_of_the_new_columns() {
    let db = seeded();
    let (brings_in, carried, free_build, busy): (i64, String, i64, Option<String>) = db
        .query_row(
            "SELECT brings_in, carried, free_build, busy FROM copy WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("read");
    assert_eq!(
        (brings_in, carried.as_str(), free_build, busy),
        (1, "[]", 0, None)
    );
    for sql in [
        "UPDATE project SET copies = 2 WHERE id = 1",
        "UPDATE task SET here = 2 WHERE id = 6",
        "UPDATE copy SET brings_in = 2 WHERE id = 1",
        "UPDATE copy SET busy = 'merge' WHERE id = 1",
        "INSERT INTO feature_check (feature_id, head, result, by_id, words, recorded_by_id, at) VALUES (4, 'a', 'maybe', 2, 'w', 2, 'x')",
    ] {
        refused(&db, sql, "CHECK constraint failed");
    }
    for busy in ["accept", "remove", "land"] {
        db.execute("UPDATE copy SET busy = ? WHERE id = 1", [busy])
            .expect("a mark");
    }
}

#[test]
fn a_sessions_copy_is_never_changed_given_or_taken() {
    let db = seeded();
    let words = "a session never changes folder";
    refused(
        &db,
        "UPDATE participant SET copy_id = 1 WHERE id = 20",
        words,
    );
    refused(
        &db,
        "UPDATE participant SET copy_id = NULL WHERE id = 20",
        words,
    );
    refused(
        &db,
        "UPDATE participant SET copy_id = 2 WHERE id = 7",
        words,
    );
    // The same value, and another column, are as before.
    db.execute_batch(
        "UPDATE participant SET copy_id = 2 WHERE id = 20;
         UPDATE participant SET left_at = 'y' WHERE id = 20;",
    )
    .expect("no change of folder");
}

#[test]
fn a_copy_is_named_once_and_keeps_where_it_is_brought_into() {
    let db = seeded();
    db.execute_batch("UPDATE copy SET folder = '/c/T-6', branch = 'cf/T-6', base = 'abc', named_at = 'x' WHERE id = 2")
        .expect("named");
    let words = "a copy keeps its folder, its branch and its base";
    for column in ["folder", "branch", "base"] {
        refused(
            &db,
            &format!("UPDATE copy SET {column} = 'other' WHERE id = 2"),
            words,
        );
        refused(
            &db,
            &format!("UPDATE copy SET {column} = NULL WHERE id = 2"),
            words,
        );
    }
    db.execute_batch("UPDATE copy SET made_at = 'x', folder = '/c/T-6' WHERE id = 2")
        .expect("the same name, and another column");
    let kept = "a copy keeps where it is brought into";
    refused(
        &db,
        "UPDATE copy SET into_copy_id = NULL WHERE id = 2",
        kept,
    );
    refused(&db, "UPDATE copy SET into_copy_id = 2 WHERE id = 2", kept);
    refused(&db, "UPDATE copy SET into_copy_id = 2 WHERE id = 1", kept);
}

#[test]
fn a_landing_and_a_check_are_kept_as_they_happened() {
    let db = seeded();
    let landing = "a landing is kept as it happened";
    let check = "a check is kept as it was recorded";
    for column in ["head", "branch", "target_was", "at"] {
        refused(
            &db,
            &format!("UPDATE feature_landing SET {column} = 'z' WHERE id = 1"),
            landing,
        );
    }
    refused(
        &db,
        "UPDATE feature_landing SET by_id = 2 WHERE id = 1",
        landing,
    );
    for sql in [
        "UPDATE feature_check SET head = 'z' WHERE id = 1",
        "UPDATE feature_check SET result = 'failed' WHERE id = 1",
        "UPDATE feature_check SET words = 'z' WHERE id = 1",
        "UPDATE feature_check SET by_id = 3 WHERE id = 1",
        "UPDATE feature_check SET recorded_by_id = 3 WHERE id = 1",
        "UPDATE feature_check SET at = 'z' WHERE id = 1",
        "UPDATE feature_check SET feature_id = 1 WHERE id = 1",
        "UPDATE feature_check SET id = 9 WHERE id = 1",
        // Evidence is taken away only: never changed, never given, never with anything else.
        "UPDATE feature_check SET evidence_task_id = 6 WHERE id = 1",
        "UPDATE feature_check SET evidence_task_id = 6 WHERE id = 2",
        "UPDATE feature_check SET evidence_task_id = NULL, words = 'z' WHERE id = 1",
        // A change of nothing is a change too: nothing writes these rows again.
        "UPDATE feature_check SET evidence_task_id = NULL WHERE id = 2",
    ] {
        refused(&db, sql, check);
    }
    db.execute_batch("UPDATE feature_check SET evidence_task_id = NULL WHERE id = 1")
        .expect("the evidence's task went");
}

#[test]
fn a_landing_and_a_check_go_only_with_their_feature() {
    let db = seeded();
    refused(
        &db,
        "DELETE FROM feature_landing",
        "a landing is kept as it happened",
    );
    refused(
        &db,
        "DELETE FROM feature_check",
        "a check is kept as it was recorded",
    );
    // The evidence's task goes alone: the check stays, without it.
    db.execute_batch("DELETE FROM task WHERE id = 5")
        .expect("deleted");
    assert_eq!(count(&db, "feature_check"), 2);
    // The feature's own task goes: they go with it, and what is under it is under none.
    db.execute_batch("DELETE FROM task WHERE id = 4")
        .expect("deleted");
    assert_eq!(
        (
            count(&db, "feature"),
            count(&db, "feature_landing"),
            count(&db, "feature_check")
        ),
        (0, 0, 0)
    );
    let (under, of): (Option<i64>, Option<i64>) = db
        .query_row(
            "SELECT feature_id, of_task FROM task WHERE id = 6",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read");
    assert_eq!((under, of), (None, None));
    // A finished task's row goes, and its copy stays.
    db.execute_batch("DELETE FROM task WHERE id = 6")
        .expect("deleted");
    assert_eq!(count(&db, "copy"), 2);
    // A copy's row alone cannot go while a session works in it.
    refused(&db, "DELETE FROM copy WHERE id = 2", "FOREIGN KEY");
}

/// A project's delete takes every one of them, whichever of the review's row and the
/// feature's is deleted first: here the review a check names is older than the feature.
#[test]
fn a_project_with_copies_a_feature_and_a_check_deletes_whole() {
    let db = seeded();
    db.execute_batch(
        "INSERT INTO task (id, project_id, number, title, body, requester_id, state, created_at, updated_at)
           VALUES (-1, 1, 99, 'Early review', 'r', 2, 'cancelled', 'x', 'x');
         INSERT INTO feature_check (feature_id, head, result, by_id, evidence_task_id, words, recorded_by_id, at)
           VALUES (4, 'abc', 'passed', 2, -1, 'ran it', 2, 'x');",
    )
    .expect("a check of a review older than the feature");
    db.execute_batch("DELETE FROM project WHERE id = 1")
        .expect("the project goes");
    for table in ["copy", "feature", "feature_landing", "feature_check"] {
        assert_eq!(count(&db, table), 0, "{table}");
    }
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("read"),
        0
    );
}

#[test]
fn a_landing_and_a_check_are_never_written_over() {
    let db = seeded();
    for (sql, words) in [
        ("INSERT OR REPLACE INTO feature_landing (id, feature_id, head, branch, target_was, by_id, at)
            VALUES (1, 4, 'other', 'main', 'def', 3, 'x')", "a landing is kept as it happened"),
        ("REPLACE INTO feature_check (id, feature_id, head, result, by_id, words, recorded_by_id, at)
            VALUES (2, 4, 'abc', 'passed', 2, 'ran it', 2, 'x')", "a check is kept as it was recorded"),
        ("INSERT OR IGNORE INTO feature_check (id, feature_id, head, result, by_id, words, recorded_by_id, at)
            VALUES (2, 4, 'abc', 'passed', 2, 'ran it', 2, 'x')", "a check is kept as it was recorded"),
        ("UPDATE OR REPLACE feature_landing SET id = 1 WHERE id = 1", "a landing is kept as it happened"),
    ] {
        refused(&db, sql, words);
    }
    // The next row is written as any is.
    db.execute_batch(
        "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
           VALUES (4, 'ghi', 'main', 'abc', 3, 'x');
         INSERT INTO feature_check (feature_id, head, result, by_id, words, recorded_by_id, at)
           VALUES (4, 'ghi', 'passed', 2, 'ran it', 2, 'x');",
    )
    .expect("another landing and another check");
    let (head, result): (String, String) = db
        .query_row(
            "SELECT (SELECT head FROM feature_landing WHERE id = 1),
                    (SELECT result FROM feature_check WHERE id = 2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read");
    assert_eq!((head.as_str(), result.as_str()), ("abc", "failed"));
}

#[test]
fn a_copy_keeps_where_it_starts_from_and_that_it_was_named() {
    let db = seeded();
    // From the write: before any name.
    let starts = "a copy keeps where it starts from";
    refused(&db, "UPDATE copy SET from_copy_id = 2 WHERE id = 2", starts);
    refused(
        &db,
        "UPDATE copy SET from_copy_id = NULL WHERE id = 2",
        starts,
    );
    refused(
        &db,
        "UPDATE copy SET start_from = 'cf/T-9' WHERE id = 2",
        starts,
    );
    db.execute_batch("UPDATE copy SET folder = '/c/T-6', branch = 'cf/T-6', base = 'abc', named_at = 'x' WHERE id = 2")
        .expect("named");
    // Named stays named: the folder cannot be freed for a second naming.
    for named_at in ["NULL", "'y'"] {
        refused(
            &db,
            &format!("UPDATE copy SET named_at = {named_at} WHERE id = 2"),
            "a copy keeps its folder, its branch and its base",
        );
    }
    // Nor written over whole.
    refused(
        &db,
        "INSERT OR REPLACE INTO copy (id, project_id, task_number, folder, created_at)
           VALUES (2, 1, 6, '/other', 'x')",
        "a copy is written once",
    );
}

#[test]
fn a_copys_history_of_carried_paths_only_grows() {
    let db = seeded();
    db.execute_batch("UPDATE copy SET carried_ever = '[\"A.txt\"]' WHERE id = 2")
        .expect("carried");
    for shrunk in ["[]", "[\"B.txt\"]"] {
        refused(
            &db,
            &format!("UPDATE copy SET carried_ever = '{shrunk}' WHERE id = 2"),
            "a copy keeps every path it was given",
        );
    }
    db.execute_batch("UPDATE copy SET carried_ever = '[\"A.txt\",\"B.txt\"]' WHERE id = 2")
        .expect("more");
}
