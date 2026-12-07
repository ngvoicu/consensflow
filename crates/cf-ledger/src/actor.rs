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

mod edges;
pub(crate) use edges::{require_edges, require_follower, require_waiter};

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

/// The project's chief now: the newest one that is still in it; none in a project its leads
/// coordinate (leads step 23a). A project that does not exist is refused, as every read of one.
pub(crate) fn chief_of(store: &Store, project: i64) -> Result<Option<ParticipantRow>, LedgerError> {
    store.project_row(project)?;
    let mut chiefs = store
        .db
        .prepare("SELECT p.id FROM participant p WHERE p.project_id = ? AND p.left_at IS NULL ORDER BY p.id DESC")?
        .query_map([project], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|id| store.participant_row(id))
        .collect::<Result<Vec<_>, _>>()?;
    chiefs.retain(|row| row.seat().is_chief());
    Ok(chiefs.into_iter().next())
}

/// The project's human: the person, at the page.
fn human_of(store: &Store, project: i64) -> Result<ParticipantRow, LedgerError> {
    let id: i64 = store.db.query_row(
        "SELECT id FROM participant WHERE project_id = ? AND role = 'human' ORDER BY id LIMIT 1",
        [project],
        |row| row.get(0),
    )?;
    store.participant_row(id)
}

/// Who hears what goes to "the chief" (design section 2's table): the chief, and the human in a
/// project with no chief.
pub(crate) fn chief_or_human(store: &Store, project: i64) -> Result<ParticipantRow, LedgerError> {
    match chief_of(store, project)? {
        Some(chief) => Ok(chief),
        None => human_of(store, project),
    }
}

/// The refusal of what only a chief has (a wake-up, a meeting, the specs, a switch) in a
/// project with none, in words that name what needs it.
pub(crate) fn no_chief(words: impl Into<String>) -> LedgerError {
    LedgerError::refused_with("no-chief", words, 409)
}

/// Refuses `no-chief` where `project` has no chief: before anything is written.
pub(crate) fn require_chief(store: &Store, project: i64, words: &str) -> Result<(), LedgerError> {
    match chief_of(store, project)? {
        Some(_) => Ok(()),
        None => Err(no_chief(words)),
    }
}

/// Who words for `who` reach now: `who` while it is in the project; a coordinator that left,
/// whoever inherited from it ([`heir_of`]); anyone else that left is refused as it always was.
pub(crate) fn addressee(
    store: &Store,
    who: &ParticipantRow,
) -> Result<ParticipantRow, LedgerError> {
    if who.left_at.is_some() && !who.seat().coordinates() {
        crate::model::require_active(who)?;
    }
    heir_of(store, who)
}

/// `who` while it is in the project, whatever its seat; once a coordinator has left, whoever its
/// removal handed what comes late to (its `rest` row), followed to the first coordinator still
/// in the project. A coordinator that left with no handover row at all (a departure written
/// before step 10) is answered for by the chief, or the person where there is none; one with
/// rows and none of them its rest is an internal error, never that fallback. The row is read
/// again by its id, so a removal that landed after the caller read it is seen. A participant
/// that is no coordinator and has left has no heir: it is returned as it is now, and its caller
/// does what it does today for a departed member.
pub(crate) fn heir_of(store: &Store, who: &ParticipantRow) -> Result<ParticipantRow, LedgerError> {
    let now = store.participant_row(who.id)?;
    if now.left_at.is_none() || !now.seat().coordinates() {
        return Ok(now);
    }
    match crate::handover::rest_heir(store, &now)? {
        Some(heir) => store.participant_row(heir),
        None => chief_or_human(store, now.project_id),
    }
}

/// Who decides a task: its requester where that is a coordinator still in the project;
/// otherwise the chief; with no chief, the human. *Why:* the human gives tasks from the page
/// and never decides them on the board, so the chief decides those; a lead that left has
/// nobody else; and a project its leads coordinate leaves the human's own to the human, who
/// decides from the page.
pub(crate) fn decider_of(store: &Store, task: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    let requester = store.participant_row(task.requester_id)?;
    if requester.seat().coordinates() && requester.left_at.is_none() {
        Ok(requester)
    } else {
        chief_or_human(store, task.project_id)
    }
}

/// [`decider_of`] as SQL, the decider's id, for a query that reads task `t` and asks who
/// decides it row by row (a closed question's wait, `waiting_questions.rs`): never NULL, as the
/// project's human is the last resort.
macro_rules! decider_sql {
    () => {
        concat!(
            "COALESCE((SELECT d.id FROM participant d WHERE d.id=t.requester_id
                 AND d.left_at IS NULL AND d.role IN ",
            cf_proto::coordinator_roles_sql!(),
            "), (SELECT d.id FROM participant d WHERE d.project_id=t.project_id
                 AND d.left_at IS NULL AND d.role IN ",
            cf_proto::chief_roles_sql!(),
            " ORDER BY d.id DESC LIMIT 1), (SELECT d.id FROM participant d
                 WHERE d.project_id=t.project_id AND d.role='human' ORDER BY d.id LIMIT 1))"
        )
    };
}
pub(crate) use decider_sql;

