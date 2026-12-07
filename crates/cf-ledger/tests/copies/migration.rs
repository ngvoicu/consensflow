//! The migration's acceptance, as 0049's was: a populated ledger at its predecessor, 0
//! differences in what it held, every index and trigger as it was, and no row written.

use std::fs;

use cf_ledger::testing::{undo_migration_0051, undo_migration_0054};
use cf_ledger::{migrate, open_ledger, Ledger, NewTask, Options, MIGRATIONS, SCHEMA_VERSION};
use rusqlite::Connection;
use serde_json::{json, Value};

use crate::fixture::{numbers, world};

/// The step's migration is the 50th.
pub const COPIES: usize = 51;

/// A ledger as the build before left it, with what a populated one holds: two projects (one
/// with a lead), members, a backup, a session, tasks in several states with needs, messages,
/// conversations, events, and ids taken and deleted so that the sequences run ahead.
pub fn at_the_predecessor() -> Connection {
    let db = Connection::open_in_memory().expect("a database");
    migrate(&db, &MIGRATIONS[..COPIES - 1]).expect("the predecessor's schema");
    db.execute_batch(
        "INSERT INTO project (id, directory, name, state, created_at, updated_at, gate, own_hands, staff_rules, compaction)
           VALUES (1, '/work/app', 'app', 'open', '2026-11-01T10:00:00.000Z', '2026-11-01T10:00:00.000Z', 1, 1, 'be kind', 200000),
                  (2, '/work/site', 'site', 'suspended', '2026-11-02T10:00:00.000Z', '2026-11-02T10:00:00.000Z', 0, 0, NULL, NULL);
         INSERT INTO participant (id, project_id, handle, role, roles, harness, model, tier, created_at, left_at)
           VALUES (1, 1, 'human', 'human', '[]', NULL, NULL, NULL, '2026-11-01T10:00:00.000Z', NULL),
                  (2, 1, 'chief', 'chief', '[]', 'claude-code', 'apollo', NULL, '2026-11-01T10:00:00.000Z', NULL),
                  (3, 1, 'lead-1', 'lead', '[]', 'codex', 'gpt', NULL, '2026-11-01T10:00:00.000Z', NULL),
                  (4, 1, 'opus-high', 'worker', '[\"worker\",\"reviewer\"]', 'claude-code', 'opus', 'complex', '2026-11-01T10:01:00.000Z', NULL),
                  (5, 1, 'opus-high-b', 'worker', '[\"worker\"]', 'codex', 'gpt', 'complex', '2026-11-01T10:03:00.000Z', NULL),
                  (6, 2, 'chief', 'chief', '[]', 'pi', NULL, NULL, '2026-11-02T10:00:00.000Z', NULL);
         INSERT INTO lead (participant_id, scope, own_hands) VALUES (3, 'the site', 1);
         UPDATE participant SET backup_of = 4 WHERE id = 5;
         INSERT INTO participant (id, project_id, handle, role, roles, member_id, created_at)
           VALUES (7, 1, 'opus-high-amber-pine', 'worker', '[\"worker\"]', 4, '2026-11-01T10:06:00.000Z');
         INSERT INTO participant (id, project_id, handle, role, roles, created_at)
           VALUES (9, 2, 'temporary', 'worker', '[\"worker\"]', '2026-11-02T10:05:00.000Z');
         DELETE FROM participant WHERE id = 9;
         INSERT INTO task (id, project_id, number, title, body, requester_id, assignee_id, state, pool, tier, created_at, updated_at, added_by_id)
           VALUES (1, 1, 1, 'Build', 'Build the page', 2, 7, 'done', 'worker', 'complex', '2026-11-01T10:10:00.000Z', '2026-11-01T10:11:00.000Z', NULL),
                  (2, 1, 2, 'Review', 'Review T-1', 2, NULL, 'open', 'reviewer', 'complex', '2026-11-01T10:12:00.000Z', '2026-11-01T10:12:00.000Z', 3),
                  (3, 2, 1, 'Footer', 'Fix the footer', 6, 6, 'accepted', 'worker', 'standard', '2026-11-02T10:12:00.000Z', '2026-11-02T10:12:00.000Z', NULL);
         INSERT INTO task_need (task_id, needs_id) VALUES (2, 1);
         INSERT INTO message (id, project_id, recipient_id, sender_id, kind, task_id, body, state, created_at)
           VALUES (1, 1, 7, 2, 'task', 1, 'Build the page', 'delivered', '2026-11-01T10:10:00.000Z'),
                  (2, 1, 2, 7, 'question', 1, 'Which?', 'queued', '2026-11-01T10:11:00.000Z');
         INSERT INTO conversation (participant_id, harness, started_at) VALUES (7, 'claude-code', '2026-11-01T10:10:00.000Z');
         INSERT INTO event (project_id, at, kind, data) VALUES (1, '2026-11-01T10:00:00.000Z', 'project.created', '{}');",
    )
    .expect("a populated ledger");
    db
}

pub fn version(db: &Connection) -> i64 {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("the SQL of a test reads the ledger")
}

