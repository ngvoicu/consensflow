//! What the players of Node's recordings share when they hold a database this
//! ledger left, or the events it logged, to what Node's ledger did: what only
//! this one writes is held apart, so that what the two wrote in everything
//! else is compared, and nothing of what only this one keeps (a stop count, a
//! carrier, a claim, a shut door) moves a recording that predates it. That is
//! migration 0011's four columns, which Node's ledger never fills, and the
//! stop a pause counted, which it never says in the event that moved the task.
//! And what only this one's schema has: migration 0012's tester in the checks
//! of two tables (and the new roles' migration's four after it), and the version it brings (a recording of Node's database
//! says 11, and its checks do not name a tester). And migration 0014's three
//! columns of the `project` table (the wake-up calls), which Node's schema never
//! had, in its rows and in the text of its schema.
//!
//! And migration 0015's three columns of the `project` table (what a project
//! says of specs), which Node's projects never had: in the rows of that table
//! and, as SQLite writes them into the table's text, in its schema. And
//! migration 0017's one (the line a human writes under a project's name),
//! held apart as the wake-up columns are.
//!
//! And migration 0016's column of the `conversation` table (the role text a
//! conversation was last given), which Node's conversations never had: in the
//! rows of that table and in the text of its schema.
//!
//! And migration 0018's column of the `message` table (the role text a
//! replacement of a role says), which Node's messages never had: in the rows of
//! that table and in the text of its schema.
//!
//! And migration 0020's column of the `transcript` table (the mark of a
//! compaction's summary), which Node's copies never had: in the rows of that
//! table and in the text of its schema. And the table it made (a long item's
//! parts) and its indexes (what the history viewer reads through): the table's
//! rows, and each of them in the schema.
//!
//! And migration 0021's column of the `task` table (the mark that a project's
//! suspension paused a task), which Node's tasks never had, and migration 0022's
//! of the `message` table (when a message was handed to its window), which
//! Node's messages never had: in the rows of those tables and in the text of
//! their schema.
//!
//! And migration 0024's column of the `conversation` table (whether the host proved
//! the program of the last window on one gone), which Node's conversations never
//! had: in the rows of that table and in the text of its schema. And migration
//! 0025's of the `project` table (when a meeting with the chief began), and
//! migration 0026's two (the staff's rules and the size Claude members compact
//! at), held apart as the wake-up columns are.
//!
//! And migration 0028's four columns of the `participant` table (a chief's model, the
//! model it was switched from, the one its last launch asked for and the one a launch
//! found gone), which Node's
//! participants never had: in the rows of that table and in the text of its schema.
//!
//! What only Node's ledger had is held apart the other way round, on both
//! sides: the mark that a project comes back by itself after a restart
//! (`resumeOnStart` in what the ledger answers and logs, `resume_on_start` in
//! its database), which migration 0013 took away, is taken out of what Node
//! recorded, where this ledger's has none to take out.

mod advisor_tool;
mod chief_model;
mod chosen_tier;
mod compaction;
mod copies;
mod described;
mod drawn_items;
mod former_handles;
mod handed;
mod harness_models;
mod history_indexes;
mod meeting;
mod members_compaction;
mod model_list;
mod new_roles;
mod own_hands;
mod pasted_into;
mod paused_with_project;
mod program_gone;
mod prompt_suggestion;
mod role_note;
mod role_text;
mod slots;
mod specs;
mod staff_rules;

use serde_json::{Map, Value};

pub use advisor_tool::undo_migration_0035;
pub use chief_model::undo_migration_0028;
pub use chosen_tier::undo_migration_0030;
pub use compaction::undo_migration_0020;
pub use copies::{
    before_0051, made_by_0051, made_by_0052, made_by_0053, make_feature, put_brought,
    put_copy_session, put_held_landing, put_here, put_landed, put_landed_from, put_of, put_under,
    switch_copies,
};
pub use drawn_items::undo_migration_0032;
pub use former_handles::undo_migration_0033;
pub use handed::undo_migration_0022;
pub use harness_models::{
    hold_apart_what_members_run_on, node_member, node_staff, undo_migration_0031,
};
pub use history_indexes::undo_migration_0029;
pub use meeting::undo_migration_0025;
pub use members_compaction::undo_migration_0034;
pub use model_list::undo_migration_0027;
pub use new_roles::{new_roles_version, undo_new_roles_migration};
pub use own_hands::undo_migration_0038;
pub use pasted_into::undo_migration_0023;
pub use paused_with_project::undo_migration_0021;
pub use program_gone::undo_migration_0024;
pub use prompt_suggestion::undo_migration_0036;
pub use slots::{
    open_ledger_without_the_slots_update, seat_in_slot, slot_rule_off, without_the_slot_rule,
    SlotRuleOff,
};
pub use staff_rules::undo_migration_0026;

/// Leads step 10a's removal for a test ([`crate::Ledger::retire_for_tests`]): `left` retires,
/// `features` (feature task id, inheritor) and `rest` inherit. Each inheritor and its note.
pub fn retire_for_tests(
    ledger: &mut crate::Ledger,
    project: i64,
    left: i64,
    features: &[(i64, i64)],
    rest: i64,
) -> Result<Vec<(i64, i64)>, crate::LedgerError> {
    ledger.retire_for_tests(project, left, features, rest)
}

