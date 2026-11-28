//! Who acts on a task, and who may (design `leads`, contracts section 2).
//!
//! Three kinds of caller are kept apart. **The person** at the page and **ConsensFlow**
//! itself act through their own entries and are never refused by the checks of a window: a
//! check made on every caller would refuse the person's own cancel, pause and finish, the
//! gate's decline and the engine's own moves. **A window** on the board is checked for being
//! the task's decider (or, for `cf task done`, its assignee), in the route and again in the
//! write, where a removal or a transfer that landed while the request was on its way is seen.
//!
//! A ledger entry takes the participant's handle as it always did (`by`): the person's is the
//! human's own, a window's is its own, and none is ConsensFlow's. [`Actor::of`] reads which it
//! is from the row the handle names, so no caller can say it is the person by any word but the
//! person's own handle.

use cf_proto::seat::Seat;

use crate::model::LedgerError;
use crate::store::Store;
use crate::views::{ParticipantRow, TaskRow};

/// Who acts: the person at the page, ConsensFlow itself, or a window on the board.
#[derive(Clone, Copy)]
pub(crate) enum Actor<'a> {
    Person,
    ConsensFlow,
    Window(&'a ParticipantRow),
}

impl<'a> Actor<'a> {
    /// The actor a participant's row is: the human is the person, every other seat is a window.
    pub(crate) fn of(row: &'a ParticipantRow) -> Self {
        if row.seat() == Seat::Human {
            Actor::Person
        } else {
            Actor::Window(row)
        }
    }
}

/// The project's chief now: the newest one that is still in it.
fn chief_of(store: &Store, project: i64) -> Result<ParticipantRow, LedgerError> {
    let mut chiefs = store
        .db
        .prepare("SELECT p.id FROM participant p WHERE p.project_id = ? AND p.left_at IS NULL ORDER BY p.id DESC")?
        .query_map([project], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|id| store.participant_row(id))
        .collect::<Result<Vec<_>, _>>()?;
    chiefs.retain(|row| row.seat().is_chief());
    chiefs.into_iter().next().ok_or_else(|| {
        LedgerError::refused_with("chief-gone", "this project has no chief to decide it", 409)
    })
}

/// `who` while it is in the project; the chief once a coordinator has left. Whoever is no
/// coordinator (the person, a member) is answered for by the chief.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the heir's deliveries (leads step 10) are built on it")
)]
pub(crate) fn heir_of(store: &Store, who: &ParticipantRow) -> Result<ParticipantRow, LedgerError> {
    if who.seat().coordinates() && who.left_at.is_none() {
        store.participant_row(who.id)
    } else {
        chief_of(store, who.project_id)
    }
}

/// Who decides a task: its requester where that is a coordinator still in the project;
/// otherwise the chief. *Why:* the human gives tasks from the page and never decides them on
/// the board, so the chief decides those; and a lead that left has nobody else.
pub(crate) fn decider_of(store: &Store, task: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    let requester = store.participant_row(task.requester_id)?;
    if requester.seat().coordinates() && requester.left_at.is_none() {
        Ok(requester)
    } else {
        chief_of(store, task.project_id)
    }
}

/// The handle a question bound to `task` is put to: the task's decider, or the chief for a
/// question bound to none.
pub(crate) fn question_recipient(
    store: &Store,
    project_id: i64,
    task: Option<i64>,
) -> Result<String, LedgerError> {
    match task {
        Some(task) => {
            let number: i64 =
                store
                    .db
                    .query_row("SELECT number FROM task WHERE id = ?", [task], |row| {
                        row.get(0)
                    })?;
            let row = store.task_row(project_id, number)?;
            Ok(decider_of(store, &row)?.handle)
        }
        None => Ok(chief_of(store, project_id)?.handle),
    }
}

/// Who wrote a task's brief: `added_by` where the requester changed, else the requester.
pub(crate) fn author_of(store: &Store, task: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    store.participant_row(task.added_by_id.unwrap_or(task.requester_id))
}

/// Passes the person and ConsensFlow; a window must be in the project and the task's decider.
/// `action` is the verb as asked (`accept`, `cancel`, `pause`…): it is in the refusal's words.
pub(crate) fn require_decider(
    store: &Store,
    task: &TaskRow,
    by: Actor<'_>,
    action: &str,
) -> Result<(), LedgerError> {
    let Actor::Window(window) = by else {
        return Ok(());
    };
    let decider = decider_of(store, task)?;
    if window.left_at.is_none() && window.id == decider.id {
        return Ok(());
    }
    let author = author_of(store, task)?;
    Err(LedgerError::refused_with(
        "not-yours-to-decide",
        format!(
            "T-{} was added by @{}: only @{} may {action} it",
            task.number, author.handle, decider.handle
        ),
        403,
    ))
}

/// Passes the person and ConsensFlow; a window must be in the project and the task's assignee
/// (`cf task done`).
pub(crate) fn require_assignee(
    store: &Store,
    task: &TaskRow,
    by: Actor<'_>,
) -> Result<(), LedgerError> {
    let Actor::Window(window) = by else {
        return Ok(());
    };
    if window.left_at.is_none() && task.assignee_id == Some(window.id) {
        return Ok(());
    }
    if window.left_at.is_some() && window.seat() == Seat::Lead {
        return Err(LedgerError::refused_with(
            "lead-removed",
            format!("@{} was removed", window.handle),
            409,
        ));
    }
    let assignee = match task.assignee_id {
        Some(id) => store.participant_row(id)?.handle,
        None => "null".to_owned(),
    };
    Err(LedgerError::refused_with(
        "not-yours",
        format!("T-{} is assigned to @{assignee}", task.number),
        403,
    ))
}

/// The handle `by` names, as the actor it is, and the check of a decider on it: what an entry
/// that takes a handle asks inside its write.
pub(crate) fn require_decider_by(
    store: &Store,
    project: i64,
    task: &TaskRow,
    by: &str,
    action: &str,
) -> Result<(), LedgerError> {
    let row = store.participant_by_handle(project, by)?;
    require_decider(store, task, Actor::of(&row), action)
}
