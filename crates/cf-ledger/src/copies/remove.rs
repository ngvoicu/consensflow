//! A kept copy and its removal, the ledger's half (leads step 24a, `[LEAD-38]`; D1a decisions
//! 37 to 44). Every copy stays until the person removes it: the list says what the ledger holds
//! of each ([`kept_copies`]), one write opens a Remove and marks the copy ([`begin_remove`]),
//! and one write ends it, the row marked removed or not ([`copy_removed`]). While a copy is
//! marked no task enters it, as while an accept's mark holds it. A mark a stop left is settled
//! at the next start ([`tell_stopped_remove`]). A cancelled task's copy is marked for its build
//! folders to be freed ([`mark_build_to_free`]), and the freeing ends with one write
//! ([`build_freed`]). No branch is ever deleted: a removed copy's row stays, and names it.

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use super::{copy, CopyRow};
use crate::model::LedgerError;
use crate::queue::{send, Sent};
use crate::store::Store;
use cf_proto::copies::{KeptCopies, KeptCopy};

/// A page of the kept copies holds 200 at most.
pub const KEPT_PAGE: i64 = 200;

/// The states of a task at work in a window: one in hand or paused.
const AT_WORK: &str = "('queued', 'working', 'waiting', 'paused')";

/// A kept copy: its row, and what the page is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub row: CopyRow,
    pub view: KeptCopy,
}

/// What a Remove asks of the engine: the copy, marked, and every participant whose window works
/// in it, departed ones too (D13).
#[derive(Debug, Clone, PartialEq)]
pub struct RemovePlan {
    pub copy: CopyRow,
    pub windows: Vec<i64>,
}

/// What a removal came to: whether the folder was gone already, and how many paths it left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RemovedCopy {
    pub gone: bool,
    pub left: u64,
}

/// What a start saw of a Remove a stop cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoppedRemove {
    /// Git no longer lists the folder: `left` where it still holds something.
    Gone { left: bool },
    /// The folder is still its worktree.
    Kept,
    /// What git has of it could not be read.
    Unread,
}

/// What the freeing of a copy's build folders came to: the folders freed, and each left with
/// why, in the words a note says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Freed {
    pub freed: Vec<String>,
    pub left: Vec<(String, &'static str)>,
}

fn busy_words(kind: &str, by: i64, of: i64) -> LedgerError {
    super::accept::held(kind, by, of)
}

/// The kept copy `id` of `project`, whatever its state: one whose folder was never named is no
/// kept copy.
fn kept_row(store: &Store, project: i64, id: i64) -> Result<CopyRow, LedgerError> {
    let row = copy(store, id)?;
    if row.project_id != project || row.folder.is_none() {
        return Err(LedgerError::refused_with(
            "unknown-copy",
            format!("no copy {id}"),
            404,
        ));
    }
    Ok(row)
}

/// The feature whose own copy `copy` is, by its task's id.
fn feature_of(store: &Store, copy: i64) -> Result<Option<i64>, LedgerError> {
    super::feature_in(store, copy)
}

/// What the page is told of `row`.
fn view(store: &Store, row: &CopyRow) -> Result<KeptCopy, LedgerError> {
    let task: Option<(String, String)> = store
        .db
        .query_row(
            "SELECT title, state FROM task WHERE project_id = ? AND number = ? AND deleted_at IS NULL",
            params![row.project_id, row.task_number],
            |found| Ok((found.get(0)?, found.get(1)?)),
        )
        .optional()?;
    let feature = feature_of(store, row.id)?;
    let landed: Option<String> = match feature {
        Some(feature) => store
            .db
            .query_row(
                "SELECT head FROM feature_landing WHERE feature_id = ? ORDER BY id DESC LIMIT 1",
                [feature],
                |found| found.get(0),
            )
            .optional()?,
        None => None,
    };
    let into = match row.into_copy_id {
        Some(into) => Some(copy(store, into)?.task_number),
        None => None,
    };
    let (free_build, removed_at): (i64, Option<String>) = store.db.query_row(
        "SELECT free_build, removed_at FROM copy WHERE id = ?",
        [row.id],
        |found| Ok((found.get(0)?, found.get(1)?)),
    )?;
    let (title, state) = task.unzip();
    Ok(KeptCopy {
        id: row.id,
        task: row.task_number,
        title,
        state,
        feature: feature.is_some(),
        into,
        landed,
        folder: row.folder.clone().unwrap_or_default(),
        branch: row.branch.clone().unwrap_or_default(),
        base: row.base.clone().unwrap_or_default(),
        made_at: row.made_at.clone(),
        removed_at,
        busy: row.busy.clone(),
        at_work: at_work(store, row.id)?,
        carried: row.carried.len(),
        free_build: free_build == 1,
    })
}

