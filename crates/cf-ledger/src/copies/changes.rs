//! What a task's or a feature's Changes compare (leads step 24b; D1a's C10): the copy its
//! work is in, what it is brought into, what its accept brought and the paths carried in,
//! read in one go. Read only: Changes write nothing.

use rusqlite::{params, OptionalExtension};

use super::{carried_paths, copy, CopyRow};
use crate::model::LedgerError;
use crate::store::Store;

/// What the Changes of one task are read from.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesBasis {
    /// The task's number, as a refusal names it.
    pub number: i64,
    /// The copy its work is in: the task's own, or a feature's.
    pub copy: CopyRow,
    /// Whether the task is a feature, its copy the feature's own.
    pub feature: bool,
    /// Whether it is accepted.
    pub accepted: bool,
    /// The feature's copy it is brought into; none: the project's folder.
    pub into: Option<CopyRow>,
    /// The commit its accept brought, where it brought one.
    pub brought_head: Option<String>,
    /// The branch its accept brought it into.
    pub brought_into: Option<String>,
    /// What the commits earlier accepts of other tasks working in the same copy brought, the
    /// latest first: an accept's Changes start after the one before it.
    pub brought_before: Vec<String>,
    /// What the project's branch was before a feature first landed.
    pub before_first_landing: Option<String>,
    /// The branch a feature first landed on.
    pub first_landed_on: Option<String>,
    /// Every path carried into the copy, into each copy it started from, and into the copy it
    /// is brought into: none of them is listed or shown.
    pub carried: Vec<String>,
}

/// [`ChangesBasis`] of task `number` of `project`: refused `unknown-task`, `no-copy` and
/// `not-made`.
pub(crate) fn basis(store: &Store, project: i64, number: i64) -> Result<ChangesBasis, LedgerError> {
    let unknown = || LedgerError::refused_with("unknown-task", format!("no task T-{number}"), 404);
    let task = store
        .db
        .query_row(
            "SELECT t.id, t.state, t.copy_id, t.brought_head, t.brought_into, t.brought_at,
                    t.deleted_at,
                    f.task_id IS NOT NULL AS feature, f.copy_id AS feature_copy,
                    f.no_copy_because,
                    (SELECT l.target_was FROM feature_landing l
                      WHERE l.feature_id = t.id ORDER BY l.id LIMIT 1) AS before,
                    (SELECT l.branch FROM feature_landing l
                      WHERE l.feature_id = t.id ORDER BY l.id LIMIT 1) AS landed_on
               FROM task t LEFT JOIN feature f ON f.task_id = t.id
              WHERE t.project_id = ? AND t.number = ?",
            params![project, number],
            |row| {
                Ok(Task {
                    id: row.get("id")?,
                    state: row.get("state")?,
                    copy: row.get("copy_id")?,
                    brought_head: row.get("brought_head")?,
                    brought_into: row.get("brought_into")?,
                    brought_at: row.get("brought_at")?,
                    deleted: row.get::<_, Option<String>>("deleted_at")?.is_some(),
                    feature: row.get("feature")?,
                    feature_copy: row.get("feature_copy")?,
                    no_copy_because: row.get("no_copy_because")?,
                    before: row.get("before")?,
                    landed_on: row.get("landed_on")?,
                })
            },
        )
        .optional()?
        .ok_or_else(unknown)?;
    if task.deleted {
        return Err(unknown());
    }
    let id = if task.feature {
        task.feature_copy.ok_or_else(|| {
            let why = task
                .no_copy_because
                .as_deref()
                .unwrap_or("it was opened with none");
            no_copy(format!("T-{number} has no branch: {why}"))
        })?
    } else {
        task.copy.ok_or_else(|| {
            no_copy(format!(
                "T-{number} has no copy of its own: its changes are in the folder it works in"
            ))
        })?
    };
    let row = copy(store, id)?;
    if row.made_at.is_none() || row.branch.is_none() || row.base.is_none() {
        return Err(LedgerError::refused_with(
            "not-made",
            format!("T-{number}'s copy was never made: there is nothing to compare"),
            409,
        ));
    }
    let into = row.into_copy_id.map(|id| copy(store, id)).transpose()?;
    let mut carried = carried_paths(store, row.id)?;
    if let Some(into) = &into {
        for path in carried_paths(store, into.id)? {
            if !carried.contains(&path) {
                carried.push(path);
            }
        }
    }
    let brought_before = match (&task.brought_at, task.feature) {
        (Some(at), false) => {
            let mut earlier = store.db.prepare(
                "SELECT brought_head FROM task
                  WHERE copy_id = ?1 AND id <> ?2 AND brought_head IS NOT NULL
                    AND (brought_at < ?3 OR (brought_at = ?3 AND id < ?2))
                  ORDER BY brought_at DESC, id DESC",
            )?;
            let heads = earlier
                .query_map(params![row.id, task.id, at], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            heads
        }
        _ => Vec::new(),
    };
    Ok(ChangesBasis {
        number,
        copy: row,
        feature: task.feature,
        accepted: task.state == "accepted",
        into,
        brought_head: task.brought_head,
        brought_into: task.brought_into,
        brought_before,
        before_first_landing: task.before.filter(|_| task.feature),
        first_landed_on: task.landed_on.filter(|_| task.feature),
        carried,
    })
}

struct Task {
    id: i64,
    state: String,
    copy: Option<i64>,
    brought_head: Option<String>,
    brought_into: Option<String>,
    brought_at: Option<String>,
    deleted: bool,
    feature: bool,
    feature_copy: Option<i64>,
    no_copy_because: Option<String>,
    before: Option<String>,
    landed_on: Option<String>,
}

fn no_copy(words: String) -> LedgerError {
    LedgerError::refused_with("no-copy", words, 409)
}
