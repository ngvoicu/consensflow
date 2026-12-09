//! The accept's ledger half (D1a's C04b, for the leads' features: step 19). A task whose work
//! is in a copy of its own is accepted only once the engine has brought that work into its
//! target, the feature's branch or, under no feature, the project's: one write opens the accept
//! and marks the copy ([`begin_accept`]), and one write ends it, with the accept
//! ([`accept_brought`]) or without ([`end_accept`]). While a copy is marked no task enters it.
//! A mark a stop left is told once, at the next start ([`tell_stopped`]), and never repaired.
//!
//! A task with no copy to bring in is accepted as before, on today's route: nothing here is
//! asked of it.

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use super::{carried_paths, copy, CopyRow};
use crate::actor::{decider_of, require_decider_by};
use crate::model::{self, LedgerError, MAX_BODY};
use crate::queue::{send, Sent};
use crate::store::Store;
use crate::tasks::{accept_brought_task, require_task_state};
use crate::views::TaskRow;
use cf_base::js;
use cf_proto::ledger::TaskView;

/// What an accept asks of the engine: nothing, or a copy's work brought into its target.
#[derive(Debug, Clone, PartialEq)]
pub enum AcceptPlan {
    /// The task has no work in a copy to bring in: today's accept.
    Plain,
    /// The task's copy, marked for this accept.
    Bring(Box<Bring>),
}

/// A copy's work to bring in, as the engine is given it.
#[derive(Debug, Clone, PartialEq)]
pub struct Bring {
    /// The task's copy, marked.
    pub copy: CopyRow,
    /// The copy whose branch it is brought into (a feature's); none: the branch checked out
    /// in the project's folder.
    pub into: Option<CopyRow>,
    /// The task's number and title, for the leftover commit ("T-12: its title").
    pub number: i64,
    pub title: String,
    /// The result the accept decides, as the mark names it.
    pub result: Option<i64>,
    /// Every path carried into the copy, into every copy it started from, and into its target.
    pub carried: Vec<String>,
}

/// What the engine brought: the commit that is now in the target's branch.
#[derive(Debug, Clone, PartialEq)]
pub struct Brought {
    pub project: i64,
    pub number: i64,
    pub by: String,
    /// What the one who accepts a failed task checked: its result. None for a done task.
    pub checked: Option<String>,
    pub copy: i64,
    pub result: Option<i64>,
    /// The commit brought in.
    pub head: String,
    /// The branch it is in.
    pub into: String,
}

/// What a start saw of a mark a stop left: ConsensFlow's own reading of both folders, never
/// git's words.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Seen {
    pub copy: String,
    pub target: String,
}

fn busy(task: i64, of: i64) -> LedgerError {
    LedgerError::refused_with(
        "copy-busy",
        format!(
            "T-{of}'s copy is held by the accept of T-{task}, which is bringing its work in: try again once it ends"
        ),
        409,
    )
}

/// The refusal of a move into a copy that `kind` (an accept, a landing or a removal) of
/// T-`task` holds.
pub(super) fn held(kind: &str, task: i64, of: i64) -> LedgerError {
    if kind == "remove" {
        return LedgerError::refused_with(
            "copy-busy",
            format!("T-{of}'s copy is being removed: try again once it ends"),
            409,
        );
    }
    if kind == "land" {
        return LedgerError::refused_with(
            "copy-busy",
            format!(
                "T-{of}'s copy is held by the landing of T-{task}, which is landing it: try again once it ends"
            ),
            409,
        );
    }
    busy(task, of)
}

/// The copy task `task`'s accept has work to bring in from; none where it has none.
pub(crate) fn work_to_bring(store: &Store, task: &TaskRow) -> Result<Option<CopyRow>, LedgerError> {
    let Some(id) = task.copy_id else {
        return Ok(None);
    };
    let row = copy(store, id)?;
    Ok(row.brings_in.then_some(row))
}