/// What a test that writes a reminder itself expects of `question`'s wait: its holder and its
/// clock as the ledger reads them now, and `cursor`, the last reminder the test saw. A question
/// that does not wait expects nobody, which no write matches.
pub fn expected(
    ledger: &crate::Ledger,
    project: i64,
    question: i64,
    cursor: Option<i64>,
) -> crate::Expected {
    let wait = ledger
        .waiting_questions(project)
        .ok()
        .and_then(|waits| waits.into_iter().find(|wait| wait.id == question));
    match wait {
        Some(wait) => crate::Expected {
            cursor,
            ..wait.expected()
        },
        None => crate::Expected {
            holder: 0,
            cursor,
            clock: String::new(),
        },
    }
}

/// Put back the ledger before 0054, the removal's handover: both its tables go and `lead`
/// gets back the column 0054 dropped, empty, as no build ever wrote it.
pub fn undo_migration_0054(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys = OFF")?;
    let undone = db.execute_batch(
        "BEGIN IMMEDIATE;
         DROP TABLE IF EXISTS inherited;
         DROP TABLE IF EXISTS handover;
         ALTER TABLE lead ADD COLUMN removal_note_id INTEGER
           CONSTRAINT lead_removal_note_fk REFERENCES message (id) ON DELETE SET NULL;
         COMMIT;",
    );
    if undone.is_err() {
        let _ = db.execute_batch("ROLLBACK");
    }
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    undone
}

/// Put back the ledger before 0051, including removing the later landing and delivery tables,
/// when a fixture reconstructs one (before any older undo).
pub fn undo_migration_0051(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys = OFF")?;
    let undone = db.execute_batch(
        "BEGIN IMMEDIATE;
         DROP TABLE IF EXISTS inherited;
         DROP TABLE IF EXISTS handover;
         DROP TABLE IF EXISTS feature_check_delivery;
         DROP TABLE IF EXISTS landing_attempt;
         DROP TABLE IF EXISTS landing_proposal;
         DROP TRIGGER participant_copy_fixed;
         DROP TABLE feature_check;
         DROP TABLE feature_landing;
         DROP TABLE feature;
         DROP INDEX task_of_task;
         DROP INDEX task_feature;
         DROP INDEX task_copy;
         DROP INDEX participant_copy;
         ALTER TABLE task DROP COLUMN feature_id;
         ALTER TABLE task DROP COLUMN of_task;
         ALTER TABLE task DROP COLUMN brought_at;
         ALTER TABLE task DROP COLUMN brought_into;
         ALTER TABLE task DROP COLUMN brought_head;
         ALTER TABLE task DROP COLUMN here;
         ALTER TABLE task DROP COLUMN copy_id;
         ALTER TABLE participant DROP COLUMN copy_id;
         DROP TABLE copy;
         ALTER TABLE project DROP COLUMN build_folders;
         ALTER TABLE project DROP COLUMN copies;
         COMMIT;",
    );
    if undone.is_err() {
        let _ = db.execute_batch("ROLLBACK");
    }
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    undone
}

/// Remove the closed-question waits' own going-on when a fixture reconstructs a ledger before
/// 0050.
pub fn undo_migration_0050(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("ALTER TABLE question_wait DROP COLUMN goes_on")
}

/// Put back the ledger before 0049, the leads' migration, when a fixture reconstructs one: the
/// `lead` table and a task's `added_by_id` go, and `participant` is rebuilt as 0049 rebuilt it
/// without `'lead'` in its role check, every row, index and trigger kept. A lead's row stops it
/// (its role no longer passes the check), as it should: no ledger from before has one.
pub fn undo_migration_0049(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let migration = crate::MIGRATIONS
        .iter()
        .find(|sql| sql.contains("CREATE TABLE lead ("))
        .copied()
        .unwrap_or_default();
    let rebuild = migration
        .split("CREATE TABLE lead")
        .next()
        .unwrap_or(migration);
    // The role check and the two words the backup triggers refuse go back to the predecessor's.
    let narrow = rebuild
        .replace("'integrator', 'lead')", "'integrator')")
        .replace("('human', 'chief', 'lead')", "('human', 'chief')");
    assert_ne!(narrow, rebuild, "0049 widens the role check");
    db.execute_batch("PRAGMA foreign_keys = OFF")?;
    let undone = db.execute_batch(&format!(
        "BEGIN IMMEDIATE;
         DROP TABLE lead;
         ALTER TABLE task DROP COLUMN added_by_id;
         {narrow}
         DELETE FROM sqlite_sequence;
         INSERT INTO sqlite_sequence (name, seq) SELECT name, seq FROM sequence_rows ORDER BY at;
         DROP TABLE sequence_rows;
         COMMIT;"
    ));
    if undone.is_err() {
        let _ = db.execute_batch("ROLLBACK");
    }
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    undone
}

/// Remove an account hold's closed form when a fixture reconstructs a ledger before 0048.
pub fn undo_migration_0048(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("ALTER TABLE participant DROP COLUMN out_form")
}

/// Remove the turn-retry table and the task's count of tries when a fixture reconstructs a ledger before 0047.
pub fn undo_migration_0047(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "DROP INDEX event_confirmed_index;
         DROP TRIGGER turn_retry_message_moved;
         ALTER TABLE task DROP COLUMN turn_retry_at;
         ALTER TABLE task DROP COLUMN retry_hold;
         ALTER TABLE task DROP COLUMN turn_retries;
         DROP INDEX turn_retry_by_message; DROP INDEX turn_retry_by_task; DROP TABLE turn_retry",
    )
}

/// Remove the closed questions' waits when a fixture reconstructs a ledger before 0046.
pub fn undo_migration_0046(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("DROP TABLE question_wait; DROP TABLE question_reminder_sent")
}