/// The tasks queued, working, waiting or paused in a window whose copy is `copy`.
fn at_work(store: &Store, copy: i64) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "SELECT t.number FROM task t JOIN participant p ON p.id = t.assignee_id
              WHERE p.copy_id = ? AND t.deleted_at IS NULL AND t.state IN {AT_WORK}
              ORDER BY t.number"
        ))?
        .query_map([copy], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The project's copies that have a folder named and are not removed, oldest first, from after
/// `after`, 200 a page (`copies.list`). Read only, and no git.
pub(crate) fn kept_copies(
    store: &Store,
    project: i64,
    after: Option<i64>,
) -> Result<KeptCopies, LedgerError> {
    store.project_row(project)?;
    let total: i64 = store.db.query_row(
        "SELECT count(*) FROM copy WHERE project_id = ? AND folder IS NOT NULL AND removed_at IS NULL",
        [project],
        |row| row.get(0),
    )?;
    let rows: Vec<CopyRow> = store
        .db
        .prepare(
            "SELECT * FROM copy WHERE project_id = ? AND folder IS NOT NULL AND removed_at IS NULL
                AND id > ? ORDER BY id LIMIT ?",
        )?
        .query_map(
            params![project, after.unwrap_or(0), KEPT_PAGE + 1],
            super::read,
        )?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > usize::try_from(KEPT_PAGE).unwrap_or(usize::MAX);
    let mut copies = Vec::new();
    for row in rows
        .iter()
        .take(usize::try_from(KEPT_PAGE).unwrap_or(usize::MAX))
    {
        copies.push(view(store, row)?);
    }
    let next = more.then(|| copies.last().map(|copy| copy.id)).flatten();
    Ok(KeptCopies {
        copies,
        next,
        total,
    })
}

/// The kept copy `id` of `project`, removed ones too.
pub(crate) fn kept_copy(store: &Store, project: i64, id: i64) -> Result<Kept, LedgerError> {
    store.project_row(project)?;
    let row = kept_row(store, project, id)?;
    let view = view(store, &row)?;
    Ok(Kept { row, view })
}

/// Every refusal of the ledger's that a Remove of `id` meets now, in its order (rules 2 to 7 of
/// the contract's section 3.1); `first` stops at the first. Rule 1, no such copy, refuses the
/// read itself.
fn refusals(
    store: &Store,
    project: i64,
    id: i64,
    first: bool,
) -> Result<(CopyRow, Vec<LedgerError>), LedgerError> {
    store.project_row(project)?;
    let row = kept_row(store, project, id)?;
    let n = row.task_number;
    let mut found = Vec::new();
    macro_rules! refuse {
        ($error:expr) => {{
            found.push($error);
            if first {
                return Ok((row, found));
            }
        }};
    }
    // 2: never made.
    if row.made_at.is_none() {
        refuse!(LedgerError::refused_with(
            "not-made",
            format!("T-{n}'s copy was never made: there is no folder to remove"),
            409,
        ));
    }
    // 3: removed already.
    if row.removed_at.is_some() {
        let branch = row.branch.clone().unwrap_or_default();
        refuse!(LedgerError::refused_with(
            "already-removed",
            format!(
                "T-{n}'s copy was removed already: its branch {branch} is still in the repository"
            ),
            409,
        ));
    }
    // 4: marked, or an accept is bringing a copy into it.
    if let (Some(kind), Some(by)) = (row.busy.as_deref(), row.busy_task) {
        refuse!(busy_words(kind, by, n));
    }
    let bringing: Option<i64> = store
        .db
        .query_row(
            "SELECT busy_task FROM copy WHERE into_copy_id = ? AND busy = 'accept' ORDER BY id LIMIT 1",
            [row.id],
            |found| found.get(0),
        )
        .optional()?
        .flatten();
    if let Some(m) = bringing {
        refuse!(LedgerError::refused_with(
            "copy-busy",
            format!(
                "T-{m}'s work is being brought into T-{n}'s branch: try again once its accept ends"
            ),
            409,
        ));
    }
    // 5: a task at work in a window of it.
    if let Some(m) = at_work(store, row.id)?.first() {
        refuse!(LedgerError::refused_with(
            "copy-in-use",
            format!("T-{m} is at work in T-{n}'s copy: remove it once T-{m} is finished"),
            409,
        ));
    }
    // 6: a task whose work is in it is Done and not accepted.
    let undecided: Option<i64> = store
        .db
        .query_row(
            "SELECT t.number FROM task t JOIN copy c ON c.id = t.copy_id
              WHERE t.copy_id = ? AND c.brings_in = 1 AND t.state = 'done' AND t.deleted_at IS NULL
              ORDER BY t.number LIMIT 1",
            [row.id],
            |found| found.get(0),
        )
        .optional()?;
    if let Some(m) = undecided {
        refuse!(LedgerError::refused_with(
            "work-not-decided",
            format!(
                "T-{m} is done and not accepted: its accept brings its work in from this copy. Accept or cancel T-{m}, then remove it"
            ),
            409,
        ));
    }
    // 7: a feature's own copy, while the feature is changed or landed from it (D8).
    if let Some(feature) = feature_of(store, row.id)? {
        let decided: bool = store
            .db
            .query_row(
                "SELECT deleted_at IS NOT NULL OR state IN ('accepted', 'cancelled') FROM task WHERE id = ?",
                [feature],
                |found| found.get(0),
            )
            .optional()?
            .unwrap_or(true);
        if !decided {
            refuse!(LedgerError::refused_with(
                "feature-in-use",
                format!(
                    "T-{n} is a feature that is not accepted or cancelled: its folder is where it is changed and landed from"
                ),
                409,
            ));
        }
        let landing: bool = store.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM landing_attempt WHERE copy_id = ?1)
                 OR EXISTS (SELECT 1 FROM message WHERE task_id = ?2 AND kind = 'note'
                              AND state = 'gated' AND reason = ?3)",
            params![row.id, feature, super::LANDING],
            |found| found.get(0),
        )?;
        if landing {
            refuse!(LedgerError::refused_with(
                "feature-in-use",
                format!(
                    "T-{n}'s landing is not settled: remove its copy once it has landed or was declined"
                ),
                409,
            ));
        }
        let unfinished: Option<i64> = store
            .db
            .query_row(
                "SELECT number FROM task WHERE feature_id = ? AND deleted_at IS NULL
                    AND state IN ('open', 'queued', 'working', 'waiting', 'paused', 'done')
                  ORDER BY number LIMIT 1",
                [feature],
                |found| found.get(0),
            )
            .optional()?;
        if let Some(m) = unfinished {
            refuse!(LedgerError::refused_with(
                "feature-in-use",
                format!(
                    "T-{m}, under T-{n}, is not finished: its accept brings its work into this folder"
                ),
                409,
            ));
        }
    }
    Ok((row, found))
}