/// The tables a ledger has, each with its columns.
pub fn tables_of(db: &Connection) -> Vec<(String, Vec<String>)> {
    let names: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("read")
        .query_map([], |row| row.get(0))
        .expect("read")
        .map(Result::unwrap)
        .collect();
    names
        .into_iter()
        .map(|table| {
            let columns = db
                .prepare(&format!("PRAGMA table_info(\"{table}\")"))
                .expect("read")
                .query_map([], |row| row.get(1))
                .expect("read")
                .map(Result::unwrap)
                .collect();
            (table, columns)
        })
        .collect()
}

/// Every table's rows by rowid, each value with its type, by the columns given for it.
pub fn every_row(
    db: &Connection,
    tables: &[(String, Vec<String>)],
) -> Vec<(String, Vec<Vec<String>>)> {
    tables
        .iter()
        .map(|(table, columns)| {
            let quoted = columns
                .iter()
                .map(|column| format!("typeof(\"{column}\") || ':' || quote(\"{column}\")"))
                .collect::<Vec<_>>()
                .join(", ");
            // A table of no rowid (`task_need`) is read in the order of its columns.
            let order = columns
                .iter()
                .map(|column| format!("\"{column}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let rows = db
                .prepare(&format!(
                    "SELECT {quoted} FROM \"{table}\" ORDER BY {order}"
                ))
                .expect("read")
                .query_map([], |row| {
                    (0..columns.len())
                        .map(|at| row.get::<_, String>(at))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .expect("read")
                .map(Result::unwrap)
                .collect();
            (table.clone(), rows)
        })
        .collect()
}

pub fn schema(db: &Connection, kinds: &str) -> Vec<(String, String, String)> {
    db.prepare(&format!(
        "SELECT type, name, sql FROM sqlite_master WHERE type IN ({kinds}) AND sql IS NOT NULL ORDER BY name"
    ))
    .expect("read")
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .expect("read")
    .map(Result::unwrap)
    .collect()
}

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).expect(sql)
}

/// `tables` without the columns a later migration takes out on purpose
/// (`migrations/dropped.json`): 0054's `lead.removal_note_id`, which nothing ever wrote.
fn kept(mut tables: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    for (table, columns) in &mut tables {
        if table == "lead" {
            columns.retain(|column| column != "removal_note_id");
        }
    }
    tables
}

#[test]
fn the_migration_keeps_every_row_and_sequence_of_a_populated_ledger() {
    let db = at_the_predecessor();
    let tables = kept(tables_of(&db));
    let before = every_row(&db, &tables);
    let sequences = "SELECT name || ':' || seq FROM sqlite_sequence ORDER BY rowid";
    let ahead: Vec<String> = db
        .prepare(sequences)
        .expect("read")
        .query_map([], |row| row.get(0))
        .expect("read")
        .map(Result::unwrap)
        .collect();
    migrate(&db, &MIGRATIONS).expect("migrated");
    assert_eq!(version(&db), SCHEMA_VERSION as i64);
    assert_eq!(every_row(&db, &tables), before, "0 differences");
    let after: Vec<String> = db
        .prepare(sequences)
        .expect("read")
        .query_map([], |row| row.get(0))
        .expect("read")
        .map(Result::unwrap)
        .collect();
    assert_eq!(after, ahead, "each sequence");
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

#[test]
fn the_migration_adds_the_rows_places_and_writes_none() {
    let db = at_the_predecessor();
    migrate(&db, &MIGRATIONS).expect("migrated");
    for table in ["copy", "feature", "feature_landing", "feature_check"] {
        assert_eq!(
            count(&db, &format!("SELECT COUNT(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    // Off, empty and unsaid in every row there was.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM project WHERE copies != 0 OR build_folders != '[]'"
        ),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM participant WHERE copy_id IS NOT NULL"
        ),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM task WHERE copy_id IS NOT NULL OR here != 0 OR brought_head IS NOT NULL
               OR brought_into IS NOT NULL OR brought_at IS NOT NULL OR of_task IS NOT NULL OR feature_id IS NOT NULL"
        ),
        0
    );
}

#[test]
fn the_migration_keeps_each_index_and_trigger_and_adds_its_own() {
    let db = at_the_predecessor();
    let before = schema(&db, "'index', 'trigger'");
    migrate(&db, &MIGRATIONS[..COPIES]).expect("migrated");
    let after = schema(&db, "'index', 'trigger'");
    for held in &before {
        assert!(
            after.contains(held),
            "the predecessor's {} is as it was",
            held.1
        );
    }
    let mut new: Vec<&str> = after
        .iter()
        .filter(|object| !before.contains(object))
        .map(|object| object.1.as_str())
        .collect();
    new.sort_unstable();
    assert_eq!(
        new,
        [
            "copy_carried_kept",
            "copy_from",
            "copy_into",
            "copy_named_once",
            "copy_project",
            "copy_source_fixed",
            "copy_target_fixed",
            "copy_written_once",
            "feature_check_by",
            "feature_check_evidence",
            "feature_check_feature",
            "feature_check_kept",
            "feature_check_recorded",
            "feature_check_stays",
            "feature_check_written_once",
            "feature_copy",
            "feature_landing_by",
            "feature_landing_feature",
            "feature_landing_kept",
            "feature_landing_stays",
            "feature_landing_written_once",
            "participant_copy",
            "participant_copy_fixed",
            "task_copy",
            "task_feature",
            "task_of_task",
        ]
    );
}

#[test]
fn a_second_open_writes_nothing_and_an_older_build_refuses_the_ledger() {
    let home = tempfile::tempdir().expect("a home");
    let file = home.path().join("consensflow.db");
    at_the_predecessor()
        .execute("VACUUM INTO ?", [file.to_str().expect("a path")])
        .expect("a copy at the predecessor");
    open_ledger(&file, Options::default())
        .expect("migrated")
        .close()
        .expect("closed");
    let bytes = fs::read(&file).expect("the file");
    open_ledger(&file, Options::default())
        .expect("opened again")
        .close()
        .expect("closed");
    assert_eq!(fs::read(&file).expect("the file"), bytes);
    let raw = Connection::open(&file).expect("opens");
    assert_eq!(version(&raw), SCHEMA_VERSION as i64);
    let refused = migrate(&raw, &MIGRATIONS[..COPIES - 1]).expect_err("refused");
    assert_eq!(refused.code(), Some("ledger-newer"));
}

#[test]
fn the_undo_is_the_predecessors_schema_object_by_object() {
    let db = at_the_predecessor();
    let wanted = schema(&db, "'table', 'index', 'trigger'");
    let tables = tables_of(&db);
    let rows = every_row(&db, &tables);
    migrate(&db, &MIGRATIONS[..COPIES]).expect("migrated");
    undo_migration_0051(&db).expect("undone");
    db.execute_batch(&format!("PRAGMA user_version = {}", COPIES - 1))
        .expect("the predecessor's version");
    assert_eq!(schema(&db, "'table', 'index', 'trigger'"), wanted);
    assert_eq!(every_row(&db, &tables), rows);
}

/// Every view the board and `cf` read of project `project`, as JSON.
fn views(ledger: &Ledger, project: i64, tasks: i64) -> Value {
    let read = ledger.project(project).expect("read").expect("the project");
    let inboxes: Vec<Value> = read
        .participants
        .iter()
        .map(|participant| {
            serde_json::to_value(ledger.inbox(participant.id, 100).expect("read")).expect("json")
        })
        .collect();
    json!({
        "project": read,
        "board": ledger.board(project).expect("read"),
        "open": ledger.open_tasks(project).expect("read"),
        "tasks": (1..=tasks)
            .map(|number| serde_json::to_value(ledger.task(project, number).expect("read")).expect("json"))
            .collect::<Vec<_>>(),
        "inboxes": inboxes,
    })
}

/// A ledger the build's own operations filled (tasks at work, done, accepted, waiting for
/// another, a question), put back before the migration and migrated again: every row as it
/// was, and every view the same to the byte.
#[test]
fn a_rich_ledger_migrates_with_no_difference_in_a_row_or_a_view() {
    let mut w = world();
    let (one, _) = w.at_work("worker");
    w.finish(one);
    w.accept(one);
    let (two, _) = w.at_work("integrator");
    w.finish(two);
    let three = w
        .open_needing("reviewer", &[two])
        .expect("waits")
        .task
        .number;
    w.follow_up(one, &[]).expect("a follow-up");
    w.create(NewTask {
        from: "chief".into(),
        to: Some("chief".into()),
        needs: numbers(&[three]),
        body: "Land it".into(),
        ..NewTask::default()
    })
    .expect("the chief's step");
    let before = views(&w.ledger, w.project, 5);
    let project = w.project;
    let file = w.file();
    w.ledger.close_in_place().expect("closed");

    let raw = Connection::open(&file).expect("opens");
    undo_migration_0054(&raw).expect("undone");
    undo_migration_0051(&raw).expect("undone");
    raw.execute_batch(&format!("PRAGMA user_version = {}", COPIES - 1))
        .expect("the predecessor's version");
    let tables = kept(tables_of(&raw));
    let rows = every_row(&raw, &tables);
    drop(raw);

    let ledger = open_ledger(&file, Options::default()).expect("migrated");
    assert_eq!(every_row(ledger.sqlite(), &tables), rows);
    assert_eq!(
        serde_json::to_string(&views(&ledger, project, 5)).expect("json"),
        serde_json::to_string(&before).expect("json")
    );
}

#[test]
fn migration_0052_keeps_a_populated_0051_ledger() {
    let db = at_the_predecessor();
    migrate(&db, &MIGRATIONS[..51]).expect("0051");
    assert_eq!(version(&db), 51);
    let tables = tables_of(&db);
    let rows = every_row(&db, &tables);
    migrate(&db, &MIGRATIONS[..52]).expect("0052");
    assert_eq!(version(&db), 52);
    assert_eq!(every_row(&db, &tables), rows);
    let added = tables_of(&db);
    for name in ["landing_proposal", "landing_attempt"] {
        assert!(added.iter().any(|(table, _)| table == name), "{name}");
        let count: i64 = db
            .query_row(&format!("SELECT count(*) FROM {name}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{name}");
    }
}
