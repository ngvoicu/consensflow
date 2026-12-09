//! A ledger 3.0.5 wrote, opened by this build: the update Stable's users take. 3.0.5 is the
//! last stable release, and its ledger is at schema 19: the first 19 migrations, which this
//! build ships byte for byte as 3.0.5 did (`schema.rs` pins each by its SHA-256). Since 3.0.7 is
//! Stable's own update bridge, a 3.0.5 home goes straight from 19 to this build's schema, every
//! migration between run in one start.
//!
//! The ledger here is made as 3.0.5 made it (its migrations, in WAL) and filled with rows as
//! 3.0.5's own writers put them: two projects (one suspended), the human, chiefs on saved agents
//! (one switched), members on agents 0031 knows and one it does not, their windows (one ended),
//! a member who left, conversations with native sessions and their copied transcripts, a task in
//! each of the nine states 3.0.5 has, needs between them, the five kinds of message in six of the
//! seven states (all but `delivering`, which no closed ledger holds), a carried one and urgent
//! ones, and the events 3.0.5 logs, one of them over 0020's ceiling. Then `open_ledger` opens it.
//! It holds that:
//!
//! - the ledger is at this build's schema, `integrity_check` says `ok` and `foreign_key_check`
//!   finds nothing;
//! - every row 3.0.5 wrote is there, each of its columns as it was, but for what the update is
//!   made to change, each held to what it is made to be: the event 0020 cuts; the handles of the
//!   members 0031 knows the agent of and of their windows (0031 and 0033's renames, HMD-12),
//!   each member keeping the name 3.0.5 gave it as its agent and each window the name it drew;
//!   and the task that waited for an answer already on its way, which works again
//!   (`reconcile_answered_on_open`);
//! - the only rows the first start adds are the chief's note of the task that waits for a
//!   cancelled one (`note_stranded_waits`) and the events of that note and of that move;
//! - the store reads every project, board, task, participant's messages and staff;
//! - a second start changes nothing: every row of every table is as the first left it, the
//!   ledger's file is byte for byte as it was, and no WAL is left.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cf_base::time::Clock;
use cf_ledger::{migrate, open_ledger, Options, MIGRATIONS, SCHEMA_VERSION};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use serde_json::{json, Value};

/// 3.0.5's schema: the version its ledger is at.
const SCHEMA_OF_3_0_5: usize = 19;

/// The tables of a 3.0.5 ledger, each with what names a row of it.
const TABLES: [(&str, &str); 8] = [
    ("project", "id"),
    ("participant", "id"),
    ("conversation", "id"),
    ("task", "id"),
    ("task_need", "task_id, needs_id"),
    ("message", "id"),
    ("transcript", "conversation_id, item_id"),
    ("event", "id"),
];

struct Fixed;

impl Clock for Fixed {
    fn now_ms(&mut self) -> i64 {
        // 2026-12-09, after every row of the ledger.
        1_796_800_000_000
    }
}

fn options() -> Options {
    let mut at = 0;
    Options {
        clock: Box::new(Fixed),
        names: Box::new(move || {
            at += 1;
            format!("window-{at}")
        }),
        trace: Box::new(|_| {}),
    }
}

/// A big conversation event, as 3.0.5 logged one (a role text of a harness that sent a long
/// one): over 0020's ceiling of 4096 bytes.
fn oversized_event() -> String {
    json!({
        "conversation": 4,
        "participant": "calliope-river",
        "roleText": "r".repeat(5000),
    })
    .to_string()
}

