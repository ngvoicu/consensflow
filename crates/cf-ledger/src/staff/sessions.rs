//! A member's sessions, each a named window from its first task until the
//! human deletes it, and after that for a follow-up, and what makes one
//! busy: the task it has in hand, or the follow-up that waits for it.

use cf_proto::ledger::ProjectView;
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::conversations::current_conversation;
use crate::model::{sql_list, LedgerError, HELD_TASK_STATES};
use crate::projects::known_project;
use crate::roles;
use crate::store::Store;
use crate::views::ParticipantRow;

/// A member's new session: its own participant, named after the member,
/// with the member's harness, model, effort and model's name, designer flag and tier
/// (and the ready-made agent's name an old member keeps), and the role
/// its task needs. It starts from nothing and ends with its work. `copy` is the copy
/// its window works in (none: the project's folder), written here and never changed.
pub(crate) fn start_session(
    store: &mut Store,
    project_id: i64,
    member: &ParticipantRow,
    role: &str,
    copy: Option<i64>,
) -> Result<ParticipantRow, LedgerError> {
    let free = |store: &Store, handle: &str| -> Result<bool, LedgerError> {
        Ok(store
            .db
            .query_row(
                "SELECT 1 FROM participant WHERE project_id = ? AND handle = ?",
                params![project_id, handle],
                |_| Ok(()),
            )
            .optional()?
            .is_none())
    };
    let mut name = store.name();
    for _ in 1..16 {
        if free(store, &format!("{}-{name}", member.handle))? {
            break;
        }
        name = store.name();
    }
    // A name is never used twice (an ended session keeps its row), so a
    // member about a thousand sessions in draws only taken ones: the last
    // name drawn then takes the first number free.
    let mut handle = format!("{}-{name}", member.handle);
    let mut number = 2;
    while !free(store, &handle)? {
        handle = format!("{}-{name}-{number}", member.handle);
        number += 1;
    }
    let at = store.at();
    store.db.execute(
        "INSERT INTO participant (project_id, handle, role, roles, agent, harness, model, effort, model_name, designer, tier, member_id, copy_id, created_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            project_id,
            handle,
            role,
            member.roles,
            member.agent,
            member.harness,
            member.model,
            member.effort,
            member.model_name,
            member.designer,
            member.tier,
            member.id,
            copy,
            at,
        ],
    )?;
    let id = store.db.last_insert_rowid();
    store.log(
        project_id,
        "session.started",
        json!({ "handle": handle, "member": member.handle, "role": role }),
    )?;
    store.participant_row(id)
}