/// Remove the holdings' bounds when a fixture reconstructs a ledger before 0044.
pub fn undo_migration_0044(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "ALTER TABLE question_handover DROP COLUMN previous_span;
         ALTER TABLE question_holding DROP COLUMN earlier;
         ALTER TABLE question_holding DROP COLUMN prior_ended_at;
         ALTER TABLE question_holding DROP COLUMN prior_began_at;
         ALTER TABLE question_holding DROP COLUMN prior_task_id;
         ALTER TABLE question_holding DROP COLUMN ended_at;
         ALTER TABLE question_holding DROP COLUMN began_at;",
    )
}

/// Remove the wait boundary when a fixture reconstructs a ledger before 0043.
pub fn undo_migration_0043(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "DROP INDEX question_binding_wait;
         ALTER TABLE question_binding DROP COLUMN wait_event_id;
         ALTER TABLE question_binding DROP COLUMN wait_last_item;
         ALTER TABLE question_binding DROP COLUMN wait_conversation_id;",
    )
}

/// Remove the reminder objects when a test reconstructs a ledger from before 0042.
pub fn undo_migration_0042(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "DROP INDEX message_questions_for_chief; DROP INDEX message_answers_by_question; DROP TABLE question_reminder",
    )
}

/// Remove the plan-key table when a test reconstructs a ledger from before 0040.
pub fn undo_migration_0040(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("DROP TABLE task_plan_key")
}

/// Remove the prospective holding tables when a fixture reconstructs an older ledger.
pub fn undo_migration_0041(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "DROP TABLE question_handover; DROP TABLE question_binding; DROP TABLE question_holding; DROP TABLE question_resume_anchor;",
    )
}

/// The last schema version Node's ledger had.
const NODE_LAST_VERSION: i64 = 11;

/// What Node's ledger said of a project that came back by itself after a
/// restart, in an answer or an event, and the column that kept it.
const RESUME_MARK: &str = "resumeOnStart";
const RESUME_COLUMN: &str = "resume_on_start";

/// The lines that declare that column in the schema of the `project` table,
/// as Node's migration 0006 wrote them.
const RESUME_COLUMN_LINES: [&str; 2] = [
    "    resume_on_start INTEGER NOT NULL DEFAULT 0,\n",
    "    CONSTRAINT project_resume_on_start_check CHECK (resume_on_start IN (0, 1)),\n",
];

/// The tester, as migration 0012 put it in the role check of `participant` and
/// the pool check of `task`, and the words Node's checks had in its place.
const TESTER_IN_THE_CHECKS: (&str, &str) =
    ("'reviewer', 'tester', 'designer'", "'reviewer', 'designer'");

/// Whether `name` is an object migration 0054 made (the removal's two tables, their indexes and
/// their triggers): what Node's schema never had.
pub fn made_by_0054(name: &str) -> bool {
    name == "handover"
        || name == "inherited"
        || name.starts_with("handover_")
        || name.starts_with("inherited_")
}

/// The columns migration 0011 added, by table, whose values only this ledger writes.
const NODE_NEVER_WRITES: [(&str, &str); 4] = [
    ("task", "stop_seq"),
    ("message", "carried_by"),
    ("message", "claimed_at"),
    ("message", "door_closed_at"),
];

/// The columns migrations 0014, 0017, 0025, 0026, 0035 and 0036 added to the `project` table,
/// each as the migration says it (`wake_up_on INTEGER NOT NULL DEFAULT 0 CONSTRAINT …`,
/// `description TEXT`, `meeting_at TEXT`, `staff_rules TEXT`, `advisor_tool INTEGER NOT NULL
/// DEFAULT 0` and `prompt_suggestion INTEGER NOT NULL DEFAULT 0`, one to a line there), and
/// 0026's compaction as migration 0034 renamed it: what Node's schema never had.
fn added_columns() -> impl Iterator<Item = &'static str> {
    [
        include_str!("../migrations/0014.sql"),
        include_str!("../migrations/0017.sql"),
        include_str!("../migrations/0025.sql"),
        include_str!("../migrations/0026.sql"),
        include_str!("../migrations/0035.sql"),
        include_str!("../migrations/0036.sql"),
        include_str!("../migrations/0038.sql"),
    ]
    .into_iter()
    .flat_map(str::lines)
    .filter_map(|line| {
        line.trim()
            .strip_prefix("ALTER TABLE project ADD COLUMN ")?
            .strip_suffix(';')
    })
    // 0026's compaction column, as migration 0034 renamed it.
    .chain([members_compaction::COLUMN])
}

