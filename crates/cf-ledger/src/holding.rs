//! The brief actually handed to a window, and the questions of that holding.
//! These rows are written only as new handovers and questions occur; opening a
//! ledger never reconstructs them from old messages or the event history.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use cf_proto::seat::Seat;

use crate::model::LedgerError;
use crate::queue::{queue, Queued};
use crate::store::Store;
use crate::views::ParticipantRow;
use crate::MessageView;

// A process lifetime is memory only: opening a ledger never rewrites rows.
// A new dispatcher gets a distinct suffix, including in restart fixtures.
fn process_run() -> &'static str {
    static RUN: OnceLock<String> = OnceLock::new();
    RUN.get_or_init(|| {
        format!(
            "{}-{:016x}-{:016x}",
            std::process::id(),
            RandomState::new().build_hasher().finish(),
            RandomState::new().build_hasher().finish()
        )
    })
}

pub(crate) fn initial_run() -> String {
    format!("{}-0", process_run())
}
pub(crate) fn new_run() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{}-{}", process_run(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// What a question request says of when and where it was asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuestionStamp {
    /// When its asking process began, in ms; none for a program that sends none.
    pub asked_at: Option<i64>,
    /// The last brief of a holding that was the window's before the asking token was
    /// made, which the token was not given: its process asks in no turn of it.
    pub idle_generation: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowHolding {
    pub task_id: i64,
    pub task_number: i64,
    pub first_brief: i64,
    pub last_brief: i64,
    pub active: bool,
    /// Its physical window ended, but the same task may resume on its own conversation.
    pub resumable: bool,
    /// When its first brief's hand-over began, in ms on the ledger's clock; none for a
    /// holding recorded before that was kept, which reaches back for ever.
    pub began_at: Option<i64>,
    /// When its task or window ended it, in ms; none while it is the window's.
    pub ended_at: Option<i64>,
}

pub(crate) fn of(store: &Store, window: i64) -> Result<Option<WindowHolding>, LedgerError> {
    type Row = (
        i64,
        i64,
        i64,
        i64,
        i64,
        String,
        bool,
        Option<i64>,
        Option<i64>,
    );
    let row: Option<Row> = store
        .db
        .query_row(
            "SELECT h.task_id, t.number, h.first_brief_id, h.last_brief_id, h.closed, h.run_id,
                (EXISTS(SELECT 1 FROM message b JOIN participant p ON p.id = h.participant_id
                  WHERE b.id = h.last_brief_id AND b.kind = 'task' AND b.task_id = t.id
                    AND b.project_id = t.project_id AND p.project_id = t.project_id
                    AND b.recipient_id = h.participant_id)
                 OR EXISTS(SELECT 1 FROM question_resume_anchor a WHERE -a.id = h.last_brief_id AND a.task_id = h.task_id AND a.participant_id = h.participant_id))
                AND (EXISTS(SELECT 1 FROM message b WHERE b.id = h.first_brief_id
                    AND b.kind = 'task' AND b.task_id = t.id AND b.project_id = t.project_id
                    AND b.recipient_id = h.participant_id)
                 OR EXISTS(SELECT 1 FROM question_resume_anchor a WHERE -a.id = h.first_brief_id AND a.task_id = h.task_id AND a.participant_id = h.participant_id))
                , h.began_at, h.ended_at
         FROM question_holding h JOIN task t ON t.id = h.task_id WHERE h.participant_id = ?",
            [window],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )
        .optional()?;
    let Some((
        task_id,
        task_number,
        first_brief,
        last_brief,
        closed,
        run,
        valid,
        began_at,
        ended_at,
    )) = row
    else {
        return Ok(None);
    };
    if !valid {
        return Err(LedgerError::refused_with(
            "question-conflict",
            "this window's brief and task records disagree, so the question cannot be placed",
            409,
        ));
    }
    Ok(Some(WindowHolding {
        task_id,
        task_number,
        first_brief,
        last_brief,
        active: closed == 0 && run == store.question_run,
        resumable: closed == 2,
        began_at,
        ended_at,
    }))
}

/// The one check for an asking window and an answer to it. `first_brief` is
/// the generation of a task holding; taskless questions belong to the window.
pub(crate) fn matches(
    store: &Store,
    window: i64,
    task: Option<i64>,
    first_brief: Option<i64>,
) -> Result<bool, LedgerError> {
    let live = store
        .db
        .prepare("SELECT 1 FROM participant WHERE id = ? AND left_at IS NULL")?
        .exists([window])?;
    if !live {
        return Ok(false);
    }
    let Some(task) = task else {
        return Ok(first_brief.is_none());
    };
    let Some(first_brief) = first_brief else {
        return Ok(false);
    };
    let holding = of(store, window)?;
    if !holding.is_some_and(|h| h.active && h.task_id == task && h.first_brief == first_brief) {
        return Ok(false);
    }
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM task WHERE id = ?1 AND assignee_id = ?2 AND deleted_at IS NULL
           AND state NOT IN ('accepted','cancelled','failed')",
        )?
        .exists(params![task, window])?)
}

/// Record the start of a handover. Same-task handovers continue the same holding.
pub(crate) fn hand_brief(store: &mut Store, message: i64) -> Result<(), LedgerError> {
    hand_brief_as(store, message, false)
}

/// [`hand_brief`] for a window whose process was launched with its brief: the
/// process may ask before the host acknowledges the open, so the holding it
/// makes began with the brief's admission, or reaches back for ever when the
/// brief has none.
pub(crate) fn hand_brief_launched(store: &mut Store, message: i64) -> Result<(), LedgerError> {
    hand_brief_as(store, message, true)
}