/// Refuses an accept that is not the engine's bring-in for a task with work in a copy (D1a
/// decision 23): the plain accept, the accept of a failed task, a batch and a plan.
pub(crate) fn require_no_bring_in(store: &Store, task: &TaskRow) -> Result<(), LedgerError> {
    let Some(row) = work_to_bring(store, task)? else {
        return Ok(());
    };
    let number = task.number;
    let branch = row.branch.as_deref().unwrap_or("its branch");
    Err(LedgerError::refused_with(
        "needs-bring-in",
        format!(
            "T-{number}'s work is in its copy, on {branch}: its accept brings that work in first. Accept it alone: cf task accept T-{number}"
        ),
        409,
    ))
}

/// The copy marked by an accept or a landing that holds the copy task `task` works in, or
/// would open in; the task whose accept or landing it is.
pub(crate) fn held_by_an_accept(store: &Store, task: &TaskRow) -> Result<Option<i64>, LedgerError> {
    Ok(held_by(store, task)?.map(|(_, by)| by))
}

/// [`held_by_an_accept`], with what holds it: `accept`, `land` or `remove`.
fn held_by(store: &Store, task: &TaskRow) -> Result<Option<(String, i64)>, LedgerError> {
    let window = match task.assignee_id {
        Some(window) => store.participant_row(window)?.copy_id,
        None => None,
    };
    let of = match task.of_task {
        Some(of) => super::copy_of(store, of)?,
        None => None,
    };
    for id in [window, task.copy_id, of].into_iter().flatten() {
        let held: Option<(Option<String>, Option<i64>)> = store
            .db
            .query_row(
                "SELECT busy, busy_task FROM copy WHERE id = ?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((Some(kind), Some(by))) = held {
            if kind == "accept" || kind == "land" || kind == "remove" {
                return Ok(Some((kind, by)));
            }
        }
    }
    Ok(None)
}

/// Refuses a move of `task` into a copy an accept holds (D1a decision 25): a follow-up given
/// now, a reopen, a resume.
pub(crate) fn require_not_held(store: &Store, task: &TaskRow) -> Result<(), LedgerError> {
    match held_by(store, task)? {
        Some((kind, by)) => Err(held(&kind, by, task.number)),
        None => Ok(()),
    }
}

/// Refuses the cancel of a task whose accept holds its copy.
pub(crate) fn require_not_accepting(store: &Store, task: &TaskRow) -> Result<(), LedgerError> {
    let Some(id) = task.copy_id else {
        return Ok(());
    };
    let row: Option<(Option<String>, Option<i64>)> = store
        .db
        .query_row(
            "SELECT busy, busy_task FROM copy WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match row {
        Some((Some(kind), Some(by))) if kind == "accept" && by == task.number => {
            Err(busy(by, task.number))
        }
        _ => Ok(()),
    }
}

/// The latest result of `task` that is not withdrawn.
fn latest_result(store: &Store, task: i64) -> Result<Option<i64>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT max(id) FROM message WHERE task_id = ? AND kind = 'result' AND state != 'cancelled'",
            [task],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// Opens the accept of task `number` by `by` (D1a decision 24): the task's state, the