/// The rows, as 3.0.5's writers put them (`staff.rs`, `staff/sessions.rs`, `projects.rs`,
/// `tasks.rs`, `messages.rs`, `conversations/transcripts.rs` at `v3.0.5`): a member's handle is
/// its saved agent's name, a window's that name and the name it drew, times are the store's ISO
/// form, and every role list is JSON.
const ROWS_OF_3_0_5: &str = r#"
INSERT INTO project (id, directory, name, state, gate, created_at, updated_at, wake_up_on, wake_up_every_ms, wake_up_text, specs, specs_folder, specs_variant, description) VALUES
  (1, '/Users/someone/Projects/app', 'app', 'open', 1, '2026-10-20T09:00:00.000Z', '2026-10-24T17:00:00.000Z', 1, 1800000, 'Look at the board.', 1, '.specs', 'tdd', 'The app and its site.'),
  (2, '/Users/someone/Projects/site', 'site', 'suspended', 0, '2026-10-21T08:00:00.000Z', '2026-10-22T08:00:00.000Z', 0, 3600000, NULL, NULL, NULL, NULL, NULL);

INSERT INTO participant (id, project_id, handle, role, roles, agent, harness, tier, member_id, out_until, out_since, created_at, left_at, switched_from_harness, switched_from_agent, switched_from_cut, designer) VALUES
  (1, 1, 'human', 'human', '[]', NULL, NULL, NULL, NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (2, 1, 'chief', 'chief', '[]', 'calliope', 'claude-code', NULL, NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', NULL, 'codex', 'hyperion', 0, 0),
  (3, 1, 'calliope', 'worker', '["worker"]', 'calliope', 'claude-code', 'complex', NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (4, 1, 'calliope-river', 'worker', '["worker"]', 'calliope', 'claude-code', 'complex', 3, NULL, NULL, '2026-10-20T09:10:00.000Z', NULL, NULL, NULL, 0, 0),
  (5, 1, 'phaethon', 'worker', '["worker","reviewer"]', 'phaethon', 'codex', 'standard', NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (6, 1, 'phaethon-stone', 'worker', '["worker","reviewer"]', 'phaethon', 'codex', 'standard', 5, NULL, NULL, '2026-10-20T09:20:00.000Z', '2026-10-21T12:00:00.000Z', NULL, NULL, 0, 0),
  (7, 1, 'osiris', 'tester', '["tester"]', 'osiris', 'devin', 'critical', NULL, '2026-10-25T00:00:00.000Z', '2026-10-24T16:00:00.000Z', '2026-10-20T09:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (8, 1, 'mystery', 'worker', '["worker"]', 'mystery', 'pi', 'light', NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (9, 1, 'clio', 'advisor', '["advisor"]', 'clio', 'claude-code', 'critical', NULL, NULL, NULL, '2026-10-20T09:00:00.000Z', '2026-10-23T09:00:00.000Z', NULL, NULL, 0, 0),
  (10, 2, 'human', 'human', '[]', NULL, NULL, NULL, NULL, NULL, NULL, '2026-10-21T08:00:00.000Z', NULL, NULL, NULL, 0, 0),
  (11, 2, 'chief', 'chief', '[]', 'hyperion', 'codex', NULL, NULL, NULL, NULL, '2026-10-21T08:00:00.000Z', NULL, NULL, NULL, 0, 0);

INSERT INTO conversation (id, participant_id, harness, native_session, started_at, ended_at, role_text) VALUES
  (1, 2, 'codex', '019a0000-0000-7000-8000-000000000001', '2026-10-20T09:00:00.000Z', '2026-10-20T11:00:00.000Z', 'You are the chief of staff.'),
  (2, 2, 'claude-code', '3f1c2a4e-0000-4000-8000-000000000002', '2026-10-20T11:00:00.000Z', NULL, 'You are the chief of staff.'),
  (3, 6, 'codex', '019a0000-0000-7000-8000-000000000003', '2026-10-20T09:20:00.000Z', '2026-10-21T12:00:00.000Z', NULL),
  (4, 4, 'claude-code', '3f1c2a4e-0000-4000-8000-000000000004', '2026-10-20T09:10:00.000Z', NULL, 'You carry out tasks for this project''s chief.'),
  (5, 11, 'codex', '019a0000-0000-7000-8000-000000000005', '2026-10-21T08:00:00.000Z', '2026-10-22T08:00:00.000Z', NULL);

INSERT INTO transcript (conversation_id, item_id, seq, role, text, complete, at, copied_at) VALUES
  (2, 'a1', 1, 'user', '[ConsensFlow m-1] Plan the release.', 1, '2026-10-20T11:00:01.000Z', '2026-10-20T11:00:05.000Z'),
  (2, 'a2', 2, 'assistant', 'I will split it in three tasks.', 1, '2026-10-20T11:00:09.000Z', '2026-10-20T11:00:10.000Z'),
  (2, 'a3', 3, 'tool', 'cf task add …', 1, '2026-10-20T11:00:12.000Z', '2026-10-20T11:00:13.000Z'),
  (4, 'b1', 1, 'user', '[ConsensFlow m-3 · T-3] Build the page.', 1, '2026-10-20T09:11:00.000Z', '2026-10-20T09:11:02.000Z'),
  (4, 'b2', 2, 'assistant', 'Working on it', 0, NULL, '2026-10-20T09:12:00.000Z'),
  (3, 'c1', 1, 'custom', 'compacted', 1, '2026-10-21T10:00:00.000Z', '2026-10-21T10:00:01.000Z');

INSERT INTO task (id, project_id, number, title, body, requester_id, assignee_id, state, pool, tier, purpose, created_at, updated_at, taken_from_id, held_until, deleted_at, paused_at, stop_seq) VALUES
  (1, 1, 1, 'Write the notes', 'Once the old page is gone.', 2, NULL, 'open', 'worker', 'standard', NULL, '2026-10-20T11:01:00.000Z', '2026-10-20T11:01:00.000Z', NULL, NULL, NULL, NULL, 0),
  (2, 1, 2, 'Ship the page', 'After the build.', 2, 3, 'queued', 'worker', 'complex', NULL, '2026-10-20T11:02:00.000Z', '2026-10-20T11:02:00.000Z', NULL, NULL, NULL, NULL, 0),
  (3, 1, 3, 'Build the page', 'The settings page.', 2, 3, 'working', 'worker', 'complex', NULL, '2026-10-20T09:10:30.000Z', '2026-10-20T09:11:00.000Z', NULL, NULL, NULL, NULL, 0),
  (4, 1, 4, 'Review the API', 'Read src/api.', 2, 5, 'waiting', 'reviewer', 'standard', 'review', '2026-10-20T09:20:00.000Z', '2026-10-20T10:00:00.000Z', NULL, NULL, NULL, NULL, 0),
  (5, 1, 5, 'Test the install', 'On a clean home.', 2, 7, 'paused', 'tester', 'critical', NULL, '2026-10-20T09:30:00.000Z', '2026-10-24T16:00:00.000Z', NULL, '2026-10-25T00:00:00.000Z', NULL, '2026-10-24T16:00:00.000Z', 1),
  (6, 1, 6, 'Fix the logo', 'It is blurry.', 2, 5, 'done', 'worker', 'standard', NULL, '2026-10-20T09:40:00.000Z', '2026-10-21T11:00:00.000Z', NULL, NULL, NULL, NULL, 0),
  (7, 1, 7, 'Read the specs', 'And say what is missing.', 1, 3, 'accepted', 'worker', 'complex', NULL, '2026-10-20T09:05:00.000Z', '2026-10-20T10:30:00.000Z', NULL, NULL, NULL, NULL, 0),
  (8, 1, 8, 'Port the script', 'To Pi.', 2, 8, 'failed', 'worker', 'light', NULL, '2026-10-20T09:50:00.000Z', '2026-10-20T12:00:00.000Z', 3, NULL, NULL, NULL, 0),
  (9, 1, 9, 'Remove the old page', 'No longer needed.', 2, NULL, 'cancelled', 'worker', 'standard', NULL, '2026-10-20T09:55:00.000Z', '2026-10-21T09:00:00.000Z', NULL, NULL, NULL, NULL, 0),
  (10, 2, 1, 'Draft the landing page', 'For the launch.', 11, NULL, 'open', 'worker', 'standard', NULL, '2026-10-21T08:10:00.000Z', '2026-10-21T08:10:00.000Z', NULL, NULL, NULL, NULL, 0);

INSERT INTO task_need (task_id, needs_id) VALUES (1, 9), (2, 3), (6, 7);

INSERT INTO message (id, project_id, recipient_id, sender_id, kind, task_id, reply_to, body, questions, choices, state, attempts, reason, receipt, created_at, delivered_at, urgent, carried_by, claimed_at, door_closed_at, role_text) VALUES
  (1, 1, 2, 1, 'note', NULL, NULL, 'Plan the release.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-20T11:00:00.000Z', '2026-10-20T11:00:01.000Z', 0, NULL, NULL, NULL, NULL),
  (2, 1, 3, 2, 'task', 7, NULL, 'And say what is missing.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-20T09:05:00.000Z', '2026-10-20T09:05:10.000Z', 0, NULL, NULL, NULL, NULL),
  (3, 1, 3, 2, 'task', 3, NULL, 'The settings page.', NULL, NULL, 'delivered', 1, NULL, '{"conversation":4}', '2026-10-20T09:10:30.000Z', '2026-10-20T09:11:00.000Z', 0, NULL, NULL, NULL, 'You carry out tasks for this project''s chief.'),
  (4, 1, 2, 3, 'result', 7, 2, 'The specs miss the install page.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-20T10:20:00.000Z', '2026-10-20T10:20:05.000Z', 0, NULL, NULL, NULL, NULL),
  (5, 1, 5, 2, 'task', 4, NULL, 'Read src/api.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-20T09:20:00.000Z', '2026-10-20T09:20:10.000Z', 0, NULL, NULL, NULL, NULL),
  (6, 1, 2, 5, 'question', 4, NULL, 'Which version of the API?', '[{"question":"Which version?","options":["v1","v2"]}]', '["v1","v2"]', 'delivered', 1, NULL, NULL, '2026-10-20T10:00:00.000Z', '2026-10-20T10:00:03.000Z', 1, NULL, NULL, NULL, NULL),
  (7, 1, 5, 2, 'answer', 4, 6, 'v2.', NULL, NULL, 'queued', 0, NULL, NULL, '2026-10-20T10:05:00.000Z', NULL, 0, NULL, NULL, NULL, NULL),
  (8, 1, 2, 5, 'result', 6, 5, 'The logo is sharp now.', NULL, NULL, 'delivered', 1, NULL, NULL, '2026-10-21T11:00:00.000Z', '2026-10-21T11:00:02.000Z', 0, NULL, NULL, NULL, NULL),
  (9, 1, 3, 2, 'task', 2, NULL, 'After the build.', NULL, NULL, 'queued', 0, NULL, NULL, '2026-10-20T11:02:00.000Z', NULL, 0, NULL, NULL, NULL, NULL),
  (10, 1, 7, 2, 'task', 5, NULL, 'On a clean home.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-20T09:30:00.000Z', '2026-10-20T09:30:10.000Z', 0, NULL, NULL, NULL, NULL),
  (11, 1, 8, 2, 'task', 8, NULL, 'To Pi.', NULL, NULL, 'failed', 3, 'the window did not start', NULL, '2026-10-20T09:50:00.000Z', NULL, 0, NULL, NULL, NULL, NULL),
  (12, 1, 2, NULL, 'note', 8, NULL, 'T-8 failed: its window did not start.', NULL, NULL, 'queued', 0, NULL, NULL, '2026-10-20T12:00:00.000Z', NULL, 1, NULL, NULL, NULL, NULL),
  (13, 1, 1, 2, 'question', NULL, NULL, 'May I land T-7?', NULL, NULL, 'gated', 0, NULL, NULL, '2026-10-20T10:30:00.000Z', NULL, 0, NULL, NULL, NULL, NULL),
  (14, 1, 3, 2, 'note', 3, NULL, 'Use the new colours.', NULL, NULL, 'delivered', 1, NULL, NULL, '2026-10-20T09:40:00.000Z', '2026-10-20T09:41:00.000Z', 0, NULL, NULL, NULL, NULL),
  (15, 1, 3, 2, 'note', 3, NULL, 'And the dark theme.', NULL, NULL, 'delivered', 1, NULL, NULL, '2026-10-20T09:40:30.000Z', '2026-10-20T09:41:00.000Z', 0, 14, '2026-10-20T09:40:40.000Z', NULL, NULL),
  (16, 1, 9, 2, 'note', NULL, NULL, 'Thank you.', NULL, NULL, 'cancelled', 0, 'the member left', NULL, '2026-10-23T08:59:00.000Z', NULL, 0, NULL, NULL, '2026-10-23T09:00:00.000Z', NULL),
  (17, 2, 11, 10, 'note', NULL, NULL, 'Draft the landing page.', NULL, NULL, 'read', 1, NULL, NULL, '2026-10-21T08:05:00.000Z', '2026-10-21T08:05:02.000Z', 0, NULL, NULL, NULL, NULL);

INSERT INTO event (id, project_id, at, kind, data) VALUES
  (1, 1, '2026-10-20T09:00:00.000Z', 'project.created', '{"name":"app","directory":"/Users/someone/Projects/app"}'),
  (2, 1, '2026-10-20T09:00:00.000Z', 'member.added', '{"handle":"calliope","role":"worker","roles":["worker"],"harness":"claude-code"}'),
  (3, 1, '2026-10-20T09:00:00.000Z', 'member.added', '{"handle":"phaethon","role":"worker","roles":["worker","reviewer"],"harness":"codex"}'),
  (4, 1, '2026-10-20T09:10:00.000Z', 'session.started', '{"handle":"calliope-river","member":"calliope","role":"worker"}'),
  (5, 1, '2026-10-20T09:10:30.000Z', 'task.created', '{"number":3,"title":"Build the page"}'),
  (6, 1, '2026-10-20T09:11:00.000Z', 'task.state', '{"number":3,"from":"queued","to":"working"}'),
  (7, 1, '2026-10-20T09:11:00.000Z', 'message.sent', '{"id":3,"kind":"task","task":3}'),
  (8, 1, '2026-10-20T10:00:00.000Z', 'task.state', '{"number":4,"from":"working","to":"waiting"}'),
  (9, 1, '2026-10-20T10:30:00.000Z', 'task.state', '{"number":7,"from":"done","to":"accepted"}'),
  (10, 1, '2026-10-21T09:00:00.000Z', 'task.state', '{"number":9,"from":"open","to":"cancelled"}'),
  (11, 1, '2026-10-21T12:00:00.000Z', 'session.ended', '{"handle":"phaethon-stone"}'),
  (12, 1, '2026-10-23T09:00:00.000Z', 'member.left', '{"handle":"clio"}'),
  (13, 1, '2026-10-20T11:00:00.000Z', 'chief.switched', '{"from":{"harness":"codex","agent":"hyperion"},"to":{"harness":"claude-code","agent":"calliope"},"cut":false}'),
  (14, 2, '2026-10-21T08:00:00.000Z', 'project.created', '{"name":"site","directory":"/Users/someone/Projects/site"}'),
  (15, 2, '2026-10-22T08:00:00.000Z', 'project.state', '{"state":"suspended"}');
"#;

/// Each participant's handle after the update, and the names it left.
const EXPECTED_HANDLES: [(i64, &str, &str); 11] = [
    (1, "human", "[]"),
    (2, "chief", "[]"),
    (3, "claude-fable-5-1-max", r#"["fable-max"]"#),
    (4, "claude-fable-5-1-max-river", r#"["fable-max-river"]"#),
    (5, "gpt-6-1-sol-medium", "[]"),
    (6, "gpt-6-1-sol-medium-stone", "[]"),
    (7, "claude-opus-5-5-max", "[]"),
    (8, "mystery", "[]"),
    (9, "claude-fable-5-1-xhigh", r#"["fable-xhigh"]"#),
    (10, "human", "[]"),
    (11, "chief", "[]"),
];

/// The ledger 3.0.5 left at `file`: made by its migrations as its `migrate` ran them, in WAL as
/// its start set it, and filled as its writers fill one.
fn ledger_of_3_0_5(file: &Path) {
    let db = Connection::open(file).unwrap();
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON")
        .unwrap();
    migrate(&db, &MIGRATIONS[..SCHEMA_OF_3_0_5]).unwrap();
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_OF_3_0_5 as i64);
    db.execute_batch(ROWS_OF_3_0_5).unwrap();
    db.execute(
        "INSERT INTO event (id, project_id, at, kind, data) VALUES (40, 1, '2026-10-20T09:40:00.000Z', 'conversation.started', ?)",
        [oversized_event()],
    )
    .unwrap();
    // 3.0.5 wrote nothing its keys refuse.
    assert_eq!(foreign_key_faults(&db), 0);
    db.close().unwrap();
}

fn text_of(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
        ValueRef::Blob(bytes) => json!({ "blob": bytes }),
    }
}

/// The columns `table` has in `db`.
fn columns(db: &Connection, table: &str) -> Vec<String> {
    db.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Each row of `table`, by its key, as the `columns` named hold it.
fn rows(
    db: &Connection,
    table: &str,
    key: &str,
    columns: &[String],
) -> BTreeMap<String, BTreeMap<String, Value>> {
    let keys: Vec<&str> = key.split(", ").collect();
    let mut statement = db
        .prepare(&format!(
            "SELECT {}, {} FROM {table}",
            keys.join(", "),
            columns.join(", ")
        ))
        .unwrap();
    let mut found = BTreeMap::new();
    let mut read = statement.query([]).unwrap();
    while let Some(row) = read.next().unwrap() {
        let named: Vec<String> = (0..keys.len())
            .map(|at| text_of(row.get_ref(at).unwrap()).to_string())
            .collect();
        let values = columns
            .iter()
            .enumerate()
            .map(|(at, column)| {
                (
                    column.clone(),
                    text_of(row.get_ref(keys.len() + at).unwrap()),
                )
            })
            .collect();
        found.insert(named.join("/"), values);
    }
    found
}

/// Every row of every table of `db`, each with all its columns.
fn everything(db: &Connection) -> BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>> {
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let all = columns(db, &table);
            let found = rows(db, &table, "rowid", &all);
            (table, found)
        })
        .collect()
}

fn foreign_key_faults(db: &Connection) -> usize {
    db.prepare("PRAGMA foreign_key_check")
        .unwrap()
        .query_map([], |_| Ok(()))
        .unwrap()
        .count()
}

/// Reads `file` with a connection of its own, which writes nothing.
fn read_only(file: &Path) -> Connection {
    Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

#[test]
fn a_ledger_3_0_5_wrote_opens_at_this_builds_schema_with_every_row_it_held() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("consensflow.db");
    ledger_of_3_0_5(&file);

    let db = read_only(&file);
    let before: BTreeMap<&str, (Vec<String>, _)> = TABLES
        .iter()
        .map(|(table, key)| {
            let held = columns(&db, table);
            let found = rows(&db, table, key, &held);
            (*table, (held, found))
        })
        .collect();
    drop(db);
    for (table, (_, found)) in &before {
        assert!(!found.is_empty(), "3.0.5's {table} holds rows");
    }

    let ledger = open_ledger(&file, options()).expect("this build opens 3.0.5's ledger");

    // What the store reads of it, each read whole.
    let projects = ledger.projects().unwrap();
    assert_eq!(
        projects
            .iter()
            .map(|project| project.name.as_str())
            .collect::<Vec<_>>(),
        ["app", "site"]
    );
    for project in [1, 2] {
        let board = ledger.board(project).unwrap();
        assert_eq!(board.project.id, project);
        ledger.open_tasks(project).unwrap();
        for role in ["worker", "reviewer", "tester", "advisor"] {
            ledger.members(project, role).unwrap();
        }
    }
    let board = ledger.board(1).unwrap();
    assert_eq!(
        board
            .open
            .iter()
            .map(|card| card.number)
            .collect::<Vec<_>>(),
        [1, 9],
        "the tasks no lane has: 3.0.5's open one and the one cancelled before a member had it"
    );
    assert_eq!(
        ledger
            .open_tasks(1)
            .unwrap()
            .iter()
            .map(|task| task.number)
            .collect::<Vec<_>>(),
        [1],
        "the task the dispatcher may give out"
    );
    for number in 1..=9 {
        let thread = ledger.task(1, number).unwrap().expect("a task of 3.0.5's");
        assert_eq!(thread.task.number, number);
        ledger.task_that_fits(1, number).unwrap().expect("its page");
    }
    let workers: Vec<String> = ledger
        .members(1, "worker")
        .unwrap()
        .into_iter()
        .map(|member| member.handle)
        .collect();
    // Named by their model's id and effort (HMD-12) where 0031 knows their agent; the one it
    // does not know keeps its name, and needs an edit.
    assert_eq!(
        workers,
        ["claude-fable-5-1-max", "gpt-6-1-sol-medium", "mystery"],
        "3.0.5's workers are the project's workers"
    );
    for participant in 1..=11 {
        ledger.latest_messages(participant, false).unwrap();
        ledger.latest_messages(participant, true).unwrap();
        ledger.inbox(participant, 100).unwrap();
    }
    drop(ledger);

    let db = read_only(&file);
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION as i64);
    assert_eq!(SCHEMA_VERSION, 54);
    let integrity: String = db
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(foreign_key_faults(&db), 0);

    // Every row 3.0.5 wrote, each column as it was.
    let mut added = BTreeMap::new();
    for (table, key) in TABLES {
        let (held, was) = &before[table];
        let now = rows(&db, table, key, held);
        for (named, row) in was {
            let kept = now
                .get(named)
                .unwrap_or_else(|| panic!("{table} {named} is gone"));
            if table == "event" && named == "40" {
                continue;
            }
            if table == "participant" {
                // Its handle is the one column a migration renames (below).
                let mut kept = kept.clone();
                let mut row = row.clone();
                kept.remove("handle");
                row.remove("handle");
                assert_eq!(kept, row, "{table} {named} is as 3.0.5 left it");
                continue;
            }
            if table == "task" && named == "4" {
                // Waiting with its answer on its way: the start reconciles it (below).
                let mut kept = kept.clone();
                let mut row = row.clone();
                for moved in ["state", "updated_at"] {
                    kept.remove(moved);
                    row.remove(moved);
                }
                assert_eq!(kept, row, "{table} {named} is as 3.0.5 left it");
                continue;
            }
            assert_eq!(kept, row, "{table} {named} is as 3.0.5 left it");
        }
        added.insert(
            table,
            now.keys()
                .filter(|named| !was.contains_key(*named))
                .cloned()
                .collect::<Vec<_>>(),
        );
    }
    // Each member 0031 knows the agent of, and its windows, named by the model's id and effort
    // (0031 and 0033's renames, HMD-12), each keeping the name it left; every other
    // participant keeps its own.
    let handles: Vec<(i64, String, String)> = db
        .prepare("SELECT id, handle, former_handles FROM participant ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let renamed: Vec<(i64, &str, &str)> = handles
        .iter()
        .map(|(id, handle, former)| (*id, handle.as_str(), former.as_str()))
        .collect();
    assert_eq!(renamed, EXPECTED_HANDLES);
    for (id, handle, former) in &handles {
        let row = &before["participant"].1[&id.to_string()];
        let was = row["handle"].as_str().unwrap();
        let left: Vec<String> = serde_json::from_str(former).unwrap();
        if row["member_id"].is_null() {
            // A member's name 3.0.5 gave it is kept: as it is, among the names it left, or as
            // its agent, which 3.0.5 named it by.
            assert!(
                handle == was || left.iter().any(|name| name == was) || row["agent"] == was,
                "participant {id} keeps the name 3.0.5 gave it ({was})"
            );
        } else {
            // A window keeps the name it drew after its member's.
            let drawn = was.rsplit('-').next().unwrap();
            assert!(
                handle.ends_with(&format!("-{drawn}")),
                "window {id} keeps the name it drew ({was} to {handle})"
            );
        }
    }

    // The event over 0020's ceiling, cut as 0020 cuts one: its conversation and participant, and
    // the bytes it had.
    let cut: String = db
        .query_row("SELECT data FROM event WHERE id = 40", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&cut).unwrap(),
        json!({
            "conversation": 4,
            "participant": "calliope-river",
            "cutFromBytes": oversized_event().len(),
        })
    );

    // What the first start adds: the chief's one note of the task that waits for a cancelled
    // one, and events; nothing else.
    for table in [
        "project",
        "participant",
        "conversation",
        "task",
        "task_need",
        "transcript",
    ] {
        assert_eq!(
            added[table],
            Vec::<String>::new(),
            "no {table} row is added"
        );
    }
    assert_eq!(
        added["message"].len(),
        1,
        "one note: {:?}",
        added["message"]
    );
    let (recipient, kind, task, body): (i64, String, Option<i64>, String) = db
        .query_row(
            "SELECT recipient_id, kind, task_id, body FROM message WHERE id = ?",
            [added["message"][0].parse::<i64>().unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((recipient, kind.as_str(), task), (2, "note", Some(1)));
    assert!(body.contains("T-1"), "the note names the task: {body}");
    let new_kinds: BTreeSet<String> = added["event"]
        .iter()
        .map(|id| {
            db.query_row(
                "SELECT kind FROM event WHERE id = ?",
                [id.parse::<i64>().unwrap()],
                |row| row.get(0),
            )
            .unwrap()
        })
        .collect();
    // The one task the start moves: T-4 waited for the answer that is queued to it, and works
    // again (`reconcile_answered_on_open`).
    let (state, updated): (String, String) = db
        .query_row(
            "SELECT state, updated_at FROM task WHERE id = 4",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), updated.as_str()),
        ("working", "2026-12-09T07:06:40.000Z")
    );
    let moved: Vec<String> = added["event"]
        .iter()
        .filter_map(|id| {
            db.query_row(
                "SELECT data FROM event WHERE id = ? AND kind = 'task.state'",
                [id.parse::<i64>().unwrap()],
                |row| row.get(0),
            )
            .ok()
        })
        .collect();
    assert_eq!(
        moved.len(),
        1,
        "one task moved on the first start: {moved:?}"
    );
    assert!(
        moved[0].contains("\"working\""),
        "T-4 works again: {}",
        moved[0]
    );
    assert_eq!(
        new_kinds,
        BTreeSet::from(["message.sent", "task.state", "task.stranded"].map(str::to_owned)),
        "the first start logs the note it sends and the task it moves"
    );

    // A second start changes nothing.
    let first = everything(&db);
    drop(db);
    let wal = file.with_file_name("consensflow.db-wal");
    let wal_bytes = || std::fs::metadata(&wal).map_or(0, |meta| meta.len());
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(wal_bytes(), 0, "the first start's close leaves no WAL");
    let ledger = open_ledger(&file, options()).expect("the second start");
    ledger.projects().unwrap();
    ledger.board(1).unwrap();
    drop(ledger);
    assert!(
        std::fs::read(&file).unwrap() == bytes,
        "the second start leaves the ledger's file byte for byte as it was"
    );
    assert_eq!(wal_bytes(), 0, "the second start leaves no WAL");
    let db = read_only(&file);
    assert_eq!(
        everything(&db),
        first,
        "the second start wrote no row and changed none"
    );
    assert_eq!(foreign_key_faults(&db), 0);
}
