//! What only a later step's operation writes of copies and features (leads steps 18 to 20
//! and copy-per-task's switch), written for a test through the ledger's own connection.

use rusqlite::{params, OptionalExtension};

use crate::Ledger;

/// The tables, triggers and indexes migration 0051 made.
pub(super) const MADE: [&str; 30] = [
    "copy",
    "feature",
    "feature_landing",
    "feature_check",
    "participant_copy_fixed",
    "copy_named_once",
    "copy_target_fixed",
    "feature_landing_kept",
    "feature_landing_stays",
    "feature_check_kept",
    "feature_check_stays",
    "copy_source_fixed",
    "copy_carried_kept",
    "copy_written_once",
    "feature_landing_written_once",
    "feature_check_written_once",
    "task_of_task",
    "task_feature",
    "task_copy",
    "participant_copy",
    "copy_project",
    "copy_from",
    "copy_into",
    "feature_copy",
    "feature_landing_feature",
    "feature_landing_by",
    "feature_check_feature",
    "feature_check_by",
    "feature_check_recorded",
    "feature_check_evidence",
];

/// The landing tables and indexes migration 0052 made.
const MADE_0052: [&str; 4] = [
    "landing_attempt",
    "landing_proposal",
    "landing_attempt_copy",
    "landing_attempt_message",
];

/// Whether a schema object belongs to migration 0052.
pub fn made_by_0052(name: &str) -> bool {
    MADE_0052.contains(&name)
}

/// Whether a schema object belongs to the later check-delivery migration.
pub fn made_by_0053(name: &str) -> bool {
    ["feature_check_delivery", "feature_check_delivery_message"].contains(&name)
}

/// Each column migration 0051 added: its table, its name and its text as the migration wrote
/// it, which SQLite puts into the table's own after a comma.
pub(super) fn added() -> Vec<(&'static str, &'static str, &'static str)> {
    let migration = crate::MIGRATIONS
        .iter()
        .find(|sql| sql.contains("CREATE TABLE copy ("))
        .copied()
        .unwrap_or_default();
    migration
        .split("\nALTER TABLE ")
        .skip(1)
        .filter_map(|statement| {
            let (table, rest) = statement.split_once(" ADD COLUMN ")?;
            let (text, _) = rest.split_once(';')?;
            let column = text.split_whitespace().next()?;
            Some((table, column, text))
        })
        .collect()
}

fn run(ledger: &Ledger, sql: &str, values: impl rusqlite::Params) {
    let changed = ledger
        .sqlite()
        .execute(sql, values)
        .unwrap_or_else(|failed| panic!("{sql}: {failed}"));
    assert!(changed > 0, "{sql}: no row");
}

/// Whether the schema object `name` is one migration 0051 made, and not a column it added.
pub fn made_by_0051(name: &str) -> bool {
    MADE.contains(&name)
}

/// The text of table `table` as it was before migration 0051 added its columns to it.
pub fn before_0051(table: &str, sql: &str) -> String {
    added()
        .into_iter()
        .filter(|(added_to, _, _)| *added_to == table)
        .fold(sql.to_owned(), |sql, (_, _, text)| {
            sql.replace(&format!(", {text}"), "")
        })
}

/// The project's switch, which copy-per-task's page sets.
#[allow(clippy::panic)]
pub fn switch_copies(ledger: &Ledger, project: i64, on: bool) {
    run(
        ledger,
        "UPDATE project SET copies = ? WHERE id = ?",
        params![i64::from(on), project],
    );
}

fn task_id(ledger: &Ledger, project: i64, number: i64) -> i64 {
    ledger
        .sqlite()
        .query_row(
            "SELECT id FROM task WHERE project_id = ? AND number = ?",
            params![project, number],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or(-1)
}

/// A coordinator's task as 3.0.7 wrote one for a feature, its rows alone: `requester` asked it,
/// `assignee` holds it, in `state`, titled by the first line of `brief`, with no message and no
/// `feature` row (add one with [`make_feature`]). `cf feature open` wrote requester and assignee
/// the same coordinator, `working`; the chief's `--lead` wrote the chief and a lead. Its number.
#[allow(clippy::panic)]
pub fn put_coordinator_task(
    ledger: &Ledger,
    project: i64,
    requester: &str,
    assignee: &str,
    state: &str,
    brief: &str,
) -> i64 {
    let number: i64 = ledger
        .sqlite()
        .query_row(
            "SELECT COALESCE(MAX(number), 0) + 1 FROM task WHERE project_id = ?",
            [project],
            |row| row.get(0),
        )
        .unwrap_or_else(|error| panic!("the next number: {error}"));
    let title = brief.lines().next().unwrap_or_default();
    run(
        ledger,
        "INSERT INTO task (project_id, number, title, body, requester_id, assignee_id, state,
                           created_at, updated_at)
         SELECT ?1, ?2, ?3, ?4, r.id, a.id, ?7,
                strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
           FROM participant r, participant a
          WHERE r.project_id = ?1 AND r.handle = ?5 AND r.left_at IS NULL
            AND a.project_id = ?1 AND a.handle = ?6 AND a.left_at IS NULL",
        params![project, number, title, brief, requester, assignee, state],
    );
    number
}