/// Every refusal of the ledger's a Remove of `id` would meet now: read only.
pub(crate) fn remove_refusals(
    store: &Store,
    project: i64,
    id: i64,
) -> Result<Vec<LedgerError>, LedgerError> {
    Ok(refusals(store, project, id, false)?.1)
}

/// Opens the Remove of copy `id` of `project`: refused at the first of the ledger's rules that
/// holds, else the copy is marked `remove`, the person's. One write.
pub(crate) fn begin_remove(
    store: &mut Store,
    project: i64,
    id: i64,
) -> Result<RemovePlan, LedgerError> {
    store.write(|store| {
        let (row, mut found) = refusals(store, project, id, true)?;
        if let Some(refusal) = found.pop() {
            return Err(refusal);
        }
        let at = store.at();
        store.db.execute(
            "UPDATE copy SET busy = 'remove', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ?
              WHERE id = ?",
            params![row.task_number, "human", at, row.id],
        )?;
        let windows = copy_windows(store, row.id)?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        Ok(RemovePlan {
            copy: copy(store, row.id)?,
            windows,
        })
    })
}

/// Every participant whose window works in copy `id`, departed ones too, with its handle (D13).
pub(crate) fn copy_windows(store: &Store, id: i64) -> Result<Vec<(i64, String)>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT id, handle FROM participant WHERE copy_id = ? ORDER BY id")?
        .query_map([id], |found| Ok((found.get(0)?, found.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn require_marked(store: &Store, id: i64) -> Result<CopyRow, LedgerError> {
    let row = copy(store, id)?;
    if row.busy.as_deref() != Some("remove") {
        return Err(LedgerError::refused_with(
            "not-marked",
            format!(
                "T-{}'s copy is not marked for this removal: nothing was written",
                row.task_number
            ),
            409,
        ));
    }
    Ok(row)
}

fn clear(store: &mut Store, id: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL
          WHERE id = ? AND busy = 'remove'",
        [id],
    )?;
    Ok(())
}

fn removed(store: &mut Store, id: i64) -> Result<(), LedgerError> {
    let at = store.at();
    store.db.execute(
        "UPDATE copy SET removed_at = ?, free_build = 0, busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL
          WHERE id = ? AND busy = 'remove'",
        params![at, id],
    )?;
    Ok(())
}

/// Ends the Remove that marked copy `id`: with `Some`, the row is marked removed and the
/// removal logged; with `None`, only the mark is cleared. Refused where the copy is not marked
/// for a removal; either way what the mark held back is released.
pub(crate) fn copy_removed(
    store: &mut Store,
    id: i64,
    done: Option<&RemovedCopy>,
) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = require_marked(store, id)?;
        match done {
            Some(done) => {
                removed(store, id)?;
                let mut data = json!({
                    "copy": id,
                    "task": row.task_number,
                    "folder": row.folder,
                    "branch": row.branch,
                });
                if done.gone {
                    data["gone"] = json!(true);
                }
                if done.left > 0 {
                    data["left"] = json!(done.left);
                }
                store.log(row.project_id, "copy.removed", data)?;
            }
            None => clear(store, id)?,
        }
        crate::tasks::release_ready(store, row.project_id)
    })
}