/// `tables`, a database as the recorder dumps it (each table's `columns`
/// and its `rows`), without what Node's ledger never writes: the four
/// columns of migration 0011, the three wake-up columns of migration 0014, the
/// three of migration 0015, the one of migration 0016, the description of
/// migration 0017, the one of migration 0018, the one of migration 0020, the one
/// of migration 0021, the one of migration 0022, the one of migration 0024, the
/// meeting of migration 0025, the staff's rules and Claude's compaction of 0026, the
/// four of migration 0028, the one of migration 0030 and the two of migration 0032 (their name
/// and, in every row, the value at its place), the tables migrations 0020 and 0032 made (a long
/// item's parts, an edit's change), the stop in the event rows that paused a
/// task, and the look in the event rows of a delivery's begin, retry or failure.
/// A dump from before the migrations has none of them, and is left as it is.
pub fn hold_apart_what_node_never_writes(tables: &mut Map<String, Value>) {
    hold_apart_the_stop_of_logged_pauses(tables);
    hold_apart_the_look_of_logged_deliveries(tables);
    for (table, column) in NODE_NEVER_WRITES
        .into_iter()
        .chain(specs::COLUMNS)
        .chain(role_text::COLUMNS)
        .chain(role_note::COLUMNS)
        .chain(compaction::COLUMNS)
        .chain(paused_with_project::COLUMNS)
        .chain(handed::COLUMNS)
        .chain(pasted_into::COLUMNS)
        .chain(program_gone::COLUMNS)
        .chain(chief_model::COLUMNS)
        .chain(harness_models::COLUMNS)
        .chain(drawn_items::COLUMNS)
        .chain(former_handles::COLUMNS)
        .chain([
            ("participant", "backup_of"),
            ("participant", "vacation_since"),
            ("participant", "out_kind"),
            ("participant", "out_form"),
            ("task", "turn_retries"),
            ("task", "retry_hold"),
            ("task", "turn_retry_at"),
            ("task", "added_by_id"),
        ])
        .chain(
            copies::added()
                .into_iter()
                .map(|(table, column, _)| (table, column)),
        )
    {
        take_column_out(tables, table, column);
    }
    for column in added_columns().filter_map(|definition| definition.split_whitespace().next()) {
        take_column_out(tables, "project", column);
    }
    // Kept in their order: a table taken out mid-list must not move the last into its place.
    let made: Vec<&str> = compaction::made("TABLE")
        .chain([
            model_list::TABLE,
            drawn_items::TABLE,
            "task_plan_key",
            "question_resume_anchor",
            "question_holding",
            "question_binding",
            "question_handover",
            "question_reminder",
            "question_wait",
            "question_reminder_sent",
            "turn_retry",
            "lead",
            "landing_attempt",
            "landing_proposal",
            "feature_check_delivery",
            "handover",
            "inherited",
        ])
        .chain(copies::MADE)
        .collect();
    tables.retain(|table, _| !made.contains(&table.as_str()));
}

/// `column` of `table`, as the recorder dumps a table (its `columns` and its
/// `rows`): its name and, in every row, the value at its place. A dump with no
/// such table or column is left as it is.
fn take_column_out(tables: &mut Map<String, Value>, table: &str, column: &str) {
    let Some(Value::Object(dump)) = tables.get_mut(table) else {
        return;
    };
    let Some(at) = dump
        .get("columns")
        .and_then(Value::as_array)
        .and_then(|columns| columns.iter().position(|name| name == column))
    else {
        return;
    };
    if let Some(Value::Array(columns)) = dump.get_mut("columns") {
        columns.remove(at);
    }
    if let Some(Value::Array(rows)) = dump.get_mut("rows") {
        for row in rows {
            if let Value::Array(values) = row {
                values.remove(at);
            }
        }
    }
}

