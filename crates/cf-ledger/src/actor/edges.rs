//! What waits for what, between owners (design `leads`, section 4). An edge is a waiter's: it
//! orders the task that waits. So every edge a write adds or takes away must be on a waiter the
//! actor decides, and `--needs` may name anyone's task (the waiter is one's own). `--after` takes
//! the followed task's window and its context: the followed task must be one's own to decide.
//! The person and ConsensFlow pass, as [`super::require_decider`] lets them.

use super::{author_of, decider_of, Actor};
use crate::model::LedgerError;
use crate::store::Store;
use crate::views::TaskRow;

/// A task's edges, by task number: what it needs, and what waits for it.
pub(crate) struct Edges<'a> {
    pub(crate) needs: &'a [i64],
    pub(crate) waiters: &'a [i64],
}

/// Every waiter whose edge an edit adds or takes away is the actor's to decide: the task itself
/// where what it needs changes, and each task that starts or stops waiting for it. The whole
/// difference is checked, the edges taken away as the edges added, before anything is unlinked.
/// A number that names no task is left to the write, which refuses it in its own words.
pub(crate) fn require_edges(
    store: &Store,
    task: &TaskRow,
    was: &Edges<'_>,
    now: &Edges<'_>,
    by: Actor<'_>,
) -> Result<(), LedgerError> {
    if changed(was.needs, now.needs).next().is_some() {
        require_waiter(store, task, by)?;
    }
    let mut waiters: Vec<i64> = changed(was.waiters, now.waiters).collect();
    waiters.sort_unstable();
    waiters.dedup();
    for number in waiters {
        if let Some(waiter) = task_of(store, task.project_id, number)? {
            require_waiter(store, &waiter, by)?;
        }
    }
    Ok(())
}

/// `waiter` may be put behind another task, or taken from behind one, by the actor.
pub(crate) fn require_waiter(
    store: &Store,
    waiter: &TaskRow,
    by: Actor<'_>,
) -> Result<(), LedgerError> {
    require(store, waiter, by, |author, decider| {
        format!(
            "T-{} was added by @{author}: only @{decider} changes what it waits for",
            waiter.number
        )
    })
}

/// A follow-up for the window of `followed` (`--after`) is the followed task's decider's to add.
pub(crate) fn require_follower(
    store: &Store,
    followed: &TaskRow,
    by: Actor<'_>,
) -> Result<(), LedgerError> {
    require(store, followed, by, |author, decider| {
        format!(
            "T-{} was added by @{author}: a follow-up for its window is @{decider}'s to add",
            followed.number
        )
    })
}

/// A window must be in the project and `task`'s decider; refused `not-yours-to-decide` in the
/// words `says` makes of the task's author and decider.
fn require(
    store: &Store,
    task: &TaskRow,
    by: Actor<'_>,
    says: impl FnOnce(&str, &str) -> String,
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
        says(&author.handle, &decider.handle),
        403,
    ))
}

/// The numbers in one list and not the other, either way.
fn changed<'a>(was: &'a [i64], now: &'a [i64]) -> impl Iterator<Item = i64> + 'a {
    let gone = was.iter().filter(|number| !now.contains(number));
    let added = now.iter().filter(|number| !was.contains(number));
    gone.chain(added).copied()
}

/// The task `number` names, or none.
fn task_of(store: &Store, project: i64, number: i64) -> Result<Option<TaskRow>, LedgerError> {
    let there = store
        .db
        .prepare_cached("SELECT 1 FROM task WHERE project_id = ? AND number = ?")?
        .exists([project, number])?;
    there.then(|| store.task_row(project, number)).transpose()
}
