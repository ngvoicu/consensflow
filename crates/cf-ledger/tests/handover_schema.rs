//! Migration 0054 (leads step 10a): `handover` and `inherited`, and `lead.removal_note_id` taken
//! out. M1: a populated ledger at 0053 keeps every row; the undo gives the predecessor's schema
//! back. M2: an older build refuses a 0054 ledger. M3: a project with handovers is deleted whole
//! with its keys on, and the tables' triggers keep each row as it happened.

#![allow(clippy::expect_used)]

use cf_ledger::testing::{retire_for_tests, undo_migration_0054};
use cf_ledger::{
    migrate, open_ledger, Ledger, NewChief, NewLead, NewMember, NewProject, Options, MIGRATIONS,
    SCHEMA_VERSION,
};
use rusqlite::Connection;

const HANDOVER: usize = 54;

fn version(db: &Connection) -> i64 {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("the version")
}

fn lead(scope: &str) -> NewLead {
    NewLead {
        harness: "codex".into(),
        model: None,
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    }
}

/// A project with a chief, two leads, a member and a delivered question of the member's to the
/// first lead.
fn populated(ledger: &mut Ledger) -> (i64, i64, i64, i64) {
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
            leads: vec![lead("the site"), lead("the api")],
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
        .expect("a project")
        .id;
    let id = |handle: &str| -> i64 {
        ledger
            .sqlite()
            .query_row(
                "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
                rusqlite::params![project, handle],
                |row| row.get(0),
            )
            .expect(handle)
    };
    let (one, two, zeus) = (id("lead-1"), id("lead-2"), id("zeus"));
    ledger
        .sqlite()
        .execute(
            "INSERT INTO message (project_id, recipient_id, sender_id, kind, body, state,
                                  created_at, delivered_at)
             VALUES (?1, ?2, ?3, 'question', 'Which?', 'delivered', '2026-12-07T00:00:00.000Z',
                     '2026-12-07T00:00:00.000Z')",
            [project, one, zeus],
        )
        .expect("a question");
    let question = ledger.sqlite().last_insert_rowid();
    (project, one, two, question)
}

fn tables(db: &Connection) -> Vec<(String, Vec<String>)> {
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
                .query_map([], |row| row.get::<_, String>(1))
                .expect("read")
                .map(Result::unwrap)
                .filter(|column| !(table == "lead" && column == "removal_note_id"))
                .collect();
            (table, columns)
        })
        .collect()
}

fn rows(db: &Connection, tables: &[(String, Vec<String>)]) -> Vec<(String, Vec<String>)> {
    tables
        .iter()
        .map(|(table, columns)| {
            let quoted = columns
                .iter()
                .map(|column| format!("quote(\"{column}\")"))
                .collect::<Vec<_>>()
                .join(" || '|' || ");
            let rows = db
                .prepare(&format!("SELECT {quoted} FROM \"{table}\" ORDER BY 1"))
                .expect("read")
                .query_map([], |row| row.get(0))
                .expect("read")
                .map(Result::unwrap)
                .collect();
            (table.clone(), rows)
        })
        .collect()
}