/// The Removes a stop left marked: read only, at the start.
pub(crate) fn stopped_removes(store: &Store) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT id FROM copy WHERE busy = 'remove' ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Settles the Remove a stop left marked on copy `id`, with what the start saw (D7): the row
/// marked removed where git no longer lists the folder, else only the mark cleared, and one note
/// to the person. One write. Nothing is repaired or deleted.
pub(crate) fn tell_stopped_remove(
    store: &mut Store,
    id: i64,
    seen: StoppedRemove,
) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = copy(store, id)?;
        if row.busy.as_deref() != Some("remove") {
            return Ok(());
        }
        let n = row.task_number;
        let folder = row.folder.clone().unwrap_or_default();
        let branch = row.branch.clone().unwrap_or_default();
        let opening = format!("ConsensFlow stopped while it was removing T-{n}'s copy.");
        let (body, was_removed) = match seen {
            StoppedRemove::Gone { left } => {
                removed(store, id)?;
                let mut body = format!(
                    "{opening} git no longer lists {folder} as a worktree, so the copy is marked removed. Its branch {branch} stays."
                );
                if left {
                    body.push_str(" The folder still holds files: delete it by hand.");
                }
                (body, true)
            }
            StoppedRemove::Kept => {
                clear(store, id)?;
                (
                    format!(
                        "{opening} {folder} is still its worktree, and nothing was marked. Files ConsensFlow had carried into it may be gone. Remove it again in Project settings."
                    ),
                    false,
                )
            }
            StoppedRemove::Unread => {
                clear(store, id)?;
                (
                    format!(
                        "{opening} What git has of {folder} could not be read, and nothing was marked. Look there, then remove it again in Project settings."
                    ),
                    false,
                )
            }
        };
        let project = row.project_id;
        let task: Option<i64> = store
            .db
            .query_row(
                "SELECT number FROM task WHERE project_id = ? AND number = ? AND deleted_at IS NULL",
                params![project, n],
                |found| found.get(0),
            )
            .optional()?;
        send(
            store,
            project,
            &Sent {
                to: "human",
                task,
                kind: "note",
                body: &body,
                ..Sent::default()
            },
        )?;
        store.log(
            project,
            "copy.stopped",
            json!({ "copy": id, "remove": true, "removed": was_removed }),
        )?;
        crate::tasks::release_ready(store, project)
    })
}

/// Marks copy `id` for its build folders to be freed: only one that is made and not removed.
pub(crate) fn mark_build_to_free(store: &mut Store, id: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "UPDATE copy SET free_build = 1 WHERE id = ? AND made_at IS NOT NULL AND removed_at IS NULL",
        [id],
    )?;
    Ok(())
}