/// The handle a question bound to `task` is put to: the task's decider, or the chief for a
/// question bound to none, the human where the project has no chief.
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
        None => Ok(chief_or_human(store, project_id)?.handle),
    }
}

/// Who wrote a task's brief: `added_by` where the requester changed, else the requester.
pub(crate) fn author_of(store: &Store, task: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    store.participant_row(task.added_by_id.unwrap_or(task.requester_id))
}

/// Whether a held brief (waiting for approval, or for the Resume) is shown to `by`: the person
/// and ConsensFlow see it; a window sees it where it wrote it, and the chief also where no lead
/// did (the human's, a chief's of old), but a chief that left: a chief added after it is
/// another agent. *Why:* the gate's promise is that one agent's words reach no other agent
/// before the person lets them go; a coordinator that inherits a removed one's task sees its
/// number and state, and its words once approved.
pub(crate) fn sees_brief(
    store: &Store,
    task: &TaskRow,
    by: Actor<'_>,
) -> Result<bool, LedgerError> {
    let Actor::Window(window) = by else {
        return Ok(true);
    };
    let author = author_of(store, task)?;
    let retired_chief = author.seat().is_chief() && author.left_at.is_some();
    Ok(author.id == window.id
        || (window.seat().is_chief() && author.seat() != Seat::Lead && !retired_chief))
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
    // What a feature its owner opened is for is changed by nobody but the person.
    if matches!(action, "cancel" | "edit")
        && task.assignee_id == Some(task.requester_id)
        && crate::features::is_feature(store, task.id)?
    {
        return Err(LedgerError::refused_with(
            "not-yours-to-decide",
            format!(
                "T-{} is @{}'s own feature: a change of what it is for is the person's",
                task.number, decider.handle
            ),
            403,
        ));
    }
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

/// A member's own move on a task (its urgent question's pause, its own `tell_queued`): the
/// member must be in the project and hold the task, its own window or its own session being
/// the task's assignee. *Why:* such a move is no decision on the task, and a member has no
/// other task to move.
pub(crate) fn require_holder(
    store: &Store,
    task: &TaskRow,
    member: &ParticipantRow,
) -> Result<(), LedgerError> {
    crate::model::require_active(member)?;
    if let Some(assignee) = task.assignee_id {
        if assignee == member.id || store.participant_row(assignee)?.member_id == Some(member.id) {
            return Ok(());
        }
    }
    Err(LedgerError::refused_with(
        "not-yours",
        format!("T-{} is not in @{}'s hands", task.number, member.handle),
        403,
    ))
}

/// Who may pause `task` (a pause, a pause with words, an urgent question): ConsensFlow (none)
/// and the person always; a member only the task it holds ([`require_holder`]); a coordinator
/// only a task it decides.
pub(crate) fn require_pauser(
    store: &Store,
    task: &TaskRow,
    author: Option<&ParticipantRow>,
) -> Result<(), LedgerError> {
    match author {
        None => Ok(()),
        Some(author) if author.seat().is_member() => require_holder(store, task, author),
        Some(author) => require_decider(store, task, Actor::of(author), "pause"),
    }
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
    if matches!(action, "accept" | "reopen") && crate::features::is_feature(store, task.id)? {
        return require_overseer(store, task, Actor::of(&row), action);
    }
    require_decider(store, task, Actor::of(&row), action)
}

/// A feature's result is decided by its overseer, not necessarily its requester.
pub(crate) fn require_overseer(
    store: &Store,
    feature: &TaskRow,
    by: Actor<'_>,
    action: &str,
) -> Result<(), LedgerError> {
    let Actor::Window(window) = by else {
        return Ok(());
    };
    let overseer = crate::features::overseer_of(store, feature)?;
    if window.left_at.is_none() && window.id == overseer.id {
        return Ok(());
    }
    let owner = store.participant_of(feature.assignee_id)?;
    let who = if overseer.seat() == Seat::Human {
        "the person".to_owned()
    } else {
        format!("@{}", overseer.handle)
    };
    Err(LedgerError::refused_with(
        "not-yours-to-decide",
        format!(
            "T-{} is @{}'s feature: only {who} may {action} it",
            feature.number, owner.handle
        ),
        403,
    ))
}

#[cfg(test)]
mod tests;