/// `dump`, a database as the recorder dumps it (`userVersion`, `schema` and
/// `tables`), with the schema as Node's ledger had it: no version past the
/// last Node's ledger had, no tester (nor the new roles' migration's four) in the checks of the two tables that
/// name the roles and the pools, none of the columns of a project's wake-up
/// calls, of what it says of specs, of its description or of its staff's rules
/// in the table of the projects, and not the column of the role text a conversation was last given,
/// that of the role text a message says, that of the mark of a compaction's
/// summary in a copy, the table and the indexes migration 0020 made, that of the
/// mark a project's suspension leaves on the tasks it paused, that of when a
/// message was handed to its window, that of whether the program of a
/// conversation's last window was proven gone, nor the four of a chief's model, nor a member's effort
/// and its model's name. A dump
/// of Node's is left as it is.
pub fn hold_apart_what_node_never_had_in_its_schema(dump: &mut Value) {
    if let Some(version) = dump.get_mut("userVersion") {
        if version.as_i64().is_some_and(|at| at > NODE_LAST_VERSION) {
            *version = Value::from(NODE_LAST_VERSION);
        }
    }
    let Some(Value::Array(schema)) = dump.get_mut("schema") else {
        return;
    };
    schema.retain(|entry| {
        let name = entry["name"].as_str().unwrap_or_default();
        !compaction::made("TABLE")
            .chain(compaction::made("INDEX"))
            .any(|made| made == name)
    });
    schema.retain(|entry| {
        entry["name"] != pasted_into::TRIGGER
            && entry["name"] != model_list::TABLE
            && entry["name"] != drawn_items::TABLE
            && entry["name"] != "task_plan_key"
            && entry["name"] != "question_resume_anchor"
            && entry["name"] != "question_holding"
            && entry["name"] != "question_binding"
            && entry["name"] != "question_binding_wait"
            && entry["name"] != "question_handover"
            && entry["name"] != "question_reminder"
            && entry["name"] != "question_wait"
            && entry["name"] != "question_wait_note"
            && entry["name"] != "question_wait_reminder"
            && entry["name"] != "question_reminder_sent"
            && entry["name"] != "question_reminder_by_message"
            && entry["name"] != "turn_retry"
            && entry["name"] != "lead"
            && entry["name"] != "landing_attempt"
            && entry["name"] != "landing_proposal"
            && entry["name"] != "turn_retry_by_task"
            && entry["name"] != "turn_retry_by_message"
            && entry["name"] != "turn_retry_message_moved"
            && entry["name"] != "event_confirmed_index"
            && entry["name"] != "message_questions_for_chief"
            && entry["name"] != "message_answers_by_question"
            && entry["name"] != "participant_one_live_backup"
            && entry["name"] != "participant_backup_insert"
            && entry["name"] != "participant_backup_update"
            && entry["name"] != "participant_backup_owner_update"
            && !entry["name"].as_str().is_some_and(copies::made_by_0052)
            && !entry["name"].as_str().is_some_and(copies::made_by_0053)
            && !entry["name"].as_str().is_some_and(made_by_0054)
            && !copies::MADE.iter().any(|made| entry["name"] == *made)
    });
    for entry in schema {
        let name = entry["name"].as_str().map(str::to_owned);
        let Some(Value::String(sql)) = entry.get_mut("sql") else {
            continue;
        };
        for (table, _, text) in copies::added() {
            if name.as_deref() == Some(table) {
                *sql = sql.replace(&format!(", {text}"), "");
            }
        }
        match name.as_deref() {
            Some("participant") => {
                *sql = sql
                    .replace(", 'lead'", "")
                    .replace(new_roles::IN_THE_CHECKS.0, new_roles::IN_THE_CHECKS.1)
                    .replace(TESTER_IN_THE_CHECKS.0, TESTER_IN_THE_CHECKS.1)
                    .replace(harness_models::COLUMN_LINES, "")
                    .replace(chief_model::COLUMN_LINES, "")
                    .replace(former_handles::COLUMN_LINES, "")
                    .replace(", backup_of INTEGER REFERENCES participant(id)", "")
                    .replace(", vacation_since TEXT", "")
                    .replace(", out_form TEXT", "")
                    .replace(", out_kind TEXT\n  CHECK (out_kind IS NULL OR out_kind IN ('quota', 'account', 'busy', 'moved'))", "");
            }
            Some("task") => {
                *sql = sql
                    .replace(
                        ", added_by_id INTEGER\n  CONSTRAINT task_added_by_fk REFERENCES participant (id) ON DELETE SET NULL",
                        "",
                    )
                    .replace(new_roles::IN_THE_CHECKS.0, new_roles::IN_THE_CHECKS.1)
                    .replace(TESTER_IN_THE_CHECKS.0, TESTER_IN_THE_CHECKS.1)
                    .replace(paused_with_project::COLUMN_LINES, "")
                    .replace(
                        ", turn_retries INTEGER NOT NULL DEFAULT 0 CHECK (turn_retries BETWEEN 0 AND 2)",
                        "",
                    )
                    .replace(", retry_hold INTEGER", "")
                    .replace(", turn_retry_at TEXT", "");
            }
            Some("project") => {
                // SQLite wrote each column after the last one, as a comma and the
                // column's text: the wake-up calls' columns, the description and
                // the staff's rules one by one, and the three of specs, which `specs` holds as the
                // one piece they are.
                for column in added_columns() {
                    *sql = sql.replace(&format!(", {column}"), "");
                }
                *sql = sql.replace(specs::COLUMN_LINES, "");
            }
            Some("conversation") => {
                *sql = sql
                    .replace(role_text::COLUMN_LINES, "")
                    .replace(program_gone::COLUMN_LINES, "");
            }
            Some("message") => {
                *sql = sql
                    .replace(role_note::COLUMN_LINES, "")
                    .replace(handed::COLUMN_LINES, "");
                *sql = sql.replace(pasted_into::COLUMN_LINES, "");
            }
            Some("transcript") => {
                *sql = sql
                    .replace(compaction::COLUMN_LINES, "")
                    .replace(drawn_items::COLUMN_LINES, "");
            }
            _ => {}
        }
    }
}

/// The `event` table's pause rows, each value as SQLite quotes it, without the
/// `"stop"` that ends the quoted JSON of their data.
fn hold_apart_the_stop_of_logged_pauses(tables: &mut Map<String, Value>) {
    edit_logged_data(tables, "'task.state'", |text| {
        if text.contains("\"to\":\"paused\"") {
            if let Some(without) = without_stop(text) {
                *text = without;
            }
        }
    });
}

/// The events of a delivery that may carry what the engine's look read of the
/// window (3.0.7 chief-meeting, CMT-08), which Node's never did.
const LOOKED: [&str; 3] = ["delivery.begun", "delivery.retried", "delivery.failed"];

/// The event rows of [`LOOKED`] without their look, the last key of their data.
fn hold_apart_the_look_of_logged_deliveries(tables: &mut Map<String, Value>) {
    for kind in LOOKED {
        edit_logged_data(tables, &format!("'{kind}'"), |text| {
            if let Some(at) = text.find(",\"look\":").filter(|_| text.ends_with("}'")) {
                *text = format!("{}}}'", &text[..at]);
            }
        });
    }
}

/// The quoted JSON of the `data` of each row of the `event` table whose `kind`
/// is `kind` (quoted as SQLite quotes it), `edit`ed in place.
fn edit_logged_data(tables: &mut Map<String, Value>, kind: &str, edit: impl Fn(&mut String)) {
    let Some(Value::Object(events)) = tables.get_mut("event") else {
        return;
    };
    let position = |name: &str| {
        events
            .get("columns")
            .and_then(Value::as_array)
            .and_then(|columns| columns.iter().position(|column| column == name))
    };
    let (Some(kind_at), Some(data)) = (position("kind"), position("data")) else {
        return;
    };
    let Some(Value::Array(rows)) = events.get_mut("rows") else {
        return;
    };
    for row in rows {
        let Value::Array(cells) = row else { continue };
        let is_kind = cells.get(kind_at).and_then(Value::as_str) == Some(kind);
        if let (true, Some(Value::String(text))) = (is_kind, cells.get_mut(data)) {
            edit(text);
        }
    }
}