/// Whether a session can take a follow-up: it is on the board, or it left and
/// may come back, its member being on the staff and its conversation, if it
/// had one, still there to resume. A member that left took the conversations
/// of the sessions it had on the board with it: none of those comes back with
/// its memory gone.
pub(crate) fn can_continue(store: &Store, session: &ParticipantRow) -> Result<bool, LedgerError> {
    if session.left_at.is_none() {
        return Ok(true);
    }
    let member_here = match session.member_id {
        Some(member) => store.participant_row(member)?.left_at.is_none(),
        None => false,
    };
    let had_one = store
        .db
        .query_row(
            "SELECT 1 FROM conversation WHERE participant_id = ?",
            [session.id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let lost = had_one && current_conversation(store, session.id)?.is_none();
    Ok(member_here && !lost)
}

/// A session that left the board comes back for its follow-up, its lane with
/// it, at its member's tier (a closed window kept the tier it worked at; an open
/// one is at its slot's): the row as it is now.
pub(crate) fn bring_back(
    store: &mut Store,
    session: ParticipantRow,
) -> Result<ParticipantRow, LedgerError> {
    if session.left_at.is_none() {
        return Ok(session);
    }
    store.db.execute(
        "UPDATE participant SET left_at = NULL,
                tier = COALESCE((SELECT m.tier FROM participant m
                                  WHERE m.id = participant.member_id), tier)
          WHERE id = ?",
        [session.id],
    )?;
    store.log(
        session.project_id,
        "session.returned",
        json!({ "handle": session.handle, "member": session.member_handle }),
    )?;
    store.participant_row(session.id)
}

/// The session that did T-`after`, and the tasks a follow-up for it waits for.
pub(crate) struct FollowUp {
    pub session: ParticipantRow,
    /// The tasks the follow-up waits to be accepted, as it would for any task it
    /// needs, and goes into the window then: T-`after` while it is not accepted and
    /// may still be the window's (it is at work, will be, is paused, or its result is
    /// in and waits for the chief), and every task of the session whose result is in
    /// and is not decided, whichever task the follow-up names. In the order of their
    /// numbers; none when the window may take it now.
    pub behind: Vec<i64>,
}

/// The session that did T-`after`, on the board (brought back if the human had
/// deleted it) for a follow-up. A window takes nothing new while a task of it waits
/// for the chief's decision, so that the chief can send that task back to it: a
/// follow-up waits behind T-`after` when that is at work or its result is in, and
/// behind every task of the session whose result is in and not decided, whichever
/// task it names (`FollowUp::behind`; T-1118: a follow-up of a done task went into the
/// window before the chief had decided the task, and so did one of an older task).
/// It asks nothing of the session then; the window takes it when they are accepted.
/// A follow-up that waits for none goes to the session now, and is refused while the
/// session has another task in hand (`require_free`).
pub(crate) fn follow_up_session(
    store: &mut Store,
    project_id: i64,
    after: i64,
) -> Result<FollowUp, LedgerError> {
    let previous = store.task_row(project_id, after)?;
    if previous.assignee_id.is_none() {
        return Err(LedgerError::refused_with(
            "no-window-yet",
            format!(
                "T-{after} has no window yet: nobody has taken it. Add the next step for a tier with --needs T-{after}, and it waits until T-{after} is accepted"
            ),
            409,
        ));
    }
    let assignee = previous
        .assignee_id
        .map(|id| store.participant_row(id))
        .transpose()?;
    // A task given to a member by name runs in its lane, which is no window to
    // continue; its follow-up waits for it as a task for a tier.
    if let Some(lane) = assignee
        .as_ref()
        .filter(|lane| lane.member_id.is_none() && lane.left_at.is_none())
        .filter(|lane| roles::is_role(lane.role.as_str()))
    {
        return Err(LedgerError::refused_with(
            "no-window-yet",
            format!(
                "T-{after} was given to @{} by name, which has no window of its own to continue. Add the next step for a tier with --needs T-{after}, and it waits until T-{after} is accepted",
                lane.handle
            ),
            409,
        ));
    }
    let found = assignee.filter(|session| session.member_id.is_some());
    let session = match found {
        Some(session) if can_continue(store, &session)? => session,
        _ => {
            return Err(LedgerError::refused_with(
                "session-ended",
                format!(
                    "the session that did T-{after} has ended: open the task for its tier instead"
                ),
                409,
            ))
        }
    };
    // A session the human ended is not on a task's work: a task of its that is
    // paused waits for its resumption, not for a follow-up.
    let at_work = session.left_at.is_none()
        && (HELD_TASK_STATES.contains(&previous.state.as_str())
            || matches!(previous.state.as_str(), "open" | "paused"));
    // The follow-up waits for T-`after` while it is at work, as for any task it needs.
    let mut behind = Vec::new();
    if at_work {
        behind.push(after);
    }
    // And for every task of the window whose result is in and not accepted, T-`after`
    // among them: the chief may send it back to the window, which takes nothing new
    // meanwhile. The follow-ups of a window go in the order they were given.
    for number in undecided_results(store, session.id)? {
        if !behind.contains(&number) {
            behind.push(number);
        }
    }
    behind.sort_unstable();
    if behind.is_empty() {
        require_free(store, &session, Giving::Task)?;
    }
    Ok(FollowUp {
        session: bring_back(store, session)?,
        behind,
    })
}

/// The numbers of the tasks of a session whose result is in and not decided,
/// oldest first.
pub(crate) fn undecided_results(store: &Store, session_id: i64) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT number FROM task WHERE assignee_id = ? AND state = 'done' AND deleted_at IS NULL
         ORDER BY number",
        )?
        .query_map([session_id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// How a task comes to a session, which is what a refusal can tell it to do
/// instead of waiting.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Giving {
    /// A follow-up, or a task named for the session: it can be opened for a
    /// tier instead.
    Task,
    /// Task `number`, finished, sent back to the session that did it: it is
    /// that task, and cannot be opened for a tier; what it still needs can be
    /// given as a new one.
    SentBack(i64),
    /// Task `number`, paused, resumed into its session's window: it counts as in
    /// hand while paused, and only another task its window is at work on (queued,
    /// working or waiting) makes the session busy. A follow-up paused while it
    /// waited on the board for its needs is one: the session may have taken
    /// another task since. Another task of the session that is paused too does
    /// not: the session goes on with one, and the other is resumed once that one
    /// has its result (a ledger written before one task per session left some
    /// holding several, and the Resume tells the chief to resume them one at a
    /// time; Astra's review of 2026-10-17).
    Resumed(i64),
}

/// A member session takes one task at a time, and this is the one rule that
/// every door giving a session a task holds it to: a follow-up (`--after`, but
/// for one of the task the window is still on: that waits behind it,
/// `follow_up_session`), a task sent back to it (a reopen) and a task named for
/// it are refused
/// `session-busy` while it has a task in hand ([`has_task_in_hand`]), and so is
/// a paused task resumed into its window while the window is at work on another,
/// so that it is never at work on one task while the board speaks of another.
/// The refusal names the task that holds the window and its state, says how to
/// free the window (wait for the result of one at work; resume a paused one and
/// wait for its result; or cancel it), and what the door can do instead
/// (`giving`). A task that waits
/// on the board for what it needs does not make its session busy: the release
/// (`release_ready`) gives the session's window those one at a time, each once
/// the window is free, so a door that gives the session another task meanwhile
/// leaves the board and the window speaking of one (the owner's report of
/// 2026-10-14, a follow-up refused while another waited for the same idle
/// window). The chief, the human and a member's own lane are no sessions, and
/// are held to nothing. A paused task held the window under the words "is still
/// on its work: wait for its result", though it waits for the chief's resume (the
/// report of 2026-11-02, T-1122).
pub(crate) fn require_free(
    store: &Store,
    taker: &ParticipantRow,
    giving: Giving,
) -> Result<(), LedgerError> {
    if taker.member_id.is_none() {
        return Ok(());
    }
    let Some((held, state)) = holder(store, taker.id, giving)? else {
        return Ok(());
    };
    let free_it = if state == "paused" {
        format!("resume T-{held} and wait for its result, or cancel T-{held}")
    } else {
        format!("wait for its result, or cancel T-{held}")
    };
    let door = match giving {
        Giving::Task => "giving it another task; or open the task for its tier".to_owned(),
        Giving::SentBack(number) => {
            format!("sending T-{number} back; or open a new task for its tier")
        }
        Giving::Resumed(number) => format!("resuming T-{number}"),
    };
    Err(LedgerError::refused_with(
        "session-busy",
        format!(
            "@{}'s window holds T-{held}, {state}: {free_it}, before {door}",
            taker.handle
        ),
        409,
    ))
}

/// The task that keeps `giving` out of a participant's window, and its state:
/// any it has in hand that is not the one given, but for a task resumed, which
/// is its own already, and which only a task at work keeps out of its window.
/// Of several (a ledger written before one task per session left some), the one
/// at work first, which has to end before a paused one can be resumed, and the
/// oldest of those.
fn holder(
    store: &Store,
    participant_id: i64,
    giving: Giving,
) -> Result<Option<(i64, String)>, LedgerError> {
    let (own, states) = match giving {
        Giving::Resumed(number) => (number, HELD_TASK_STATES.to_vec()),
        Giving::Task | Giving::SentBack(_) => (0, [&HELD_TASK_STATES[..], &["paused"]].concat()),
    };
    Ok(store
        .db
        .query_row(
            &format!(
                "SELECT number, state FROM task WHERE assignee_id = ? AND number != ?
                   AND state IN ({}) ORDER BY state = 'paused', id LIMIT 1",
                sql_list(&states)
            ),
            params![participant_id, own],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Whether a participant's window has a task in hand: queued, working or
/// waiting, or paused, whose window stays for the resumption. A follow-up that
/// waits on the board for what it needs is not: nothing of it has reached the
/// window, which closes when it has no task in hand, and the follow-up goes,
/// once its needs are accepted, to a session with none in hand; of several
/// waiting for one session, one at a time (`release_ready`).
pub(crate) fn has_task_in_hand(store: &Store, participant_id: i64) -> Result<bool, LedgerError> {
    has_task_in(
        store,
        participant_id,
        &[&HELD_TASK_STATES[..], &["paused"]].concat(),
    )
}

/// The numbers of the tasks that wait on the board for a participant, oldest
/// first: given it, and open until what they need is accepted.
fn waiting_for(store: &Store, participant_id: i64) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT number FROM task WHERE assignee_id = ? AND state = 'open' ORDER BY id")?
        .query_map([participant_id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Whether a participant is assigned a task in one of `states`.
fn has_task_in(store: &Store, participant_id: i64, states: &[&str]) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .query_row(
            &format!(
                "SELECT 1 FROM task WHERE assignee_id = ? AND state IN ({})",
                sql_list(states)
            ),
            [participant_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// A session leaves the board and its lane folds into its member's. Its
/// conversation closes with it, unless it is kept for a return
/// (`keep_conversation`).
pub(super) fn close_session(
    store: &mut Store,
    session: &ParticipantRow,
    reason: &str,
    keep_conversation: bool,
) -> Result<(), LedgerError> {
    crate::holding::close_previous_for_window(store, session.id, None, None)?;
    if let Some(holding) = crate::holding::of(store, session.id)? {
        if holding.active {
            crate::holding::close(
                store,
                session.id,
                Some(holding.task_id),
                Some(&format!(
                    "T-{} remains on the board; its window ended.",
                    holding.task_number
                )),
            )?;
        }
    }
    crate::holding::close(store, session.id, None, None)?;
    let at = store.at();
    store.db.execute(
        "UPDATE participant SET left_at = ? WHERE id = ?",
        params![at, session.id],
    )?;
    if !keep_conversation {
        store.db.execute(
            "UPDATE conversation SET ended_at = ? WHERE participant_id = ? AND ended_at IS NULL",
            params![at, session.id],
        )?;
    }
    store.log(
        session.project_id,
        "session.ended",
        json!({ "handle": session.handle, "member": session.member_handle, "reason": reason }),
    )
}

/// Retire sessions whose deleted cards leave no live work or window, keeping their conversations.
/// The caller must protect every open window and every window operation in flight.
pub(crate) fn retire_idle_sessions(
    store: &mut Store,
    protected: &[i64],
) -> Result<usize, LedgerError> {
    Ok(retire_idle_sessions_matching(store, protected, None)?.len())
}

/// The same atomic operation, returning the ids the engine must forget.
pub(crate) fn retire_idle_sessions_with_ids(
    store: &mut Store,
    protected: &[i64],
) -> Result<Vec<i64>, LedgerError> {
    retire_idle_sessions_matching(store, protected, None)
}

/// The same check for one window after its exit has completely settled.
pub(crate) fn retire_idle_session(store: &mut Store, id: i64) -> Result<bool, LedgerError> {
    Ok(!retire_idle_sessions_matching(store, &[], Some(id))?.is_empty())
}

fn retire_idle_sessions_matching(
    store: &mut Store,
    protected: &[i64],
    only: Option<i64>,
) -> Result<Vec<i64>, LedgerError> {
    store.write(|store| {
        let ids = store.db.prepare(
            "SELECT p.id FROM participant p
             WHERE p.member_id IS NOT NULL AND p.left_at IS NULL AND (?1 IS NULL OR p.id = ?1)
               AND EXISTS (SELECT 1 FROM task t WHERE t.assignee_id = p.id AND t.deleted_at IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM task t WHERE t.assignee_id = p.id AND t.deleted_at IS NULL)
               AND NOT EXISTS (SELECT 1 FROM task t WHERE t.assignee_id = p.id
                   AND t.state IN ('open','queued','working','waiting','paused','done'))
               AND NOT EXISTS (SELECT 1 FROM message m WHERE m.recipient_id = p.id
                   AND m.state IN ('queued','delivering','gated'))
               AND NOT EXISTS (SELECT 1 FROM question_holding h WHERE h.participant_id = p.id AND h.closed = 0)
               AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.id = p.copy_id AND c.busy IS NOT NULL)"
        )?.query_map([only], |row| row.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let protected: std::collections::HashSet<_> = protected.iter().copied().collect();
        let mut retired = Vec::new();
        for id in ids.into_iter().filter(|id| !protected.contains(id)) {
            let session = store.participant_row(id)?;
            close_session(store, &session, "finished and idle", true)?;
            retired.push(id);
        }
        Ok(retired)
    })
}

/// A session is the human's to delete: it leaves the board, its lane folding
/// into its member's, and its conversation is kept, so a follow-up (`--after`,
/// a reopen) brings it back while its member is on the staff. One still
/// holding work (queued, working or waiting) is refused; paused work goes
/// back on the board when resumed. So is one that tasks wait for on the board
/// (follow-ups given it, waiting for their needs): their release would queue
/// them for a session no window opens for again.
pub(crate) fn end_session(
    store: &mut Store,
    project_id: i64,
    handle: &str,
    by: &str,
) -> Result<ProjectView, LedgerError> {
    store.write(|store| {
        store.participant_by_handle(project_id, by)?;
        let session = store.participant_by_handle(project_id, handle)?;
        if session.member_id.is_none() {
            return Err(LedgerError::refused_with(
                "not-a-session",
                format!("@{handle} is not a session"),
                409,
            ));
        }
        if has_task_in(store, session.id, &HELD_TASK_STATES)? {
            return Err(LedgerError::refused_with(
                "session-busy",
                format!("@{handle} still holds work: accept, cancel or pause it first"),
                409,
            ));
        }
        let waiting = waiting_for(store, session.id)?;
        if !waiting.is_empty() {
            let numbers: Vec<String> = waiting.iter().map(|number| format!("T-{number}")).collect();
            return Err(LedgerError::refused_with(
                "session-busy",
                format!(
                    "@{handle} has work waiting for it on the board ({}): cancel it first",
                    numbers.join(", ")
                ),
                409,
            ));
        }
        close_session(store, &session, &format!("ended by @{by}"), true)?;
        known_project(store, project_id)
    })
}