/// Makes task `number` a feature, with its copy's row (named by nothing) where `with_copy`,
/// as opening a feature does; the copy's id.
#[allow(clippy::panic)]
pub fn make_feature(ledger: &Ledger, project: i64, number: i64, with_copy: bool) -> Option<i64> {
    let task = task_id(ledger, project, number);
    let copy = with_copy.then(|| {
        run(
            ledger,
            "INSERT INTO copy (project_id, task_number, created_at) VALUES (?, ?, 'x')",
            params![project, number],
        );
        ledger.sqlite().last_insert_rowid()
    });
    let because = (!with_copy).then_some("this project's folder is no git repository's root");
    run(
        ledger,
        "INSERT INTO feature (task_id, copy_id, no_copy_because) VALUES (?, ?, ?)",
        params![task, copy, because],
    );
    copy
}

/// Puts task `number` under feature `feature`, as `--feature` does.
#[allow(clippy::panic)]
pub fn put_under(ledger: &Ledger, project: i64, number: i64, feature: i64) {
    run(
        ledger,
        "UPDATE task SET feature_id = ? WHERE id = ?",
        params![
            task_id(ledger, project, feature),
            task_id(ledger, project, number)
        ],
    );
}

/// Has task `number` work in the copy of task `of`, as `--of` does.
#[allow(clippy::panic)]
pub fn put_of(ledger: &Ledger, project: i64, number: i64, of: i64) {
    run(
        ledger,
        "UPDATE task SET of_task = ? WHERE id = ?",
        params![
            task_id(ledger, project, of),
            task_id(ledger, project, number)
        ],
    );
}

/// Has task `number` work in the project's folder, as `--here` does.
#[allow(clippy::panic)]
pub fn put_here(ledger: &Ledger, project: i64, number: i64) {
    run(
        ledger,
        "UPDATE task SET here = 1 WHERE id = ?",
        params![task_id(ledger, project, number)],
    );
}

/// Records that task `number`'s accept brought its work at `head` into `into`, as an accept
/// does.
#[allow(clippy::panic)]
pub fn put_brought(ledger: &Ledger, project: i64, number: i64, head: &str, into: &str) {
    run(
        ledger,
        "UPDATE task SET brought_head = ?, brought_into = ?, brought_at = 'x' WHERE id = ?",
        params![head, into, task_id(ledger, project, number)],
    );
}

/// [`put_landed`], saying what the branch was before it.
#[allow(clippy::panic)]
pub fn put_landed_from(
    ledger: &Ledger,
    project: i64,
    number: i64,
    head: &str,
    branch: &str,
    target_was: &str,
) {
    run(
        ledger,
        "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
         VALUES (?, ?, ?, ?,
                 (SELECT id FROM participant WHERE project_id = ? AND role = 'chief'), 'x')",
        params![
            task_id(ledger, project, number),
            head,
            branch,
            target_was,
            project
        ],
    );
}

/// Records that feature `number` landed `head` on `branch`, as a landing does.
#[allow(clippy::panic)]
pub fn put_landed(ledger: &Ledger, project: i64, number: i64, head: &str, branch: &str) {
    run(
        ledger,
        "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
         VALUES (?, ?, ?, 'was',
                 (SELECT id FROM participant WHERE project_id = ? AND role = 'chief'), 'x')",
        params![task_id(ledger, project, number), head, branch, project],
    );
}

/// A landing 3.0.7 held at the gate for feature `number`: its owner `owner`'s note to itself,
/// gated, with the reason `landing`, in the words `cf feature land` wrote with approval on; the
/// note's id.
#[allow(clippy::panic)]
pub fn put_held_landing(ledger: &Ledger, project: i64, number: i64, owner: &str) -> i64 {
    let body = format!(
        "@{owner} would land T-{number}: cf/T-{number} from h0 to x1, by a fast-forward, as looked at. What would land: git diff h0 x1, in /copies/cf/T-{number}. Approve it and it lands, if neither branch moved since; decline it and nothing lands."
    );
    run(
        ledger,
        "INSERT INTO message (project_id, recipient_id, sender_id, kind, task_id, body, state,
                              reason, created_at)
         SELECT ?1, p.id, p.id, 'note', t.id, ?3, 'gated', 'landing', 'x'
           FROM participant p, task t
          WHERE p.project_id = ?1 AND p.handle = ?2 AND p.left_at IS NULL
            AND t.project_id = ?1 AND t.number = ?4",
        params![project, owner, body, number],
    );
    ledger.sqlite().last_insert_rowid()
}

/// A session of member `member` that 3.0.7 ran in a copy of its own, named and made, of task
/// `number` at `folder` (a participant's copy is written with it, never after): the session's
/// handle is `handle`; its id and its copy's.
#[allow(clippy::panic)]
pub fn put_copy_session(
    ledger: &Ledger,
    project: i64,
    member: &str,
    handle: &str,
    number: i64,
    folder: &str,
) -> (i64, i64) {
    run(
        ledger,
        "INSERT INTO copy (project_id, task_number, folder, branch, base, named_at, made_at,
                           created_at)
         VALUES (?1, ?2, ?3, 'cf/T-' || ?2, 'b0', 'x', 'x', 'x')",
        params![project, number, folder],
    );
    let copy = ledger.sqlite().last_insert_rowid();
    run(
        ledger,
        "INSERT INTO participant (project_id, handle, role, roles, harness, model, model_name,
                                  tier, member_id, copy_id, created_at)
         SELECT project_id, ?3, role, roles, harness, model, model_name, tier, id, ?4, 'x'
           FROM participant
          WHERE project_id = ?1 AND handle = ?2 AND member_id IS NULL AND left_at IS NULL",
        params![project, member, handle, copy],
    );
    (ledger.sqlite().last_insert_rowid(), copy)
}