/// person's gate, its decider, and that no other task is in hand or paused in the copy; then
/// the copy is marked with the task, its result and who accepts. All of it or none. A task
/// with no work in a copy to bring in writes nothing: [`AcceptPlan::Plain`].
pub(crate) fn begin_accept(
    store: &mut Store,
    project: i64,
    number: i64,
    by: &str,
    checked: Option<&str>,
) -> Result<AcceptPlan, LedgerError> {
    store.write(|store| {
        store.participant_by_handle(project, by)?;
        let task = store.task_row(project, number)?;
        let Some(row) = work_to_bring(store, &task)? else {
            return Ok(AcceptPlan::Plain);
        };
        require_decider_by(store, project, &task, by, "accept")?;
        if task.state == "failed" {
            if js::trim(checked.unwrap_or_default()).is_empty() {
                return Err(LedgerError::refused(
                    "checked-needed",
                    format!(
                        "T-{number} failed: accepting it takes the words of what you checked, which are its result: cf task accept T-{number} \"what I checked\""
                    ),
                ));
            }
            model::require_text(checked.unwrap_or_default(), "body", MAX_BODY)?;
        } else {
            require_task_state(&task, &["done"], "accept")?;
        }
        crate::tasks::require_result_received(store, &task, by)?;
        let into = require_its_own_target(store, &task, &row)?;
        if let (Some(kind), Some(by)) = (row.busy.as_deref(), row.busy_task) {
            return Err(held(kind, by, number));
        }
        if let Some(into) = &into {
            if into.busy.is_some() {
                return Err(LedgerError::refused_with(
                    "copy-busy",
                    format!(
                        "T-{}'s copy is busy with its {}: try again once it ends",
                        into.task_number,
                        into.busy.as_deref().unwrap_or("work")
                    ),
                    409,
                ));
            }
        }
        let others: Vec<i64> = store
            .db
            .prepare(
                "SELECT t.number FROM task t JOIN participant p ON p.id = t.assignee_id
                  WHERE p.copy_id = ? AND t.id != ?
                    AND t.state IN ('queued', 'working', 'waiting', 'paused')
                  ORDER BY t.number",
            )?
            .query_map(params![row.id, task.id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if let Some(other) = others.first() {
            return Err(LedgerError::refused_with(
                "copy-in-use",
                format!(
                    "T-{other} is at work in T-{number}'s copy: accept T-{number} once T-{other} is done or paused no more"
                ),
                409,
            ));
        }
        let result = latest_result(store, task.id)?;
        let at = store.at();
        store.db.execute(
            "UPDATE copy SET busy = 'accept', busy_task = ?, busy_result = ?, busy_by = ?, busy_since = ?
              WHERE id = ?",
            params![number, result, by, at, row.id],
        )?;
        let mut carried = carried_paths(store, row.id)?;
        if let Some(into) = &into {
            for path in carried_paths(store, into.id)? {
                if !carried.contains(&path) {
                    carried.push(path);
                }
            }
        }
        Ok(AcceptPlan::Bring(Box::new(Bring {
            copy: copy(store, row.id)?,
            into,
            number,
            title: task.title.clone(),
            result,
            carried,
        })))
    })
}

/// The copy `row`'s work is brought into, held to the task's own feature (the features page,
/// section 3): a task under feature A is brought into A's branch alone, never B's nor the
/// project's; one under no feature into the project's.
fn require_its_own_target(
    store: &Store,
    task: &TaskRow,
    row: &CopyRow,
) -> Result<Option<CopyRow>, LedgerError> {
    let features = match task.feature_id {
        Some(feature) => store
            .db
            .query_row(
                "SELECT copy_id FROM feature WHERE task_id = ?",
                [feature],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten(),
        None => None,
    };
    if row.into_copy_id != features {
        let number = task.number;
        return Err(LedgerError::refused_with(
            "not-its-feature",
            format!(
                "T-{number}'s copy is not brought into its own feature's branch: nothing was brought in"
            ),
            409,
        ));
    }
    row.into_copy_id.map(|into| copy(store, into)).transpose()
}

/// Ends the accept the engine brought in: the head and the branch on the task, the mark
/// cleared, and the accept, in one write. Refused unless the mark still names this task and
/// this result (D1a decision 29).
pub(crate) fn accept_brought(
    store: &mut Store,
    brought: &Brought,
) -> Result<TaskView, LedgerError> {
    store.write(|store| {
        let row = copy(store, brought.copy)?;
        let marked: (Option<String>, Option<i64>, Option<i64>) = store.db.query_row(
            "SELECT busy, busy_task, busy_result FROM copy WHERE id = ?",
            [row.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if marked
            != (
                Some("accept".to_owned()),
                Some(brought.number),
                brought.result,
            )
        {
            return Err(LedgerError::refused_with(
                "not-marked",
                format!(
                    "T-{}'s copy is not marked for this accept: nothing was written",
                    brought.number
                ),
                409,
            ));
        }
        let task = store.task_row(brought.project, brought.number)?;
        if task.copy_id != Some(row.id) {
            return Err(LedgerError::refused_with(
                "not-marked",
                format!("T-{}'s work is not in copy {}", brought.number, row.id),
                409,
            ));
        }
        clear(store, row.id)?;
        let at = store.at();
        store.db.execute(
            "UPDATE task SET brought_head = ?, brought_into = ?, brought_at = ? WHERE id = ?",
            params![brought.head, brought.into, at, task.id],
        )?;
        store.log(
            brought.project,
            "task.brought",
            json!({ "task": brought.number, "head": brought.head, "into": brought.into }),
        )?;
        accept_brought_task(
            store,
            brought.project,
            brought.number,
            &brought.by,
            brought.checked.as_deref(),
        )
    })
}

fn clear(store: &mut Store, copy: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL
          WHERE id = ? AND busy = 'accept'",
        [copy],
    )?;
    Ok(())
}

/// Ends an accept that brought nothing in: the mark cleared, and what it held back released.
pub(crate) fn end_accept(store: &mut Store, copy_id: i64) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = copy(store, copy_id)?;
        clear(store, copy_id)?;
        crate::tasks::release_ready(store, row.project_id)
    })
}

/// The accepts and landings a stop left marked: read only, at the start.
pub(crate) fn stopped(store: &Store) -> Result<Vec<CopyRow>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT * FROM copy WHERE busy IN ('accept', 'land') ORDER BY id")?
        .query_map([], super::read)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Enumerate first so a malformed copy cannot prevent another copy's recovery.
pub(crate) fn stopped_ids(store: &Store) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT id FROM copy WHERE busy IN ('accept', 'land') ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Tells the person and the task's decider, once, that a stop came in the middle of the accept
/// that marked `copy_id`, with what the start saw, and clears the mark: one write (D1a
/// decision 30). Nothing is repaired; the task is as it was.
pub(crate) fn tell_stopped(
    store: &mut Store,
    copy_id: i64,
    seen: &Seen,
) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = copy(store, copy_id)?;
        if row.busy.as_deref() == Some("land") {
            return super::land::tell_stopped_landing(store, &row, &seen.copy, &seen.target);
        }
        let Some(number) = row.busy_task.filter(|_| row.busy.as_deref() == Some("accept")) else {
            return Ok(());
        };
        let project = row.project_id;
        let task = store.task_row(project, number)?;
        let target = match row.into_copy_id {
            Some(into) => format!("T-{}'s branch", copy(store, into)?.task_number),
            None => "the project's branch".to_owned(),
        };
        let state = task.state.clone();
        let body = format!(
            "ConsensFlow stopped while it was bringing T-{number}'s work into {target}. What the start saw, and git may still have been running then: in T-{number}'s copy, {}; in {target}'s folder, {}. Nothing was repaired. T-{number} is as it was ({state}): accept it again, and where its work is in {target} already, the accept is written with no second merge.",
            seen.copy, seen.target
        );
        let decider = decider_of(store, &task)?;
        let mut told = vec!["human".to_owned()];
        if decider.seat() != cf_proto::seat::Seat::Human {
            told.push(decider.handle);
        }
        for to in &told {
            send(
                store,
                project,
                &Sent {
                    to,
                    task: Some(number),
                    kind: "note",
                    body: &body,
                    ..Sent::default()
                },
            )?;
        }
        clear(store, copy_id)?;
        store.log(
            project,
            "copy.stopped",
            json!({ "copy": copy_id, "task": number, "told": told }),
        )?;
        crate::tasks::release_ready(store, project)
    })
}