/// At the cancel of `task`: its copy, and a feature's own copy where it is a feature, marked for
/// their build folders to be freed, only where the project names a build folder.
pub(crate) fn mark_builds_of(
    store: &mut Store,
    project: i64,
    task: &crate::views::TaskRow,
) -> Result<(), LedgerError> {
    if store.project_row(project)?.build_folders.is_empty() {
        return Ok(());
    }
    if let Some(id) = task.copy_id {
        mark_build_to_free(store, id)?;
    }
    let own: Option<i64> = store
        .db
        .query_row(
            "SELECT copy_id FROM feature WHERE task_id = ?",
            [task.id],
            |found| found.get(0),
        )
        .optional()?
        .flatten();
    if let Some(id) = own {
        mark_build_to_free(store, id)?;
    }
    Ok(())
}

/// The copies whose build folders wait to be freed: one scan of `copy`.
pub(crate) fn builds_to_free(store: &Store) -> Result<Vec<CopyRow>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT * FROM copy WHERE free_build = 1 ORDER BY id")?
        .query_map([], super::read)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Ends the freeing of copy `id`'s build folders, whatever it came to: the mark cleared, the
/// event, and one note to the person where a folder was left. Nothing is tried again.
pub(crate) fn build_freed(store: &mut Store, id: i64, freed: &Freed) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = copy(store, id)?;
        store
            .db
            .execute("UPDATE copy SET free_build = 0 WHERE id = ?", [id])?;
        let n = row.task_number;
        let left: Vec<serde_json::Value> = freed
            .left
            .iter()
            .map(|(folder, why)| json!({ "folder": folder, "why": why }))
            .collect();
        store.log(
            row.project_id,
            "copy.build_freed",
            json!({ "copy": id, "task": n, "freed": freed.freed, "left": left }),
        )?;
        if freed.left.is_empty() {
            return Ok(());
        }
        let named = freed
            .left
            .iter()
            .map(|(folder, why)| format!("{folder} ({why})"))
            .collect::<Vec<_>>()
            .join(", ");
        let body = format!(
            "T-{n} was cancelled, and ConsensFlow did not free these build folders in its copy {}: {named}. It does not try again: delete them by hand.",
            row.folder.as_deref().unwrap_or_default()
        );
        let task: Option<i64> = store
            .db
            .query_row(
                "SELECT number FROM task WHERE project_id = ? AND number = ? AND deleted_at IS NULL",
                params![row.project_id, n],
                |found| found.get(0),
            )
            .optional()?;
        send(
            store,
            row.project_id,
            &Sent {
                to: "human",
                task,
                kind: "note",
                body: &body,
                ..Sent::default()
            },
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{open_ledger, NewProject, Options};

    /// `removed` marks only a row its own Remove marked: a row marked by nothing, or by an
    /// accept, is left as it was, whatever its caller read before.
    #[test]
    fn removed_writes_only_a_row_marked_remove() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger =
            open_ledger(&dir.path().join("consensflow.db"), Options::default()).unwrap();
        let project = ledger
            .create_project(&NewProject {
                directory: "/work/app".to_owned(),
                name: "app".to_owned(),
                chief: Some(crate::NewChief {
                    harness: "claude-code".to_owned(),
                    model: None,
                    effort: None,
                    model_name: None,
                }),
                leads: Vec::new(),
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
        let db = ledger.sqlite();
        db.execute(
            "INSERT INTO copy (project_id, task_number, folder, made_at, created_at)
             VALUES (?1, 1, '/c/T-1', 'x', 'x'), (?1, 2, '/c/T-2', 'x', 'x'), (?1, 3, '/c/T-3', 'x', 'x')",
            [project],
        )
        .unwrap();
        db.execute_batch(
            "UPDATE copy SET busy = 'accept', busy_task = 2 WHERE task_number = 2;
             UPDATE copy SET busy = 'remove', busy_task = 3 WHERE task_number = 3;",
        )
        .unwrap();
        let ids: Vec<i64> = db
            .prepare("SELECT id FROM copy ORDER BY task_number")
            .unwrap()
            .query_map([], |found| found.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for id in &ids {
            super::removed(ledger.store_for_tests_mut(), *id).unwrap();
        }
        let after: Vec<(Option<String>, Option<String>)> = ledger
            .sqlite()
            .prepare("SELECT removed_at, busy FROM copy ORDER BY task_number")
            .unwrap()
            .query_map([], |found| Ok((found.get(0)?, found.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(after[0], (None, None), "marked by nothing");
        assert_eq!(after[1], (None, Some("accept".to_owned())), "an accept's");
        assert!(after[2].0.is_some() && after[2].1.is_none(), "its own");
    }
}