fn schema(db: &Connection) -> Vec<(String, String)> {
    db.prepare("SELECT name, sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
        .expect("read")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("read")
        .map(Result::unwrap)
        .collect()
}

/// A second project the leads coordinate with no chief, one of them removed before step 10.
fn no_chief(ledger: &mut Ledger) -> i64 {
    let project = ledger
        .create_project(&NewProject {
            directory: "/work/site".to_owned(),
            name: "site".to_owned(),
            chief: None,
            leads: vec![lead("the pages"), lead("the feed")],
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
        .expect("a project with no chief")
        .id;
    ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-01T00:00:00.000Z'
              WHERE project_id = ? AND handle = 'lead-2'",
            [project],
        )
        .expect("a lead removed");
    project
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .expect("a count")
}

/// M1: a populated ledger at 0053 (leads in and removed, a project with no chief, a lead whose
/// `removal_note_id` is not null) migrates to 0054: `lead` keeps its rows in its three columns,
/// both new tables are empty, every other row is equal, and a second open writes nothing. The
/// undo is the predecessor's schema, and 0054 runs again.
#[test]
fn a_populated_0053_ledger_migrates_keeping_every_row_and_the_undo_runs_back() {
    let home = tempfile::tempdir().expect("a home");
    let file = home.path().join("consensflow.db");
    let mut ledger = open_ledger(&file, Options::default()).expect("a ledger");
    let (_, _, two, question) = populated(&mut ledger);
    no_chief(&mut ledger);
    ledger.close().expect("closed");
    let db = Connection::open(&file).expect("opens");
    undo_migration_0054(&db).expect("undone");
    db.execute_batch(&format!(
        "PRAGMA user_version = {};
         UPDATE lead SET removal_note_id = {question} WHERE participant_id = {two};",
        HANDOVER - 1
    ))
    .expect("the predecessor, a note on a lead");
    let predecessor = schema(&db);
    let columns = tables(&db);
    let before = rows(&db, &columns);
    assert!(before.iter().any(|(t, r)| t == "lead" && r.len() == 4));
    migrate(&db, &MIGRATIONS).expect("migrated");
    assert_eq!(version(&db), SCHEMA_VERSION as i64);
    assert_eq!(rows(&db, &columns), before, "every row kept");
    let lead: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('lead')")
        .expect("read")
        .query_map([], |row| row.get(0))
        .expect("read")
        .map(Result::unwrap)
        .collect();
    assert_eq!(lead, ["participant_id", "scope", "own_hands"]);
    for table in ["handover", "inherited"] {
        assert_eq!(count(&db, table), 0, "the migration writes no {table} row");
    }
    let events = count(&db, "event");
    drop(db);
    let ledger = open_ledger(&file, Options::default()).expect("a second open");
    assert_eq!(
        rows(ledger.sqlite(), &columns),
        before,
        "a second open writes nothing"
    );
    assert_eq!(count(ledger.sqlite(), "event"), events);
    ledger.close().expect("closed");
    let db = Connection::open(&file).expect("opens");
    undo_migration_0054(&db).expect("undone again");
    db.execute_batch(&format!("PRAGMA user_version = {}", HANDOVER - 1))
        .expect("the predecessor's version");
    assert_eq!(
        schema(&db),
        predecessor,
        "the predecessor's schema, object by object"
    );
    migrate(&db, &MIGRATIONS).expect("migrated again");
    assert_eq!(version(&db), SCHEMA_VERSION as i64);
    let fk: i64 = db
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .expect("checked");
    assert_eq!(fk, 0);
}

/// M1: a build that knows 0053 refuses a 0054 ledger and leaves it as it is.
#[test]
fn an_older_build_refuses_a_0054_ledger() {
    let db = Connection::open_in_memory().expect("a database");
    migrate(&db, &MIGRATIONS[..HANDOVER]).expect("0054");
    let refused = migrate(&db, &MIGRATIONS[..HANDOVER - 1]).expect_err("refused");
    assert_eq!(
        (refused.code(), refused.to_string()),
        (
            Some("ledger-newer"),
            format!(
                "this home was written by a newer ConsensFlow (schema {HANDOVER}; this build knows {})",
                HANDOVER - 1
            )
        )
    );
    assert_eq!(version(&db), HANDOVER as i64);
}

fn refused(db: &Connection, sql: &str, words: &str) {
    let error = db.execute_batch(sql).expect_err(sql);
    assert!(error.to_string().contains(words), "{sql}: {error}");
}

fn id_of(db: &Connection, project: i64, handle: &str) -> i64 {
    db.query_row(
        "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
        rusqlite::params![project, handle],
        |row| row.get(0),
    )
    .expect(handle)
}

/// M2: a project with a split handover, a chained one and inherited questions is deleted whole,
/// foreign keys on.
#[test]
fn a_project_with_split_and_chained_handovers_is_deleted_whole() {
    let home = tempfile::tempdir().expect("a home");
    let mut ledger =
        open_ledger(&home.path().join("consensflow.db"), Options::default()).expect("a ledger");
    let (project, one, two, question) = populated(&mut ledger);
    let feature = ledger
        .open_feature(
            project,
            &cf_ledger::NewFeature {
                owner: "lead-1".into(),
                requester: "lead-1".into(),
                brief: "The site".into(),
                no_copy_because: Some("no git".into()),
                ..cf_ledger::NewFeature::default()
            },
        )
        .expect("a feature")
        .number;
    let db = ledger.sqlite();
    let feature: i64 = db
        .query_row(
            "SELECT id FROM task WHERE project_id = ? AND number = ?",
            [project, feature],
            |row| row.get(0),
        )
        .expect("its id");
    let chief = id_of(db, project, "chief");
    retire_for_tests(&mut ledger, project, one, &[(feature, chief)], two).expect("a split");
    retire_for_tests(&mut ledger, project, two, &[], chief).expect("a chain");
    let db = ledger.sqlite();
    assert_eq!(count(db, "handover"), 3);
    let hops: i64 = db
        .query_row(
            "SELECT MAX(hop) FROM inherited WHERE question_id = ?",
            [question],
            |row| row.get(0),
        )
        .expect("its hops");
    assert_eq!(hops, 2);
    let keys: i64 = db
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .expect("read");
    assert_eq!(keys, 1);
    ledger
        .set_project_state(project, "suspended")
        .expect("closed");
    ledger.delete_project(project).expect("deleted, keys on");
    let db = ledger.sqlite();
    for table in ["handover", "inherited", "participant", "message", "lead"] {
        assert_eq!(count(db, table), 0, "{table}");
    }
}

/// M3: the triggers keep a removal's rows as they happened. An inheritor is a coordinator still
/// in the same project, never itself; one `rest` a removal; no row changed or deleted while its
/// participants are there; hops in order, from who holds the question.
#[test]
fn the_triggers_keep_a_handover_as_it_happened() {
    let home = tempfile::tempdir().expect("a home");
    let mut ledger =
        open_ledger(&home.path().join("consensflow.db"), Options::default()).expect("a ledger");
    let (project, one, two, question) = populated(&mut ledger);
    let other = no_chief(&mut ledger);
    retire_for_tests(&mut ledger, project, one, &[], two).expect("retired");
    let db = ledger.sqlite();
    let (chief, zeus) = (id_of(db, project, "chief"), id_of(db, project, "zeus"));
    let elsewhere = id_of(db, other, "lead-1");
    let hop: (i64, i64, i64) = db
        .query_row(
            "SELECT hop, left_id, to_id FROM inherited WHERE question_id = ?",
            [question],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the question's hop");
    assert_eq!(hop, (1, one, two));
    let heir = "an inheritor is a coordinator still in the project";
    let insert = |left: i64, to: i64, rest: i64| {
        format!("INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({left}, {to}, {rest}, 0)")
    };
    refused(db, &insert(chief, one, 1), heir);
    refused(db, &insert(two, zeus, 1), heir);
    refused(db, &insert(two, elsewhere, 1), heir);
    refused(db, &insert(two, two, 1), "handover_other_check");
    refused(db, &insert(one, chief, 1), "UNIQUE");
    let kept = "a handover is kept as it happened";
    refused(db, "UPDATE handover SET rest = 0", kept);
    refused(db, &format!("UPDATE handover SET to_id = {chief}"), kept);
    refused(db, "UPDATE handover SET after_id = after_id + 1", kept);
    db.execute_batch("UPDATE handover SET first_read_at = '2026-12-08T00:00:00.000Z'")
        .expect("its first read is written once");
    refused(
        db,
        "UPDATE handover SET first_read_at = '2026-12-09T00:00:00.000Z'",
        kept,
    );
    refused(db, "DELETE FROM handover", kept);
    let held = "an inherited question is kept as it happened";
    refused(db, "UPDATE inherited SET to_id = to_id", held);
    refused(db, "DELETE FROM inherited", held);
    let from = "a question is inherited from who holds it";
    let hop = |hop: i64, left: i64, to: i64| {
        format!("INSERT INTO inherited (question_id, hop, left_id, to_id) VALUES ({question}, {hop}, {left}, {to})")
    };
    refused(db, &hop(3, two, chief), from);
    refused(db, &hop(2, one, chief), from);
    refused(db, &hop(1, one, two), "");
}