/// When a brief's hand-over began: its admission time (the first physical
/// hand-over; a later Enter moves `handed_at` only for a brief already admitted),
/// else now, or for a launched window nothing.
fn began_of(store: &mut Store, message: i64, launched: bool) -> Result<Option<i64>, LedgerError> {
    let admitted: Option<String> = store
        .db
        .query_row(
            "SELECT handed_at FROM message WHERE id = ?",
            [message],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(match admitted.as_deref().and_then(cf_base::time::parse) {
        Some(at) => Some(at),
        None if launched => None,
        None => Some(store.recent_ms()),
    })
}

fn hand_brief_as(store: &mut Store, message: i64, launched: bool) -> Result<(), LedgerError> {
    let brief: Option<(i64, i64)> = store
        .db
        .query_row(
            concat!(
                "SELECT m.recipient_id, m.task_id FROM message m
         JOIN task t ON t.id = m.task_id AND t.project_id = m.project_id
         JOIN participant p ON p.id = m.recipient_id AND p.project_id = m.project_id
         WHERE m.id = ? AND m.kind = 'task' AND t.assignee_id = m.recipient_id
           AND p.role NOT IN ",
                cf_proto::non_member_roles_sql!(),
                " AND p.left_at IS NULL AND t.deleted_at IS NULL
           AND t.state NOT IN ('accepted', 'cancelled', 'failed')"
            ),
            [message],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((window, task)) = brief else {
        return Ok(());
    };
    // Save the prior holding before admitting a new brief. A refusal can put
    // this exact state back without reading or reconstructing event history.
    store.db.execute(
        "INSERT INTO question_handover (brief_id, participant_id, run_id, previous_task_id,
             previous_first_brief_id, previous_last_brief_id, previous_closed, previous_run_id, previous_span)
         SELECT ?1, ?2, ?3, h.task_id, h.first_brief_id, h.last_brief_id, h.closed, h.run_id,
             json_object('began', h.began_at, 'ended', h.ended_at, 'priorTask', h.prior_task_id,
                 'priorBegan', h.prior_began_at, 'priorEnded', h.prior_ended_at, 'earlier', h.earlier)
         FROM (SELECT 1) seed LEFT JOIN question_holding h ON h.participant_id = ?2 WHERE 1
         ON CONFLICT(brief_id) DO UPDATE SET participant_id=excluded.participant_id, run_id=excluded.run_id,
           previous_task_id=excluded.previous_task_id, previous_first_brief_id=excluded.previous_first_brief_id,
           previous_last_brief_id=excluded.previous_last_brief_id, previous_closed=excluded.previous_closed,
           previous_run_id=excluded.previous_run_id, previous_span=excluded.previous_span, admission_unknown=0
           WHERE question_handover.run_id != excluded.run_id OR question_handover.previous_closed = -1",
        params![message, window, store.question_run],
    )?;
    // Until the send has a result the preceding questions cannot be given to
    // this window, but must remain recoverable if the send is refused.
    let continues = store
        .db
        .prepare(
            "SELECT 1 FROM question_holding WHERE participant_id = ?1 AND closed = 0
               AND task_id = ?2 AND run_id = ?3",
        )?
        .exists(params![window, task, store.question_run])?;
    if continues {
        store.db.execute(
            "UPDATE question_holding SET last_brief_id = ?1 WHERE participant_id = ?2",
            params![message, window],
        )?;
    } else {
        let began = began_of(store, message, launched)?;
        put_holding(store, window, task, message, 0, began, None)?;
    }
    Ok(())
}

/// The window's holding is now this one, made by `brief`. The holding it
/// replaces stays beside it with its bounds, one hand-over back.
pub(crate) fn put_holding(
    store: &mut Store,
    window: i64,
    task: i64,
    brief: i64,
    closed: i64,
    began: Option<i64>,
    ended: Option<i64>,
) -> Result<(), LedgerError> {
    type Was = (i64, Option<i64>, Option<i64>, Option<i64>, i64);
    let was: Option<Was> = store
        .db
        .query_row(
            "SELECT task_id, began_at, ended_at, prior_task_id, earlier FROM question_holding
             WHERE participant_id = ?",
            [window],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (prior_task, prior_began, prior_ended, earlier) = match was {
        Some((task, began_at, ended_at, prior, earlier)) => {
            let ended_at = match ended_at.filter(|at| *at != crate::store::ENDING).or(began) {
                Some(at) => at,
                None => store.recent_ms(),
            };
            (
                Some(task),
                began_at,
                Some(ended_at),
                i64::from(prior.is_some() || earlier != 0),
            )
        }
        None => (None, None, None, 0),
    };
    let run = store.question_run.clone();
    store.db.execute(
        "INSERT INTO question_holding (participant_id, task_id, first_brief_id, last_brief_id, closed, run_id,
             began_at, ended_at, prior_task_id, prior_began_at, prior_ended_at, earlier)
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(participant_id) DO UPDATE SET task_id = excluded.task_id,
           first_brief_id = excluded.first_brief_id, last_brief_id = excluded.last_brief_id,
           closed = excluded.closed, run_id = excluded.run_id, began_at = excluded.began_at,
           ended_at = excluded.ended_at, prior_task_id = excluded.prior_task_id,
           prior_began_at = excluded.prior_began_at, prior_ended_at = excluded.prior_ended_at,
           earlier = excluded.earlier",
        params![
            window, task, brief, closed, run, began, ended, prior_task, prior_began, prior_ended,
            earlier
        ],
    )?;
    Ok(())
}

/// The transport has reported that this brief reached the window. If the
/// task ended while the write was in flight, remember that ended holding too:
/// a question from that window must not be mistaken for an idle question.
pub(crate) fn reported_brief(store: &mut Store, message: i64) -> Result<(), LedgerError> {
    let brief: Option<(i64, i64, bool)> = store
        .db
        .query_row(
            concat!(
                "SELECT m.recipient_id, m.task_id,
           t.assignee_id IS m.recipient_id AND p.left_at IS NULL AND t.deleted_at IS NULL
             AND t.state NOT IN ('accepted', 'cancelled', 'failed')
         FROM message m JOIN task t ON t.id = m.task_id AND t.project_id = m.project_id
         JOIN participant p ON p.id = m.recipient_id AND p.project_id = m.project_id
         WHERE m.id = ? AND m.kind = 'task' AND p.role NOT IN ",
                cf_proto::non_member_roles_sql!(),
                ""
            ),
            [message],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((window, task, active)) = brief else {
        return Ok(());
    };
    if active {
        hand_brief(store, message)?;
        // This transport has confirmed that the started send succeeded.
        confirm_brief(store, message)?;
        return Ok(());
    }
    let own = of(store, window)?.filter(|h| h.task_id == task && h.last_brief == message);
    if let Some(previous) = of(store, window)?.filter(|h| h.active) {
        close(store, window, Some(previous.task_id), None)?;
    }
    // The holding this very brief made is known already, with the end its task's
    // ending gave it: a late report of the send does not date it again.
    if own.is_none() {
        let at = began_of(store, message, false)?;
        put_holding(store, window, task, message, 1, at, at)?;
    }
    confirm_brief(store, message)?;
    Ok(())
}

/// Close the previous holding's questions once this handover is final, or the
/// previous task or physical window ends while the handover is in flight.
fn close_previous(
    store: &mut Store,
    brief: i64,
    where_now: Option<&str>,
) -> Result<(), LedgerError> {
    let previous: Option<(i64, i64, i64, i64)> = store
        .db
        .query_row(
            "SELECT h.participant_id, h.previous_task_id, h.previous_first_brief_id, t.number
         FROM question_handover h JOIN message m ON m.id = h.brief_id JOIN task t ON t.id = m.task_id
         WHERE h.brief_id = ?1 AND h.run_id = ?2 AND h.previous_run_id = ?2
           AND h.previous_closed = 0 AND h.previous_task_id IS NOT m.task_id",
            params![brief, store.question_run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((window, task, first, next_number)) = previous else {
        return Ok(());
    };
    let questions: Vec<i64> = store
        .db
        .prepare(
            "SELECT question_id FROM question_binding WHERE participant_id = ?1 AND task_id = ?2
         AND first_brief_id = ?3 AND run_id = ?4 AND closed = 0 ORDER BY question_id",
        )?
        .query_map(params![window, task, first, store.question_run], |r| {
            r.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    let location = match where_now {
        Some(location) => location.to_owned(),
        None => format!(
            "{} This window was given T-{next_number}.",
            task_place(store, Some(task))?
        ),
    };
    for question in questions {
        close_question(store, question, &location)?;
    }
    Ok(())
}

/// An unknown admission ends the old questions, while retaining the checkpoint
/// in case the transport later proves the send failed.
pub(crate) fn uncertain_brief(store: &mut Store, brief: i64) -> Result<(), LedgerError> {
    close_previous(store, brief, None)?;
    store.db.execute("UPDATE question_handover SET admission_unknown = 1 WHERE brief_id = ? AND COALESCE(previous_closed, 0) != -1", [brief])?;
    Ok(())
}

pub(crate) fn retry_brief(store: &mut Store, brief: i64) -> Result<(), LedgerError> {
    let unknown = store
        .db
        .prepare("SELECT 1 FROM question_handover WHERE brief_id = ? AND admission_unknown = 1")?
        .exists([brief])?;
    if !unknown {
        retract_brief(store, brief)?;
    }
    Ok(())
}

/// If a window's first brief never arrived, its failed task cannot leave an
/// open door for a process that was never given that task.
pub(crate) fn give_up_brief(store: &mut Store, brief: i64) -> Result<(), LedgerError> {
    let first: Option<(i64, i64, i64)> = store.db.query_row(
        "SELECT x.participant_id, t.id, t.number FROM question_handover x
         JOIN message m ON m.id = x.brief_id JOIN task t ON t.id = m.task_id
         WHERE x.brief_id = ? AND x.previous_task_id IS NULL AND COALESCE(x.previous_closed, 0) != -1",
        [brief], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    ).optional()?;
    if let Some((window, task, number)) = first {
        close(
            store,
            window,
            Some(task),
            Some(&format!(
                "T-{number} failed because its brief could not be delivered."
            )),
        )?;
    }
    retract_brief(store, brief)
}

/// A question of the earlier holding waits for a provisional send's result;
/// neither its door nor its answer can be delivered into the new holding.
pub(crate) fn awaiting_handover(store: &Store, question: i64) -> Result<bool, LedgerError> {
    Ok(store.db.prepare(
        "SELECT 1 FROM question_binding b JOIN question_handover x
           ON x.participant_id = b.participant_id AND x.previous_task_id = b.task_id
          AND x.previous_first_brief_id = b.first_brief_id AND x.previous_run_id = b.run_id
         JOIN question_holding h ON h.participant_id = b.participant_id AND h.last_brief_id = x.brief_id
         WHERE b.question_id = ?1 AND b.closed = 0 AND x.run_id = ?2 AND x.previous_closed = 0
           AND h.task_id IS NOT b.task_id",
    )?.exists(params![question, store.question_run])?)
}

/// A provisional new holding cannot release words before the send settles.
pub(crate) fn provisional_question(store: &Store, question: i64) -> Result<bool, LedgerError> {
    Ok(store.db.prepare(
        "SELECT 1 FROM question_binding b JOIN question_holding h ON h.participant_id = b.participant_id
         JOIN question_handover x ON x.brief_id = h.last_brief_id AND x.run_id = b.run_id
         WHERE b.question_id = ?1 AND b.closed = 0 AND b.task_id = h.task_id
           AND b.first_brief_id = h.first_brief_id AND COALESCE(x.previous_closed, 0) != -1"
    )?.exists([question])?)
}

pub(crate) fn close_previous_for_window(
    store: &mut Store,
    window: i64,
    task: Option<i64>,
    where_now: Option<&str>,
) -> Result<(), LedgerError> {
    let briefs: Vec<i64> = store
        .db
        .prepare(
            "SELECT brief_id FROM question_handover WHERE participant_id = ?1 AND run_id = ?2
           AND (?3 IS NULL OR previous_task_id = ?3)",
        )?
        .query_map(params![window, store.question_run, task], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for brief in briefs {
        close_previous(store, brief, where_now)?;
        store.db.execute(
            "UPDATE question_handover SET previous_closed = 1 WHERE brief_id = ?",
            [brief],
        )?;
    }
    Ok(())
}

/// A confirmed brief closes its preceding holding and needs no checkpoint.
pub(crate) fn confirm_brief(store: &mut Store, brief: i64) -> Result<(), LedgerError> {
    close_previous(store, brief, None)?;
    forget_handover(store, brief)
}

fn forget_handover(store: &Store, brief: i64) -> Result<(), LedgerError> {
    store
        .db
        .execute("DELETE FROM question_handover WHERE brief_id = ?", [brief])?;
    Ok(())
}

/// A refused handover restores the earlier holding. Questions made during the
/// attempt follow it if it still exists, and otherwise close with their answers.
pub(crate) fn retract_brief(store: &mut Store, brief: i64) -> Result<(), LedgerError> {
    type Previous = (
        i64,
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
    );
    let previous: Option<Previous> = store.db.query_row(
        "SELECT participant_id, run_id, previous_task_id, previous_first_brief_id,
                previous_last_brief_id, previous_closed, previous_run_id, previous_span FROM question_handover WHERE brief_id = ?",
        [brief], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
    ).optional()?;
    let Some((window, run, task, first, last, closed, previous_run, span)) = previous else {
        return Ok(());
    };
    let current = of(store, window)?;
    if let Some(current) =
        current.filter(|h| run == store.question_run && h.last_brief == brief && !h.resumable)
    {
        let same = task == Some(current.task_id)
            && first == Some(current.first_brief)
            && closed == Some(0)
            && previous_run.as_deref() == Some(run.as_str());
        let previous_live = match (task, first, closed, previous_run.as_deref()) {
            (Some(task), Some(_), Some(0), Some(previous_run)) if previous_run == run => store.db
                .prepare("SELECT 1 FROM task t JOIN participant p ON p.id = ?2
                    WHERE t.id = ?1 AND t.assignee_id = p.id AND p.left_at IS NULL
                      AND t.deleted_at IS NULL AND t.state NOT IN ('accepted','cancelled','failed')")?
                .exists(params![task, window])?,
            (None, None, None, None) => store.db.prepare("SELECT 1 FROM participant WHERE id = ? AND left_at IS NULL")?.exists([window])?,
            _ => false,
        };
        if !same && previous_live {
            let questions: Vec<i64> = store.db.prepare(
                "SELECT question_id FROM question_binding WHERE participant_id = ?1 AND task_id = ?2
                 AND first_brief_id = ?3 AND closed = 0 AND run_id = ?4"
            )?.query_map(params![window, current.task_id, current.first_brief, run], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for question in questions {
                follow_its_decider(store, question, task)?;
                store.db.execute(
                    "UPDATE question_binding SET task_id = ?2, first_brief_id = ?3 WHERE question_id = ?1",
                    params![question, task, first],
                )?;
                store.db.execute(
                    "UPDATE message SET task_id = ?2 WHERE id = ?1 AND task_id = ?3",
                    params![question, task, current.task_id],
                )?;
                store.db.execute(
                    "UPDATE message SET task_id = ?2 WHERE reply_to = ?1 AND kind = 'answer' AND task_id = ?3",
                    params![question, task, current.task_id],
                )?;
            }
            crate::messages::reconcile(store, current.task_id)?;
            if let Some(task) = task {
                crate::messages::reconcile(store, task)?;
            }
        } else if !same {
            let place = task_place(store, task)?;
            close(store, window, Some(current.task_id), Some(&place))?;
        }
        if let (Some(task), Some(first), Some(last), Some(closed), Some(previous_run)) =
            (task, first, last, closed, previous_run)
        {
            let closed = if previous_live { closed } else { 1 };
            // Its bounds go back with it; one that ended while the send was in
            // flight ended no later than now.
            let span: serde_json::Value = span
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(serde_json::Value::Null);
            let bound = |key: &str| span.get(key).and_then(serde_json::Value::as_i64);
            let ended = if previous_live || bound("ended").is_some() {
                bound("ended")
            } else {
                Some(store.recent_ms())
            };
            store.db.execute("UPDATE question_holding SET task_id = ?1, first_brief_id = ?2, last_brief_id = ?3, closed = ?4, run_id = ?5,
                    began_at = ?7, ended_at = ?8, prior_task_id = ?9, prior_began_at = ?10, prior_ended_at = ?11, earlier = ?12
                 WHERE participant_id = ?6",
                params![task, first, last, closed, previous_run, window, bound("began"), ended,
                    bound("priorTask"), bound("priorBegan"), bound("priorEnded"), bound("earlier").unwrap_or(0)])?;
        } else {
            store.db.execute(
                "DELETE FROM question_holding WHERE participant_id = ?",
                [window],
            )?;
        }
    }
    store.db.execute(
        "UPDATE question_handover SET previous_closed = -1 WHERE brief_id = ?",
        [brief],
    )?;
    Ok(())
}

/// A question a called-off hand-over moves back to the window's earlier holding (`task`, None
/// for a taskless one) is put to that holding's decider where it differs from its recipient: in
/// the same write while no window has had it (queued or at the gate, not read early); one
/// already read stays answerable by who read it, and the new decider is told its words in one
/// note. With one chief every decider is the chief, and nothing moves. One that moves between a
/// coordinator and the human (a project with no chief) takes the gate it would have had if it
/// had been put to its new recipient: none to the person, the gate between two agents; one that
/// moves between two coordinators keeps its state, gated or let go.
fn follow_its_decider(
    store: &mut Store,
    question: i64,
    task: Option<i64>,
) -> Result<(), LedgerError> {
    let Some(asked) = store.message(question)? else {
        return Ok(());
    };
    let decider = crate::actor::question_recipient(store, asked.project_id, task)?;
    let decider = store.participant_by_handle(asked.project_id, &decider)?;
    if decider.id == asked.recipient_id {
        return Ok(());
    }
    if crate::handover::unseen(store, &asked)? {
        return readdress_unexposed(store, &asked, &decider);
    }
    let number: Option<i64> = match task {
        Some(task) => Some(store.db.query_row(
            "SELECT number FROM task WHERE id = ?",
            [task],
            |r| r.get(0),
        )?),
        None => None,
    };
    let about = number.map_or_else(|| "no task".to_owned(), |number| format!("T-{number}"));
    let answered: bool = store.db.query_row(
        &format!(
            "SELECT {} FROM message q WHERE q.id = ?",
            crate::messages::has_standing_answer("q")
        ),
        [question],
        |row| row.get(0),
    )?;
    let reader = if answered {
        "answered it"
    } else {
        "has it and answers it"
    };
    let body = format!(
        "@{}'s question m-{question} is about {about} now, which is yours to decide; @{} {reader}. Its words:\n{}",
        asked.sender.as_deref().unwrap_or("ConsensFlow"),
        asked.recipient,
        asked.body
    );
    crate::messages::note(
        store,
        asked.project_id,
        &crate::messages::NewNote {
            from: None,
            to: decider.handle,
            body,
            task: number,
        },
    )?;
    Ok(())
}

/// A message no window has seen (queued or at the gate, [`crate::handover::unseen`]) is put to
/// `to` in place, in one write, with one `message.readdressed` naming both. One that moves
/// between a coordinator and the human takes the gate it would have had if it had been put to
/// its new recipient: none to the person, the gate between two agents; one that moves between
/// two coordinators keeps its state, gated or let go.
pub(crate) fn readdress_unexposed(
    store: &mut Store,
    asked: &MessageView,
    to: &ParticipantRow,
) -> Result<(), LedgerError> {
    let gated = asked.state == "gated";
    let sender: Option<i64> = store.db.query_row(
        "SELECT sender_id FROM message WHERE id = ?",
        [asked.id],
        |row| row.get(0),
    )?;
    // Only a move across the person changes what the gate says: between two
    // coordinators the message keeps the state it has, as one the person let go stays
    // let go (review T-2615, 2). One its sender wrote to itself and let go (an own step's
    // brief) was never the gate's to judge: going to another, it is judged now. One already at
    // the gate stays there, even back with its own author (T-2655, 1).
    let across_the_person = asked.recipient_seat() == Seat::Human || to.seat() == Seat::Human;
    let to_itself = sender == Some(asked.recipient_id) && !gated;
    let to_gate = if across_the_person || to_itself {
        crate::queue::gate_holds(store, asked.project_id, sender, to.id)?
    } else {
        gated
    };
    let state = if to_gate { "gated" } else { "queued" };
    store.db.execute(
        "UPDATE message SET recipient_id = ?2, state = ?3 WHERE id = ?1",
        params![asked.id, to.id, state],
    )?;
    if gated && !to_gate {
        crate::tasks::background_exchange(store, asked.id, false)?;
    }
    store.log(
        asked.project_id,
        "message.readdressed",
        serde_json::json!({ "message": asked.id, "from": asked.recipient, "to": to.handle }),
    )?;
    Ok(())
}

/// Whose a question is, by the moment its asking began.
pub(crate) enum Placed {
    /// The window's present holding, placed as ever.
    Current,
    /// No holding was the window's then: the session's own question.
    Taskless,
    /// The holding the pending hand-over replaced, which a refusal restores.
    Replaced { task: i64, first: i64 },
    /// An ended holding's, or one too far back to place.
    Refused(LedgerError),
}

/// Which holding the window had at `at`: its present one if that began at or
/// before `at` (and had not ended), else the one it replaced if that had begun
/// and not ended, else none. A holding recorded before begins were kept reaches
/// back for ever.
///
/// `idle_generation` is the last brief of the holding the asking window's token found
/// already there when it was made and was not given (the window ended, or was closed):
/// its process asks in no turn of that holding, whatever dates it has or lacks, and in
/// none before the first brief that reached the window after it.
pub(crate) fn placed_at(
    store: &Store,
    window: i64,
    at: i64,
    idle_generation: Option<i64>,
) -> Result<Placed, LedgerError> {
    type Span = (
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        i64,
    );
    let span: Option<Span> = store
        .db
        .query_row(
            "SELECT task_id, last_brief_id, began_at, ended_at, prior_task_id, prior_began_at,
                    prior_ended_at, earlier FROM question_holding WHERE participant_id = ?",
            [window],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((_, last_brief, began, ended, prior, prior_began, prior_ended, earlier)) = span else {
        return Ok(Placed::Taskless);
    };
    if let Some(generation) = idle_generation {
        if generation == last_brief {
            return Ok(Placed::Taskless);
        }
        // A brief came after the token's window held no task. A question asked before
        // the first of them reached the window was asked while it was idle, whatever
        // holding those briefs made since.
        // A holding a Resume made has a negative anchor for its generation: no brief of
        // its own to look after.
        let first_after: Option<String> = if generation > 0 {
            store
                .db
                .query_row(
                    "SELECT handed_at FROM message
                     WHERE recipient_id = ?1 AND kind = 'task' AND id > ?2 AND id <= ?3
                       AND handed_at IS NOT NULL ORDER BY id LIMIT 1",
                    params![window, generation, last_brief],
                    |r| r.get(0),
                )
                .optional()?
        } else {
            None
        };
        if first_after
            .as_deref()
            .and_then(cf_base::time::parse)
            .is_some_and(|admitted| at < admitted)
        {
            return Ok(Placed::Taskless);
        }
    }
    if began.is_none_or(|began| at >= began) {
        return Ok(match ended {
            Some(ended) if at >= ended => Placed::Taskless,
            _ => Placed::Current,
        });
    }
    let Some(prior) = prior else {
        return Ok(Placed::Taskless);
    };
    if prior_began.is_none_or(|began| at >= began) {
        if prior_ended.is_some_and(|ended| at >= ended) {
            return Ok(Placed::Taskless);
        }
        let pending: Option<i64> = store
            .db
            .query_row(
                "SELECT previous_first_brief_id FROM question_handover
                 WHERE brief_id = ?1 AND participant_id = ?2 AND run_id = ?3 AND previous_run_id = ?3
                   AND previous_closed = 0 AND previous_task_id = ?4",
                params![last_brief, window, store.question_run, prior],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(first) = pending {
            let live = store
                .db
                .prepare(
                    "SELECT 1 FROM task WHERE id = ?1 AND assignee_id = ?2 AND deleted_at IS NULL
                       AND state NOT IN ('accepted','cancelled','failed')",
                )?
                .exists(params![prior, window])?;
            if live {
                return Ok(Placed::Replaced { task: prior, first });
            }
        }
        return Ok(Placed::Refused(earlier_turn(store, window, Some(prior))?));
    }
    if earlier != 0 {
        return Ok(Placed::Refused(earlier_turn(store, window, None)?));
    }
    Ok(Placed::Taskless)
}

/// A question from an earlier turn of this window: its task's place, or where
/// the task is the window's again (or is unknown), to ask once more.
fn earlier_turn(store: &Store, window: i64, task: Option<i64>) -> Result<LedgerError, LedgerError> {
    let state: Option<(String, Option<i64>, i64)> = match task {
        Some(task) => store
            .db
            .query_row(
                "SELECT state, assignee_id, number FROM task WHERE id = ?",
                [task],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?,
        None => None,
    };
    Ok(match (task, state) {
        (Some(task), Some((state, assignee, number))) => {
            if assignee == Some(window)
                && !matches!(state.as_str(), "accepted" | "cancelled" | "failed")
            {
                LedgerError::refused_with(
                    "question-earlier-turn",
                    format!("This question was asked in an earlier turn of T-{number}, which this window has again. Ask it again."),
                    409,
                )
            } else {
                return window_task_refusal(store, window, task);
            }
        }
        _ => LedgerError::refused_with(
            "question-earlier-turn",
            "This question was asked in an earlier turn of this window. Ask it again.",
            409,
        ),
    })
}

/// The holding a member's question belongs to, resolved before the question is written: its
/// recipient, its gate and its reminder are taken from it (the leads design, section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    /// The task actually handed to the asking window, by the first brief of that holding.
    Task { task: i64, first_brief: i64 },
    /// No task: an idle window's question, or one whose holding has moved on.
    Taskless,
}

impl Bound {
    /// The task it is bound to, if any.
    pub(crate) fn task(self) -> Option<i64> {
        match self {
            Bound::Task { task, .. } => Some(task),
            Bound::Taskless => None,
        }
    }
}

/// The window's actual holding, as a question asked now is bound to it. A question may discuss
/// a different task; its delivery still belongs to the task actually handed to the asking
/// window, not the topic it names.
pub(crate) fn bound_now(store: &Store, window: i64) -> Result<Bound, LedgerError> {
    Ok(match of(store, window)? {
        Some(h) if h.active && matches(store, window, Some(h.task_id), Some(h.first_brief))? => {
            Bound::Task {
                task: h.task_id,
                first_brief: h.first_brief,
            }
        }
        _ => Bound::Taskless,
    })
}

/// Bind a new ordinary member question to the holding it was resolved to.
pub(crate) fn bind(
    store: &Store,
    question: i64,
    window: i64,
    bound: Bound,
) -> Result<(), LedgerError> {
    let (task, first) = match bound {
        Bound::Task { task, first_brief } => (Some(task), Some(first_brief)),
        Bound::Taskless => (None, None),
    };
    store.db.execute("INSERT INTO question_binding (question_id, participant_id, task_id, first_brief_id, run_id) VALUES (?1, ?2, ?3, ?4, ?5)", params![question, window, task, first, store.question_run])?;
    Ok(())
}

/// None means a pre-tracking question; Some(None) is a taskless holding.
pub(crate) fn binding_task(
    store: &Store,
    question: i64,
) -> Result<Option<Option<i64>>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT task_id FROM question_binding WHERE question_id = ?",
            [question],
            |r| r.get(0),
        )
        .optional()?)
}

/// The held task of a tracked question, or the topic for an untracked one.
/// A tracked idle question has no held task even if it mentions a topic.
pub(crate) fn task_for_question_sql(question: &str) -> String {
    format!(
        "CASE WHEN EXISTS (SELECT 1 FROM question_binding b WHERE b.question_id = {question}.id) \
         THEN (SELECT b.task_id FROM question_binding b WHERE b.question_id = {question}.id) \
         ELSE {question}.task_id END"
    )
}

pub(crate) fn task_of_question(
    store: &Store,
    question: i64,
) -> Result<Option<crate::views::TaskRow>, LedgerError> {
    let found: Option<(i64, i64)> = store
        .db
        .query_row(
            "SELECT t.project_id, t.number FROM question_binding b
         JOIN message q ON q.id = b.question_id AND q.sender_id = b.participant_id
         JOIN participant p ON p.id = b.participant_id AND p.project_id = q.project_id
         JOIN task t ON t.id = b.task_id AND t.project_id = q.project_id
         WHERE b.question_id = ?",
            [question],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    found
        .map(|(project, number)| store.task_row(project, number))
        .transpose()
}

/// None is a question from before tracking began; no inferred repair is made.
pub(crate) fn question_is_live(store: &Store, question: i64) -> Result<Option<bool>, LedgerError> {
    type Binding = (i64, Option<i64>, Option<i64>, i64, String, bool);
    let binding: Option<Binding> = store.db.query_row(
        "SELECT b.participant_id, b.task_id, b.first_brief_id, b.closed, b.run_id,
          EXISTS(SELECT 1 FROM message q
            JOIN participant p ON p.id = b.participant_id AND p.project_id = q.project_id
            JOIN participant recipient ON recipient.id = q.recipient_id AND recipient.project_id = q.project_id
            WHERE q.id = b.question_id AND q.kind = 'question' AND q.sender_id = b.participant_id
              AND (q.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = q.task_id AND t.project_id = q.project_id))
              AND (b.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = b.task_id AND t.project_id = q.project_id))
              AND ((b.task_id IS NULL AND b.first_brief_id IS NULL) OR (b.task_id IS NOT NULL AND b.first_brief_id IS NOT NULL)))
         FROM question_binding b WHERE b.question_id = ?",
        [question], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    ).optional()?;
    binding
        .map(|(window, task, first, closed, run, valid)| {
            if !valid {
                return Err(LedgerError::refused_with(
                    "question-conflict",
                    "the question's project, task or window records disagree; no answer was moved",
                    409,
                ));
            }
            Ok(closed == 0 && run == store.question_run && matches(store, window, task, first)?)
        })
        .transpose()
}

/// Return one undelivered, approved answer. State and notice are one write, so
/// retries and later closes cannot report the same answer twice.
pub(crate) fn return_answer(
    store: &mut Store,
    answer: i64,
    place: &str,
) -> Result<bool, LedgerError> {
    let row: Option<(i64, i64, i64, String, Option<i64>)> = store
        .db
        .query_row(
            "SELECT a.project_id, a.sender_id, a.reply_to, a.body,
                (SELECT number FROM task WHERE id = a.task_id AND project_id = a.project_id) FROM message a
         JOIN message q ON q.id = a.reply_to AND q.project_id = a.project_id
         JOIN question_binding b ON b.question_id = q.id
         JOIN participant receiver ON receiver.id = b.participant_id AND receiver.project_id = q.project_id
         JOIN participant author ON author.id = a.sender_id AND author.project_id = q.project_id
         WHERE a.id = ? AND a.kind = 'answer' AND a.state IN ('queued', 'delivering', 'failed')
           AND q.sender_id = b.participant_id AND a.task_id IS b.task_id
           AND (q.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = q.task_id AND t.project_id = q.project_id))
           AND (b.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = b.task_id AND t.project_id = q.project_id))
           AND a.recipient_id = b.participant_id
           AND (a.sender_id = q.recipient_id
                OR EXISTS (SELECT 1 FROM inherited i WHERE i.question_id = q.id AND i.to_id = a.sender_id))
           AND COALESCE(json_extract(a.receipt, '$.readEarly'), '') = ''",
            [answer],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((project, author, question, words, task)) = row else {
        let pending = store.db.prepare(
            "SELECT 1 FROM message WHERE id = ? AND kind = 'answer' AND state IN ('queued', 'delivering')
             AND COALESCE(json_extract(receipt, '$.readEarly'), '') = ''"
        )?.exists([answer])?;
        if pending {
            return Err(LedgerError::refused_with(
                "question-conflict",
                "the answer's project, author or window records disagree; its words were not moved",
                409,
            ));
        }
        return Ok(false);
    };
    // Its words go back to who holds the question now: its author while it is in the project,
    // else whoever inherited it ([`crate::handover::holder_of`]), the person where nobody did.
    let mut recipient = store.participant_row(author)?;
    if recipient.left_at.is_some() {
        let asked = store.message(question)?.ok_or_else(|| {
            LedgerError::refused_with("unknown-message", format!("no message {question}"), 404)
        })?;
        recipient = crate::handover::holder_of(store, &asked)?;
    }
    let way_on = question_way_on(store, question, place, recipient.id)?
        .map(|way| format!(" {way}"))
        .unwrap_or_default();
    let body = format!("Your answer m-{answer} to m-{question} did not reach its window. {place}{way_on}\n\nYour words:\n{words}");
    let notice = queue(
        store,
        project,
        &Queued {
            to: recipient.id,
            kind: "note",
            body: &body,
            urgent: !recipient.seat().coordinates(),
            ..Queued::default()
        },
    )?;
    store.db.execute(
        "UPDATE message SET state = 'cancelled', reason = ?1 WHERE id = ?2",
        params![format!("returned in m-{notice}"), answer],
    )?;
    let mut event = json!({"message":answer,"notice":notice});
    if let Some(task) = task {
        event["task"] = json!(task);
    }
    let passed = pass_the_wait_on(store, question, recipient.id, place)?;
    crate::waiting_questions::link_note(store, question, passed.unwrap_or(notice))?;
    store.log(project, "message.returned", event)?;
    Ok(true)
}

/// An answer that did not reach its window leaves its question's wait with the task's
/// decider of the day. Where that is not the answer's author, a coordinator, the decider is
/// told once what was asked and that it is now its to settle: the wait is timed from that
/// note's receipt. The note, if one was written.
fn pass_the_wait_on(
    store: &mut Store,
    question: i64,
    author: i64,
    place: &str,
) -> Result<Option<i64>, LedgerError> {
    type Wait = (i64, i64, String, String, String);
    let wait: Option<Wait> = store
        .db
        .query_row(
            "SELECT q.project_id, t.number, sender.handle, q.body, q.reason
             FROM question_wait w
             JOIN question_binding b ON b.question_id=w.question_id
             JOIN message q ON q.id=w.question_id
             JOIN task t ON t.id=b.task_id AND t.project_id=q.project_id
             JOIN participant sender ON sender.id=q.sender_id
             WHERE w.question_id=?1 AND w.note_id IS NULL AND q.reason IN (?2, ?3)",
            params![
                question,
                crate::messages::RESTARTED_QUESTION,
                crate::messages::CLOSED_PROJECT_QUESTION
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((project, number, handle, words, reason)) = wait else {
        return Ok(None);
    };
    let author = store.participant_row(author)?;
    let decider = crate::actor::decider_of(store, &store.task_row(project, number)?)?;
    if !author.seat().coordinates() || author.id == decider.id {
        return Ok(None);
    }
    let way_on = question_way_on(store, question, place, decider.id)?
        .map(|way| format!("\n{way}"))
        .unwrap_or_default();
    let body = format!(
        "@{handle}'s question m-{question} on T-{number} closed when {reason}.\nIt was put to @{}, whose answer did not reach the window; T-{number} is yours to decide, so it is yours to settle.\nQuestion: {words}{way_on}",
        author.handle
    );
    queue(
        store,
        project,
        &Queued {
            to: decider.id,
            kind: "note",
            body: &body,
            ..Queued::default()
        },
    )
    .map(Some)
}

pub(crate) fn task_place(store: &Store, task: Option<i64>) -> Result<String, LedgerError> {
    let Some(task) = task else {
        return Ok("Its window has ended.".into());
    };
    let (project, number): (i64, i64) = store.db.query_row(
        "SELECT project_id, number FROM task WHERE id = ?",
        [task],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let task = store.task_row(project, number)?;
    Ok(format!(
        "T-{number} {}.",
        crate::messages::moved_task_location(store, &task)?
    ))
}

/// Advice is for the same task and window, at its present location. A task's
/// ending closes its holding before its row changes, so a different supplied
/// destination must not inherit commands for the old state. A coordinator that does
/// not decide the task is offered no move on it, and told who does.
fn question_way_on(
    store: &Store,
    question: i64,
    place: &str,
    reader: i64,
) -> Result<Option<String>, LedgerError> {
    let task: Option<(i64, i64, String)> = store
        .db
        .query_row(
            "SELECT t.id, t.number, t.state FROM question_binding b
         JOIN message q ON q.id=b.question_id
         JOIN task t ON t.id=b.task_id AND t.project_id=q.project_id
         JOIN participant p ON p.id=b.participant_id AND p.project_id=q.project_id
         WHERE b.question_id=? AND t.assignee_id=b.participant_id AND p.left_at IS NULL
           AND t.deleted_at IS NULL",
            [question],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((task_id, number, state)) = task else {
        return Ok(None);
    };
    if place != task_place(store, Some(task_id))? {
        return Ok(None);
    }
    let reader = store.participant_row(reader)?;
    // The person decides from the page: the way on is the board's, never a command.
    if reader.seat() == Seat::Human {
        match state.as_str() {
            "working" | "waiting" => {
                return Ok(Some(format!(
                    "T-{number} is still running on the board: you can finish or cancel it there."
                )))
            }
            "paused" => {
                return Ok(Some(format!(
                    "T-{number} is paused on the board: resume or cancel it there."
                )))
            }
            // A result is reviewed the same from the page as from a window.
            _ => {}
        }
    }
    if reader.seat().coordinates()
        && matches!(
            state.as_str(),
            "working" | "waiting" | "paused" | "done" | "failed"
        )
    {
        let project: i64 =
            store
                .db
                .query_row("SELECT project_id FROM task WHERE id = ?", [task_id], |r| {
                    r.get(0)
                })?;
        let decider = crate::actor::decider_of(store, &store.task_row(project, number)?)?;
        if decider.id != reader.id {
            return Ok(Some(format!(
                "T-{number} is @{0}'s to decide: only @{0} may tell it, resume it or decide it.",
                decider.handle
            )));
        }
    }
    Ok(match state.as_str() {
        "working" | "waiting" => Some(format!(
            "Use cf tell T-{number} \"…\" or cf task finish T-{number}."
        )),
        "paused" => Some(format!("Use cf task resume T-{number} \"…\".")),
        "done" => Some(format!("T-{number} is done; review its result.")),
        "failed" => Some(format!("T-{number} failed; review its result.")),
        _ => None,
    })
}

pub(crate) fn window_task_refusal(
    store: &Store,
    window: i64,
    task: i64,
) -> Result<LedgerError, LedgerError> {
    let (state, assignee): (String, Option<i64>) = store.db.query_row(
        "SELECT state, assignee_id FROM task WHERE id = ?",
        [task],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let code = if state == "cancelled" {
        "task-cancelled"
    } else if assignee != Some(window) {
        "question-moved"
    } else {
        "task-ended"
    };
    let place = task_place(store, Some(task))?;
    Ok(LedgerError::refused_with(
        code,
        format!("{place} Wait for another brief in this window before asking."),
        409,
    ))
}

/// Close exactly one session's current holding, and its taskless questions
/// when the window itself ends. Gated answers stay gated until approval.
pub(crate) fn close(
    store: &mut Store,
    window: i64,
    task: Option<i64>,
    where_now: Option<&str>,
) -> Result<(), LedgerError> {
    close_deferring(store, window, task, where_now, None).map(|_| ())
}

/// Close the door now, but allow the engine to settle the one paste that was
/// in flight as a window exited before it decides whether to return its words.
pub(crate) fn close_deferring(
    store: &mut Store,
    window: i64,
    task: Option<i64>,
    where_now: Option<&str>,
    in_flight: Option<i64>,
) -> Result<Vec<i64>, LedgerError> {
    let holding = of(store, window)?;
    let first = match (task, holding) {
        (Some(task), Some(h)) if h.task_id == task && h.active => Some(h.first_brief),
        (Some(_), _) => return Ok(Vec::new()),
        (None, _) => None,
    };
    let questions: Vec<i64> = store
        .db
        .prepare(
            "SELECT question_id FROM question_binding WHERE participant_id = ?1 AND task_id IS ?2
           AND first_brief_id IS ?3 AND closed = 0 ORDER BY question_id",
        )?
        .query_map(params![window, task, first], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let location = match where_now {
        Some(text) => text.to_owned(),
        None => task_place(store, task)?,
    };
    let mut deferred = Vec::new();
    for question in questions {
        deferred.extend(close_question_deferring(
            store,
            question,
            &location,
            in_flight,
            crate::messages::MOVED_QUESTION,
        )?);
    }
    if task.is_some() {
        store.db.execute(
            "UPDATE question_holding SET closed = 1, ended_at = COALESCE(ended_at, ?2) WHERE participant_id = ?1",
            params![window, crate::store::ENDING],
        )?;
        store.end_with_next_reading();
    }
    Ok(deferred)
}

/// Close a bound question and return each approved answer that never arrived.
/// This also settles a question whose old engine died before it could close it.
pub(crate) fn close_question(
    store: &mut Store,
    question: i64,
    location: &str,
) -> Result<(), LedgerError> {
    close_question_deferring(
        store,
        question,
        location,
        None,
        crate::messages::MOVED_QUESTION,
    )
    .map(|_| ())
}

/// Why a task-bound question ended with a whole project rather than moving.
#[derive(Clone, Copy)]
pub(crate) enum ProjectWindowEnd {
    Restart,
    Close,
}

impl ProjectWindowEnd {
    fn reason(self) -> &'static str {
        match self {
            Self::Restart => crate::messages::RESTARTED_QUESTION,
            Self::Close => crate::messages::CLOSED_PROJECT_QUESTION,
        }
    }
}

/// Close a tracked task question with its project. A still-gated question's
/// replacement stays at the gate even if the gate was switched off meanwhile.
pub(crate) fn close_project_question(
    store: &mut Store,
    question: i64,
    location: &str,
    in_flight: Option<i64>,
    end: ProjectWindowEnd,
) -> Result<Vec<i64>, LedgerError> {
    // `closed = 2` is still a closed door. It additionally records that the
    // task must wait for new words after this window ended. In particular an
    // answer queued for the old window may have made the task read working,
    // even though that answer never reached it. Do not infer this for old,
    // unbound questions, other holdings, or answers the window already had.
    let wait: Option<i64> = store.db.query_row(
        "SELECT t.id FROM question_binding b JOIN message q ON q.id=b.question_id
         JOIN task t ON t.id=b.task_id AND t.project_id=q.project_id AND t.assignee_id=b.participant_id
         JOIN question_holding h ON h.participant_id=b.participant_id AND h.task_id=b.task_id
           AND h.first_brief_id=b.first_brief_id AND h.run_id=b.run_id AND h.closed=0
         WHERE b.question_id=? AND b.closed=0 AND q.kind='question' AND q.urgent=0
           AND q.sender_id=b.participant_id AND (t.state IN ('working','waiting')
             OR (t.state='paused' AND t.paused_with_project=1))
           AND (q.state IN ('queued','delivering','gated','delivered','read') OR EXISTS
                (SELECT 1 FROM message a WHERE a.reply_to=q.id AND a.kind='answer'
                   AND a.state IN ('queued','delivering','gated')))
           AND NOT EXISTS (SELECT 1 FROM message a WHERE a.reply_to=q.id AND a.kind='answer'
                AND (a.state IN ('delivered','read') OR COALESCE(json_extract(a.receipt, '$.readEarly'), '') != ''))",
        [question], |r| r.get(0),
    ).optional()?;
    type Notice = (
        i64,
        i64,
        i64,
        String,
        i64,
        String,
        String,
        bool,
        String,
        bool,
    );
    let notice: Option<Notice> = store.db.query_row(
        concat!("SELECT q.project_id, q.sender_id, q.recipient_id, sender.handle, t.number, q.body, q.state,
                (q.delivered_at IS NOT NULL OR EXISTS (SELECT 1 FROM question_reminder r
                   WHERE r.question_id=q.id AND r.first_read_at IS NOT NULL)),
                recipient.handle, recipient.left_at IS NULL
         FROM message q JOIN question_binding b ON b.question_id=q.id
         JOIN task t ON t.id=b.task_id AND t.project_id=q.project_id
         JOIN participant sender ON sender.id=q.sender_id AND sender.project_id=q.project_id
         JOIN participant recipient ON recipient.id=q.recipient_id AND recipient.project_id=q.project_id
         WHERE q.id=? AND b.closed=0 AND q.kind='question' AND q.urgent=0
           AND q.state IN ('queued','delivering','gated','delivered','read')
           AND sender.role NOT IN ", cf_proto::non_member_roles_sql!(), " AND recipient.role IN ", cf_proto::non_member_roles_sql!(), "
           AND NOT EXISTS (SELECT 1 FROM message a WHERE a.reply_to=q.id AND a.kind='answer'
                           AND a.state NOT IN ('cancelled','failed'))"),
        [question], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?,r.get(9)?)),
    ).optional()?;
    if wait.is_some() {
        crate::waiting_questions::begin_wait(store, question)?;
    }
    let deferred = close_question_deferring(store, question, location, in_flight, end.reason())?;
    if let Some((project, sender, asked_of, handle, number, words, state, received, asked, here)) =
        notice
    {
        // Whose it is to settle now: the task's decider of the day, the one asked while
        // it still decides it.
        let decider = crate::actor::decider_of(store, &store.task_row(project, number)?)?;
        let detail = if received && decider.id == asked_of {
            String::new()
        } else {
            format!("\nQuestion: {words}")
        };
        let passed = if here && decider.id != asked_of {
            format!("\nIt was put to @{asked}; T-{number} is yours to decide, so it is yours to settle.")
        } else {
            String::new()
        };
        let way_on = question_way_on(store, question, location, decider.id)?
            .map(|way| format!("\n{way}"))
            .unwrap_or_default();
        let body = format!(
            "@{handle}'s question m-{question} on T-{number} closed when {}.{passed}{detail}{way_on}",
            end.reason()
        );
        // A notice the ledger derives is never held for the person it is for.
        let held = state == "gated" && decider.seat() != Seat::Human;
        let note = queue(
            store,
            project,
            &Queued {
                to: decider.id,
                from: held.then_some(sender),
                kind: "note",
                body: &body,
                must_gate: held,
                ..Queued::default()
            },
        )?;
        if wait.is_some() {
            crate::waiting_questions::link_note(store, question, note)?;
        }
    }
    if let Some(task) = wait {
        store.db.execute(
            "UPDATE question_binding SET closed = 2, wait_event_id =
                 (SELECT COALESCE(MAX(e.id),0) FROM event e JOIN task t ON t.project_id=e.project_id WHERE t.id=?2)
             WHERE question_id = ?1 AND closed = 1",
            params![question, task],
        )?;
        crate::messages::reconcile(store, task)?;
    }
    Ok(deferred)
}

/// A new message reached the same task's window. A paste establishes a new
/// turn; an inbox read (`closed = 3`) still needs an answer after that read in
/// the harness record. A queued tell or a late confirmation of the old brief is
/// not enough. The question's own wait, its reminders, may go on all the same
/// (`waiting_questions::reached`).
pub(crate) fn clear_project_wait(store: &Store, message: i64) -> Result<(), LedgerError> {
    // A Resume can send the member a new turn even when its record could not
    // show whether the earlier turn was cut. Only our continuation for this
    // very task qualifies. Keep the delivery boundary and the inbox read guard.
    let note: Option<(String, i64)> = store.db.query_row(
        "SELECT m.body, t.number FROM message m JOIN task t ON t.id = m.task_id
         WHERE m.id = ?1 AND m.kind = 'note' AND m.sender_id IS NULL
           AND m.recipient_id = t.assignee_id AND m.state IN ('read','delivered')
           AND EXISTS (SELECT 1 FROM question_binding b WHERE b.task_id=t.id AND b.closed IN (2,3))",
        [message], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?;
    let continuation = i32::from(note.is_some_and(|(body, number)| {
        crate::continuation_tasks(&body).is_some_and(|tasks| tasks.contains(&number))
    }));
    // Message ?1 as new words that reached the window of a binding's question.
    let new_words = format!("EXISTS (
           SELECT 1 FROM message m JOIN task t ON t.id = question_binding.task_id
           WHERE m.id = ?1 AND m.id > question_binding.question_id
             AND m.task_id = t.id AND m.recipient_id = question_binding.participant_id
             AND t.assignee_id = m.recipient_id AND m.state IN ('delivered','read')
             AND (m.kind IN ('task','answer') OR (m.kind = 'note' AND (m.sender_id IS NOT NULL OR {continuation}) AND m.urgent = 0))
             AND (m.state = 'read' OR (m.kind = 'answer' AND m.reply_to = question_binding.question_id)
               OR EXISTS (SELECT 1 FROM event e WHERE e.project_id=m.project_id AND e.kind='delivery.begun'
                 AND e.id > question_binding.wait_event_id
                 AND json_extract(e.data, '$.message') IN (m.id, m.carried_by))))");
    let selected = |holding: &str| {
        format!("SELECT question_id FROM question_binding WHERE {holding}{new_words}")
    };
    crate::waiting_questions::reached(store, message, &selected("closed = 2 AND "), &selected(""))?;
    store.db.execute(
        &format!(
            "UPDATE question_binding SET closed = CASE WHEN (SELECT state FROM message WHERE id = ?1) = 'read' THEN 3 ELSE 1 END
         WHERE closed IN (2,3) AND {new_words}"
        ),
        [message],
    )?;
    Ok(())
}

fn close_question_deferring(
    store: &mut Store,
    question: i64,
    location: &str,
    in_flight: Option<i64>,
    reason: &str,
) -> Result<Vec<i64>, LedgerError> {
    let exists = store
        .db
        .prepare(
            "SELECT 1 FROM question_binding b JOIN message q ON q.id = b.question_id
         JOIN participant p ON p.id = b.participant_id AND p.project_id = q.project_id
         WHERE b.question_id = ?1 AND q.kind = 'question' AND q.sender_id = b.participant_id
           AND (q.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = q.task_id AND t.project_id = q.project_id))
           AND (b.task_id IS NULL OR EXISTS (SELECT 1 FROM task t WHERE t.id = b.task_id AND t.project_id = q.project_id))",
        )?
        .exists([question])?;
    if !exists {
        return Err(LedgerError::refused_with(
            "question-conflict",
            "the question's project or window records disagree; its words were not moved",
            409,
        ));
    }
    store.db.execute(
        "UPDATE question_binding SET closed = 1 WHERE question_id = ? AND closed = 0",
        [question],
    )?;
    let at = store.at();
    store.db.execute(
        "UPDATE message SET
           state = CASE WHEN EXISTS (SELECT 1 FROM message a WHERE a.reply_to = ?3 AND a.kind = 'answer' AND a.state IN ('delivered', 'read')) THEN state ELSE 'cancelled' END,
           reason = CASE WHEN EXISTS (SELECT 1 FROM message a WHERE a.reply_to = ?3 AND a.kind = 'answer' AND a.state IN ('delivered', 'read')) OR reason IN (?4, ?5) THEN reason ELSE ?1 END,
           door_closed_at = COALESCE(door_closed_at, ?2) WHERE id = ?3",
        params![reason, at, question, crate::messages::RESTARTED_QUESTION, crate::messages::CLOSED_PROJECT_QUESTION],
    )?;
    let answers: Vec<(i64, Option<i64>)> = store.db.prepare("SELECT id, carried_by FROM message WHERE reply_to = ? AND kind = 'answer' AND state IN ('queued','delivering') ORDER BY id")?.query_map([question], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut deferred = Vec::new();
    for (answer, carrier) in answers {
        if in_flight.is_some_and(|id| id == answer || Some(id) == carrier) {
            deferred.push(answer);
        } else {
            return_answer(store, answer, location)?;
        }
    }
    Ok(deferred)
}

pub(crate) fn answer_place(store: &Store, answer: i64) -> Result<String, LedgerError> {
    let task: Option<i64> =
        store
            .db
            .query_row("SELECT task_id FROM message WHERE id = ?", [answer], |r| {
                r.get(0)
            })?;
    task_place(store, task)
}

/// Close the current holding of a task, if the task has a window.
pub(crate) fn close_task(
    store: &mut Store,
    task: &crate::views::TaskRow,
    where_now: Option<&str>,
) -> Result<(), LedgerError> {
    if let Some(window) = task.assignee_id {
        crate::waiting_questions::let_go(store, window, task.id)?;
        store.db.execute(
            "UPDATE question_binding SET closed = 1 WHERE participant_id = ?1 AND task_id = ?2 AND closed IN (2,3)",
            params![window, task.id],
        )?;
        close_previous_for_window(store, window, Some(task.id), where_now)?;
        close(store, window, Some(task.id), where_now)?;
        // A move after a window ended also ends the right to resume that
        // window's former holding, even if this session is later used again.
        store.db.execute(
            "UPDATE question_holding SET closed = 1, ended_at = COALESCE(ended_at, ?3)
             WHERE participant_id = ?1 AND task_id = ?2 AND closed = 2",
            params![window, task.id, crate::store::ENDING],
        )?;
        store.end_with_next_reading();
    }
    Ok(())
}