/// What ends the quoted JSON of a pause's data: the stop it counted.
const STOP: &str = ",\"stop\":";

/// `text`, the quoted JSON of a pause's data, without the stop that ends it;
/// none where it does not end with one.
fn without_stop(text: &str) -> Option<String> {
    let at = text.find(STOP)?;
    let digits = text[at + STOP.len()..]
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    let end = at + STOP.len() + digits;
    text[end..]
        .starts_with('}')
        .then(|| format!("{}{}", &text[..at], &text[end..]))
}

/// `value`, an answer, an event or a whole recording as the recorder wrote it,
/// without the mark that a project comes back by itself: the `resumeOnStart` of
/// every object in it, which Node's projects had, and the event that suspended
/// one at a start.
pub fn hold_apart_the_resume_mark(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.shift_remove(RESUME_MARK);
            fields.values_mut().for_each(hold_apart_the_resume_mark);
        }
        Value::Array(items) => items.iter_mut().for_each(hold_apart_the_resume_mark),
        _ => {}
    }
}

/// `text`, as the recorder wrote it (JSON that holds an answer, an event or a
/// reply), without the mark that a project comes back by itself: each
/// `"resumeOnStart":false` or `:true`, with the comma that joins it to its
/// neighbour. For a player that holds text to text, bytes and all.
pub fn without_the_resume_mark(text: &str) -> String {
    let mut text = text.to_owned();
    for mark in ["\"resumeOnStart\":false", "\"resumeOnStart\":true"] {
        text = text
            .replace(&format!("{mark},"), "")
            .replace(&format!(",{mark}"), "");
    }
    text
}

/// `dump`, a database as the recorder dumps it (`userVersion`, `schema` and
/// `tables`), without what only Node's ledger held of that mark: its lines in
/// the schema of the `project` table, and what [`hold_apart_the_resume_mark_in_tables`]
/// takes out of the tables. A dump of this ledger's has none of them, and is
/// left as it is.
pub fn hold_apart_the_resume_mark_in_a_dump(dump: &mut Value) {
    if let Some(Value::Array(schema)) = dump.get_mut("schema") {
        for entry in schema.iter_mut().filter(|entry| entry["name"] == "project") {
            if let Some(Value::String(sql)) = entry.get_mut("sql") {
                for line in RESUME_COLUMN_LINES {
                    *sql = sql.replace(line, "");
                }
            }
        }
    }
    if let Some(Value::Object(tables)) = dump.get_mut("tables") {
        hold_apart_the_resume_mark_in_tables(tables);
    }
}

/// `tables`, a database as the recorder dumps it (each table's `columns` and
/// its `rows`), without the column of the `project` table that kept the mark
/// and the mark in the `event` rows that suspended a project at a start.
pub fn hold_apart_the_resume_mark_in_tables(tables: &mut Map<String, Value>) {
    take_column_out(tables, "project", RESUME_COLUMN);
    edit_logged_data(tables, "'project.state'", |text| {
        *text = text.replace(",\"resumeOnStart\":true", "");
    });
}

/// `events`, as the recorder writes what a ledger logged (`kind` and `data`
/// among them), without the two things this ledger adds to events Node logs
/// too: the stop a pause counted, in the `data` of the event that moved the
/// task to paused, and what the engine's look read of a window, in the `data`
/// of a delivery's begin, retry or failure. Nothing else of what it logs is
/// held apart: an event of a kind Node never logs is a difference.
pub fn hold_apart_what_node_never_logs(events: &mut [Value]) {
    for event in events {
        let paused = event["kind"] == "task.state" && event["data"]["to"] == "paused";
        let looked = LOOKED.iter().any(|kind| event["kind"] == *kind);
        if let Some(Value::Object(data)) = event.get_mut("data") {
            if paused {
                data.shift_remove("stop");
            }
            if looked {
                data.shift_remove("look");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn node_recordings_compare_every_older_column_without_the_backup_migration() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        crate::migrate(&db, &crate::MIGRATIONS).unwrap();
        let schema: Vec<Value> = db
            .prepare("SELECT name, sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
            .unwrap()
            .query_map([], |row| {
                Ok(json!({"name": row.get::<_, String>(0)?, "sql": row.get::<_, String>(1)?}))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut dump = json!({"userVersion": 42, "schema": schema, "tables": {
            "participant": {"columns": ["id", "backup_of", "vacation_since", "out_kind", "handle"],
                            "rows": [["3", "NULL", "NULL", "NULL", "'alpha'"]]},
            "question_reminder": {"columns": ["question_id"], "rows": [["7"]]}
        }});
        hold_apart_what_node_never_writes(dump["tables"].as_object_mut().unwrap());
        hold_apart_what_node_never_had_in_its_schema(&mut dump);
        assert_eq!(
            dump["tables"]["participant"]["columns"],
            json!(["id", "handle"])
        );
        assert_eq!(
            dump["tables"]["participant"]["rows"],
            json!([["3", "'alpha'"]])
        );
        assert!(dump["tables"].get("question_reminder").is_none());
        let schema = dump["schema"].as_array().unwrap();
        let participant = schema
            .iter()
            .find(|item| item["name"] == "participant")
            .unwrap()["sql"]
            .as_str()
            .unwrap();
        for name in ["backup_of", "vacation_since", "out_kind", "out_form"] {
            assert!(
                !participant.contains(name),
                "{name} remained in {participant}"
            );
        }
        for name in [
            "participant_one_live_backup",
            "participant_backup_insert",
            "participant_backup_update",
            "participant_backup_owner_update",
            "question_reminder",
            "question_reminder_by_message",
            "message_questions_for_chief",
            "message_answers_by_question",
        ] {
            assert!(
                !schema.iter().any(|item| item["name"] == name),
                "{name} remained"
            );
        }
        assert!(participant.contains("handle TEXT NOT NULL"));
    }

    #[test]
    fn takes_the_stop_out_of_the_event_that_paused_a_task_and_nothing_else() {
        let mut events = [
            json!({ "kind": "task.state", "data": { "task": 1, "from": "working", "to": "paused", "by": "chief", "stop": 2 } }),
            json!({ "kind": "task.state", "data": { "task": 1, "from": "paused", "to": "queued", "stop": 2 } }),
            json!({ "kind": "message.read", "data": { "message": 4, "stop": 9 } }),
        ];
        hold_apart_what_node_never_logs(&mut events);
        assert_eq!(
            events,
            [
                json!({ "kind": "task.state", "data": { "task": 1, "from": "working", "to": "paused", "by": "chief" } }),
                json!({ "kind": "task.state", "data": { "task": 1, "from": "paused", "to": "queued", "stop": 2 } }),
                json!({ "kind": "message.read", "data": { "message": 4, "stop": 9 } }),
            ]
        );
    }

    #[test]
    fn takes_the_look_out_of_a_deliverys_events_and_their_rows_and_nothing_else() {
        let mut events = [
            json!({ "kind": "delivery.begun", "data": { "message": 4, "attempt": 1, "look": { "restMs": 3000 } } }),
            json!({ "kind": "delivery.retried", "data": { "message": 4, "reason": "lost", "look": { "lastItem": "u-1" } } }),
            json!({ "kind": "message.read", "data": { "message": 4, "look": 9 } }),
        ];
        hold_apart_what_node_never_logs(&mut events);
        assert_eq!(
            events,
            [
                json!({ "kind": "delivery.begun", "data": { "message": 4, "attempt": 1 } }),
                json!({ "kind": "delivery.retried", "data": { "message": 4, "reason": "lost" } }),
                json!({ "kind": "message.read", "data": { "message": 4, "look": 9 } }),
            ]
        );
        let begun = r#"'{"message":4,"attempt":1,"look":{"status":"idle","lastItem":"u-1","restMs":3000}}'"#;
        let read = r#"'{"message":4,"look":9}'"#;
        let mut tables = json!({
            "event": {
                "columns": ["id", "kind", "data"],
                "rows": [["1", "'delivery.begun'", begun], ["2", "'message.read'", read]],
            },
        });
        hold_apart_what_node_never_writes(tables.as_object_mut().unwrap());
        assert_eq!(
            tables["event"]["rows"],
            json!([
                ["1", "'delivery.begun'", r#"'{"message":4,"attempt":1}'"#],
                ["2", "'message.read'", read],
            ])
        );
    }

    #[test]
    fn takes_the_stop_out_of_the_pause_rows_of_the_event_table_as_sqlite_quotes_them() {
        let pause = r#"'{"task":1,"from":"working","to":"paused","by":null,"because":"it''s out","stop":12}'"#;
        let other = r#"'{"task":1,"from":"paused","to":"queued","stop":12}'"#;
        let mut tables = json!({
            "event": {
                "columns": ["id", "kind", "data"],
                "rows": [["1", "'task.state'", pause], ["2", "'task.state'", other], ["3", "'message.sent'", pause]],
            },
        });
        hold_apart_what_node_never_writes(tables.as_object_mut().unwrap());
        assert_eq!(
            tables["event"]["rows"],
            json!([
                [
                    "1",
                    "'task.state'",
                    r#"'{"task":1,"from":"working","to":"paused","by":null,"because":"it''s out"}'"#
                ],
                ["2", "'task.state'", other],
                ["3", "'message.sent'", pause],
            ])
        );
    }

    #[test]
    fn takes_the_four_columns_and_their_values_out_and_nothing_else() {
        let mut tables = json!({
            "task": { "columns": ["id", "stop_seq"], "rows": [["1", "0"], ["2", "3"]] },
            "message": {
                "columns": ["id", "carried_by", "state", "claimed_at", "door_closed_at"],
                "rows": [["5", "NULL", "'queued'", "NULL", "NULL"]],
            },
            "event": { "columns": ["id"], "rows": [["1"]] },
        });
        hold_apart_what_node_never_writes(tables.as_object_mut().unwrap());
        assert_eq!(
            tables,
            json!({
                "task": { "columns": ["id"], "rows": [["1"], ["2"]] },
                "message": { "columns": ["id", "state"], "rows": [["5", "'queued'"]] },
                "event": { "columns": ["id"], "rows": [["1"]] },
            })
        );
    }

    #[test]
    fn takes_the_version_past_nodes_and_the_tester_out_of_the_two_checks_and_nothing_else() {
        let checks = |roles: &str| format!("CHECK (role IN ('human', {roles})) STRICT");
        let mut dump = json!({
            "userVersion": 12,
            "schema": [
                { "name": "participant", "sql": checks("'reviewer', 'tester', 'designer'") },
                { "name": "task", "sql": checks("'reviewer', 'tester', 'designer'") },
                { "name": "message", "sql": checks("'reviewer', 'tester', 'designer'") },
            ],
            "tables": {},
        });
        hold_apart_what_node_never_had_in_its_schema(&mut dump);
        assert_eq!(
            dump,
            json!({
                "userVersion": 11,
                "schema": [
                    { "name": "participant", "sql": checks("'reviewer', 'designer'") },
                    { "name": "task", "sql": checks("'reviewer', 'designer'") },
                    { "name": "message", "sql": checks("'reviewer', 'tester', 'designer'") },
                ],
                "tables": {},
            })
        );
    }

    #[test]
    fn leaves_a_schema_of_nodes_as_it_is() {
        let before = json!({
            "userVersion": 10,
            "schema": [{ "name": "participant", "sql": "CHECK (role IN ('reviewer', 'designer'))" }],
            "tables": {},
        });
        let mut dump = before.clone();
        hold_apart_what_node_never_had_in_its_schema(&mut dump);
        assert_eq!(dump, before);
        let mut tables_only = json!({ "tables": {} });
        hold_apart_what_node_never_had_in_its_schema(&mut tables_only);
        assert_eq!(tables_only, json!({ "tables": {} }));
    }

    #[test]
    fn takes_the_resume_mark_out_of_every_object_of_an_answer_and_nothing_else() {
        let mut answer = json!({
            "id": 1,
            "resumeOnStart": true,
            "projects": [{ "name": "app", "resumeOnStart": false, "gate": false }],
            "data": { "from": "open", "to": "suspended", "resumeOnStart": true },
        });
        hold_apart_the_resume_mark(&mut answer);
        assert_eq!(
            answer,
            json!({
                "id": 1,
                "projects": [{ "name": "app", "gate": false }],
                "data": { "from": "open", "to": "suspended" },
            })
        );
        let mut without = json!({ "gate": true });
        hold_apart_the_resume_mark(&mut without);
        assert_eq!(without, json!({ "gate": true }));
    }

    #[test]
    fn takes_the_resume_mark_out_of_text_with_the_comma_that_joined_it_and_nothing_else() {
        let project = r#"{"id":1,"gate":false,"resumeOnStart":false,"createdAt":"then"}"#;
        assert_eq!(
            without_the_resume_mark(project),
            r#"{"id":1,"gate":false,"createdAt":"then"}"#
        );
        let event = r#"{"from":"open","to":"suspended","resumeOnStart":true}"#;
        assert_eq!(
            without_the_resume_mark(event),
            r#"{"from":"open","to":"suspended"}"#
        );
        let other = r#"{"resumeOnStartAfter":false,"said":"resumeOnStart"}"#;
        assert_eq!(without_the_resume_mark(other), other);
    }

    #[test]
    fn takes_the_resume_mark_out_of_a_dump_its_column_its_lines_of_schema_and_its_events() {
        let project = |lines: &str| {
            format!(
                "CREATE TABLE project (\n    id INTEGER PRIMARY KEY AUTOINCREMENT,\n{lines}    gate INTEGER NOT NULL DEFAULT 0,\n    CONSTRAINT project_state_check CHECK (state IN ('open', 'suspended')),\n{}    CONSTRAINT project_gate_check CHECK (gate IN (0, 1))\n  ) STRICT",
                if lines.is_empty() { "" } else { RESUME_COLUMN_LINES[1] }
            )
        };
        let suspended = r#"'{"from":"open","to":"suspended","resumeOnStart":true}'"#;
        let opened = r#"'{"from":"suspended","to":"open"}'"#;
        let mut dump = json!({
            "userVersion": 11,
            "schema": [
                { "name": "project", "sql": project(RESUME_COLUMN_LINES[0]) },
                { "name": "task", "sql": project(RESUME_COLUMN_LINES[0]) },
            ],
            "tables": {
                "project": {
                    "columns": ["id", "resume_on_start", "gate"],
                    "rows": [["1", "0", "1"], ["2", "1", "0"]],
                },
                "event": {
                    "columns": ["id", "kind", "data"],
                    "rows": [
                        ["1", "'project.state'", suspended],
                        ["2", "'project.state'", opened],
                        ["3", "'task.state'", suspended],
                    ],
                },
            },
        });
        hold_apart_the_resume_mark_in_a_dump(&mut dump);
        assert_eq!(
            dump,
            json!({
                "userVersion": 11,
                "schema": [
                    { "name": "project", "sql": project("") },
                    { "name": "task", "sql": project(RESUME_COLUMN_LINES[0]) },
                ],
                "tables": {
                    "project": { "columns": ["id", "gate"], "rows": [["1", "1"], ["2", "0"]] },
                    "event": {
                        "columns": ["id", "kind", "data"],
                        "rows": [
                            ["1", "'project.state'", r#"'{"from":"open","to":"suspended"}'"#],
                            ["2", "'project.state'", opened],
                            ["3", "'task.state'", suspended],
                        ],
                    },
                },
            })
        );
        let held = dump.clone();
        hold_apart_the_resume_mark_in_a_dump(&mut dump);
        assert_eq!(dump, held, "a dump of this ledger's is left as it is");
    }

    #[test]
    fn leaves_a_dump_from_before_the_migration_as_it_is() {
        let before = json!({
            "task": { "columns": ["id"], "rows": [["1"]] },
            "message": { "columns": ["id", "state"], "rows": [["5", "'queued'"]] },
        });
        let mut tables = before.clone();
        hold_apart_what_node_never_writes(tables.as_object_mut().unwrap());
        assert_eq!(tables, before);
    }
}
