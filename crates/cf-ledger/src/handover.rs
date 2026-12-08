//! A removal is a handover (leads step 10, design `leads-removal-handover`): a removed
//! coordinator's questions go to the coordinators the person named. `handover` holds one row
//! for each inheritor of one removal, `inherited` one row a hop for each question whose holder
//! changed with it. A row a window may have read is never rewritten: its holder is found through
//! `inherited`. A row no window has seen is addressed again in place.
//!
//! Every function here runs inside its caller's write, and these are the only statements that
//! write the two tables (`tests/handover_writers.rs`). Their callers are the removal's one write
//! (`removal.rs`, step 10b) and the fixture of 10a's tests (`testing::retire_for_tests`); the
//! engine settles the transport first (step 10c).

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::model::LedgerError;
use crate::store::Store;
use crate::views::{ParticipantRow, TaskRow};
use crate::MessageView;

/// One removal, resolved to ids. `features`: each feature `left` owns, by its task id, to its
/// inheritor. `rest`: the inheritor of what is under no feature, and of what comes late. The
/// last message id when the removal began is each `handover` row's `after_id`.
#[derive(Clone)]
pub(crate) struct Heirs {
    pub(crate) project_id: i64,
    pub(crate) left: ParticipantRow,
    pub(crate) rest: i64,
    pub(crate) features: BTreeMap<i64, i64>,
}

impl Heirs {
    /// Who inherits `task` (none: a question bound to no task): the feature it is gives that
    /// feature's inheritor; a task the person requested, the rest's, whatever feature it is
    /// under; one under a feature `left` owns, that feature's inheritor; anything else the
    /// rest's. Read before any task row moves.
    pub(crate) fn of(&self, store: &Store, task: Option<&TaskRow>) -> Result<i64, LedgerError> {
        let Some(task) = task else {
            return Ok(self.rest);
        };
        if let Some(heir) = self.features.get(&task.id) {
            return Ok(*heir);
        }
        if store.participant_row(task.requester_id)?.seat() == cf_proto::seat::Seat::Human {
            return Ok(self.rest);
        }
        Ok(task
            .feature_id
            .and_then(|feature| self.features.get(&feature))
            .copied()
            .unwrap_or(self.rest))
    }

    /// Each inheritor once, the rest's first.
    pub(crate) fn all(&self) -> Vec<i64> {
        let mut all = vec![self.rest];
        for heir in self.features.values() {
            if !all.contains(heir) {
                all.push(*heir);
            }
        }
        all
    }
}

fn refused(code: &'static str, words: impl Into<String>) -> LedgerError {
    LedgerError::refused_with(code, words, 409)
}

/// An inconsistency no caller can mend: the handover's records disagree.
fn broken(words: impl Into<String>) -> LedgerError {
    LedgerError::refused_with("handover-broken", words, 500)
}

/// The checks of a removal, then one `handover` row for each inheritor. Refuses
/// `last-coordinator` (no other coordinator would be left) and `unknown-inheritor` (not a
/// coordinator in this project, or `left` itself). `features` must be exactly the features
/// `left` owns that are not final (`not-its-feature`, `feature-left-out`). Anything of
/// `left`'s still `delivering`, claimed or handed is an internal error: the window was not
/// settled.
pub(crate) fn open(
    store: &Store,
    project_id: i64,
    left: i64,
    features: &[(i64, i64)],
    rest: i64,
) -> Result<Heirs, LedgerError> {
    let gone = require_removable(store, project_id, left)?;
    let heir = |id: i64| -> Result<(), LedgerError> {
        let row = store.participant_row(id).ok();
        match row {
            Some(row)
                if row.project_id == project_id
                    && row.id != left
                    && row.left_at.is_none()
                    && row.seat().coordinates() =>
            {
                Ok(())
            }
            Some(row) if row.project_id == project_id => Err(cannot_inherit(&row.handle)),
            _ => Err(cannot_inherit(&format!("participant {id}"))),
        }
    };
    heir(rest)?;
    let owned: Vec<i64> = store
        .db
        .prepare(
            "SELECT t.id FROM feature f JOIN task t ON t.id = f.task_id
             WHERE t.project_id = ?1 AND t.assignee_id = ?2 AND t.deleted_at IS NULL
               AND t.state NOT IN ('accepted', 'cancelled') ORDER BY t.id",
        )?
        .query_map(params![project_id, left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut map = BTreeMap::new();
    for (feature, to) in features {
        if !owned.contains(feature) || map.insert(*feature, *to).is_some() {
            return Err(refused(
                "not-its-feature",
                format!("task {feature} is no feature @{} owns", gone.handle),
            ));
        }
        heir(*to)?;
    }
    if let Some(missing) = owned.iter().find(|feature| !map.contains_key(*feature)) {
        return Err(refused(
            "feature-left-out",
            format!("feature task {missing} has no inheritor"),
        ));
    }
    let unsettled: bool = store
        .db
        .prepare(
            "SELECT 1 FROM message WHERE recipient_id = ?1
               AND (state = 'delivering' OR (state IN ('queued', 'gated')
                    AND (claimed_at IS NOT NULL OR handed_at IS NOT NULL)))",
        )?
        .exists([left])?;
    if unsettled {
        return Err(broken(format!(
            "@{}'s window still has a message on its way: its transport was not settled",
            gone.handle
        )));
    }
    require_work_settled(store, project_id, &gone)?;
    let after_id: i64 =
        store
            .db
            .query_row("SELECT COALESCE(MAX(id), 0) FROM message", [], |row| {
                row.get(0)
            })?;
    let heirs = Heirs {
        project_id,
        left: gone,
        rest,
        features: map,
    };
    for to in heirs.all() {
        store.db.execute(
            "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES (?1, ?2, ?3, ?4)",
            params![left, to, i64::from(to == rest), after_id],
        )?;
    }
    Ok(heirs)
}

/// Refuses `handover-broken` where a landing or an accept `gone` began is under way, or stopped
/// and was not recovered: its record names it by its handle, so it is settled first and is never
/// another's. Read only: the engine asks it before it closes the window, and `open` again.
pub(crate) fn require_work_settled(
    store: &Store,
    project_id: i64,
    gone: &ParticipantRow,
) -> Result<(), LedgerError> {
    // A landing or an accept it began and did not end names it by its handle (the copy's mark,
    // the landing's attempt): settled first, so its record is never another's.
    let marked: Option<Option<i64>> = store
        .db
        .query_row(
            "SELECT busy_task FROM copy WHERE project_id = ?1 AND busy IS NOT NULL
               AND busy_by = ?2 ORDER BY id LIMIT 1",
            params![project_id, gone.handle],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(number) = marked {
        let on = number.map_or_else(|| "a copy".to_owned(), |n| format!("T-{n}'s copy"));
        return Err(broken(format!(
            "@{}'s work on {on} is under way: it was not settled",
            gone.handle
        )));
    }
    // A stopped landing clears the copy's mark and keeps its attempt for recovery: that attempt
    // names it too (T-2655, 6).
    let attempt: Option<i64> = store
        .db
        .query_row(
            "SELECT c.task_number FROM landing_attempt a JOIN copy c ON c.id = a.copy_id
              WHERE c.project_id = ?1 AND a.owner = ?2 ORDER BY c.id LIMIT 1",
            params![project_id, gone.handle],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(number) = attempt {
        return Err(broken(format!(
            "@{}'s landing of T-{number} stopped and was not recovered: it was not settled",
            gone.handle
        )));
    }
    Ok(())
}

/// The checks of a removal before any inheritor is read: `left` is a coordinator still in
/// `project_id` (`unknown-participant`, `lead-removed`, `not-a-coordinator`), and not the last
/// (`last-coordinator`, in the contract's words). Its row.
pub(crate) fn require_removable(
    store: &Store,
    project_id: i64,
    left: i64,
) -> Result<ParticipantRow, LedgerError> {
    let gone = store.participant_row(left)?;
    if gone.project_id != project_id {
        return Err(LedgerError::refused_with(
            "unknown-participant",
            format!("no participant {left} in project {project_id}"),
            404,
        ));
    }
    if gone.left_at.is_some() {
        crate::model::require_active(&gone)?;
    }
    if !gone.seat().coordinates() {
        return Err(refused(
            "not-a-coordinator",
            format!("@{} is no coordinator in the project", gone.handle),
        ));
    }
    let others: i64 = store.db.query_row(
        &format!(
            "SELECT COUNT(*) FROM participant WHERE project_id = ?1 AND id != ?2
               AND left_at IS NULL AND role IN {}",
            cf_proto::coordinator_roles_sql!()
        ),
        params![project_id, left],
        |row| row.get(0),
    )?;
    if others == 0 {
        return Err(refused(
            "last-coordinator",
            "a project keeps one coordinator: add another first",
        ));
    }
    Ok(gone)
}

/// The refusal of an inheritor that is no other coordinator in the project, by its handle.
pub(crate) fn cannot_inherit(handle: &str) -> LedgerError {
    let named = if handle.starts_with("participant ") {
        handle.to_owned()
    } else {
        format!("@{handle}")
    };
    refused(
        "unknown-inheritor",
        format!("{named} can't inherit: it is no coordinator of this project"),
    )
}

/// How a question changed hands: what the summary names for its inheritor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// No window had it: it is addressed to the inheritor in place.
    Readdressed,
    /// Read and open: the inheritor answers it.
    ToAnswer,
    /// The one who left answered it, and its answer still stands on its way or at the gate.
    AnswerHeld,
    /// Closed with its window, its wait the inheritor's.
    Wait,
    /// The one who left paused its worker with words: the worker's answer is the inheritor's.
    Pause,
}

/// One question that changed hands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Passed {
    pub(crate) question: i64,
    pub(crate) to: i64,
    pub(crate) task: Option<i64>,
    pub(crate) way: Way,
}

/// What `left` holds now, before it is classified: a question put to it (or inherited by it),
/// or one it asked as a pause with words (or inherited as one).
struct Held {
    id: i64,
    /// The task it is held on: its binding's, else its topic's.
    task: Option<i64>,
    /// Whether `left` asks it (a pause) rather than answers it.
    asks: bool,
    hops: i64,
}

/// Every question `left` holds now (its own, and each it inherited): a row, or addressed again;
/// its reminders that no window had are cancelled and its cursors cleared, so the inheritor's
/// first reminder is a first one. No time of the one who left is written or cleared.
pub(crate) fn hand_questions(store: &mut Store, heirs: &Heirs) -> Result<Vec<Passed>, LedgerError> {
    let left = heirs.left.id;
    let held = held_by_left(store, heirs.project_id, left)?;
    let mut passed = Vec::new();
    for question in held {
        let task = question
            .task
            .map(|id| task_by_id(store, id))
            .transpose()?
            .flatten();
        let Some(way) = way_of(store, &question, task.as_ref(), left)? else {
            continue;
        };
        let to = heirs.of(store, task.as_ref())?;
        if way == Way::Readdressed {
            let Some(asked) = store.message(question.id)? else {
                continue;
            };
            let heir = store.participant_row(to)?;
            crate::holding::readdress_unexposed(store, &asked, &heir)?;
            // One that changed hands before (an answer declined at the gate gave it back
            // unseen): its chain goes on with it, so who holds it and where it is agree.
            if question.hops > 0 {
                add_hop(store, question.id, question.hops + 1, left, to)?;
            }
        } else {
            add_hop(store, question.id, question.hops + 1, left, to)?;
        }
        forget_reminders(store, heirs, question.id)?;
        passed.push(Passed {
            question: question.id,
            to,
            task: task.map(|task| task.number),
            way,
        });
    }
    Ok(passed)
}

/// What `left` holds now, oldest first: each question put to it (or inherited by it), and each
/// pause with words it asked (or inherited).
fn held_by_left(store: &Store, project_id: i64, left: i64) -> Result<Vec<Held>, LedgerError> {
    let task_of = crate::holding::task_for_question_sql("q");
    let held: Vec<Held> = store
        .db
        .prepare(&format!(
            "SELECT q.id, {task_of},
                    (SELECT COALESCE(MAX(hop), 0) FROM inherited i WHERE i.question_id = q.id),
                    CASE WHEN EXISTS (SELECT 1 FROM inherited i WHERE i.question_id = q.id)
                         THEN (SELECT i.left_id FROM inherited i WHERE i.question_id = q.id AND i.hop = 1)
                              = q.sender_id
                         ELSE q.sender_id = ?2 AND q.urgent = 1 END
             FROM message q JOIN participant s ON s.id = q.sender_id
             WHERE q.project_id = ?1 AND q.kind = 'question'
               AND ((NOT EXISTS (SELECT 1 FROM inherited i WHERE i.question_id = q.id)
                     AND ((q.recipient_id = ?2 AND s.role NOT IN {roles})
                          OR (q.sender_id = ?2 AND q.urgent = 1)))
                 OR (SELECT i.to_id FROM inherited i WHERE i.question_id = q.id
                     ORDER BY i.hop DESC LIMIT 1) = ?2)
             ORDER BY q.id",
            roles = cf_proto::non_member_roles_sql!()
        ))?
        .query_map(params![project_id, left], |row| {
            Ok(Held {
                id: row.get(0)?,
                task: row.get(1)?,
                hops: row.get(2)?,
                asks: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(held)
}

/// How many questions `left` holds now that a removal would hand on: what `hand_questions`
/// would pass, read only (the page's dialog, `Ledger::leaving`).
pub(crate) fn held_count(store: &Store, project_id: i64, left: i64) -> Result<u32, LedgerError> {
    let mut count = 0;
    for question in held_by_left(store, project_id, left)? {
        let task = question
            .task
            .map(|id| task_by_id(store, id))
            .transpose()?
            .flatten();
        if way_of(store, &question, task.as_ref(), left)?.is_some() {
            count += 1;
        }
    }
    Ok(count)
}

/// The question's next hop: from `left`, who held it, to `to`.
fn add_hop(store: &Store, question: i64, hop: i64, left: i64, to: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "INSERT INTO inherited (question_id, hop, left_id, to_id) VALUES (?1, ?2, ?3, ?4)",
        params![question, hop, left, to],
    )?;
    Ok(())
}

fn task_by_id(store: &Store, id: i64) -> Result<Option<TaskRow>, LedgerError> {
    let found: Option<(i64, i64)> = store
        .db
        .query_row(
            "SELECT project_id, number FROM task WHERE id = ? AND deleted_at IS NULL",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    found
        .map(|(project, number)| store.task_row(project, number))
        .transpose()
}

/// What a held question is to its inheritor, or none: a question that waits for nobody any
/// more (answered and the answer had, withdrawn, its task over) passes to nobody.
fn way_of(
    store: &Store,
    question: &Held,
    task: Option<&TaskRow>,
    left: i64,
) -> Result<Option<Way>, LedgerError> {
    let Some(asked) = store.message(question.id)? else {
        return Ok(None);
    };
    let over =
        task.is_some_and(|task| matches!(task.state.as_str(), "accepted" | "cancelled" | "failed"));
    // An answer of the one who held it that stands: on its way, or at the gate.
    let held_answer: bool = store
        .db
        .prepare(
            "SELECT 1 FROM message a WHERE a.reply_to = ?1 AND a.kind = 'answer'
               AND a.state IN ('queued', 'delivering', 'gated')",
        )?
        .exists([question.id])?;
    let had_answer: bool = store
        .db
        .prepare(
            "SELECT 1 FROM message a WHERE a.reply_to = ?1 AND a.kind = 'answer'
               AND a.state IN ('delivered', 'read')",
        )?
        .exists([question.id])?;
    if question.asks {
        // A pause with words: its worker's answer is the inheritor's, where the one who left
        // asked it on a task it requested. A removed chief's pause on a task the person gave
        // follows the task's decider (the person), and gets no row. An answer at the gate
        // still passes it: declined, the worker's next answer is the inheritor's.
        let requested = task.is_some_and(|task| task.requester_id == left);
        let live = matches!(
            asked.state.as_str(),
            "queued" | "gated" | "delivering" | "delivered" | "read"
        ) && task.is_some_and(|task| task.state == "paused");
        let on_its_way: bool = store
            .db
            .prepare(
                "SELECT 1 FROM message a WHERE a.reply_to = ?1 AND a.kind = 'answer'
                   AND a.state IN ('queued', 'delivering')",
            )?
            .exists([question.id])?;
        // An answer no window had is no answer on its way: it is addressed again to whoever
        // asks the pause now, so the pause passes with it (leads step 10b).
        let on_its_way = on_its_way && !answers_unseen(store, question.id)?;
        return Ok((question.hops > 0 || requested)
            .then_some(Way::Pause)
            .filter(|_| live && !had_answer && !on_its_way));
    }
    if over || had_answer {
        return Ok(None);
    }
    if held_answer {
        return Ok(Some(Way::AnswerHeld));
    }
    match asked.state.as_str() {
        "queued" | "gated" if unseen(store, &asked)? => Ok(Some(Way::Readdressed)),
        "queued" | "gated" | "delivering" | "delivered" | "read" => Ok(Some(Way::ToAnswer)),
        "cancelled" => {
            // Closed with its window: its wait, where it stands and the one who left requested
            // its task. A removed chief's wait on a task the person gave follows the person.
            let waits: bool = store
                .db
                .prepare(
                    "SELECT 1 FROM question_wait w JOIN question_binding b
                       ON b.question_id = w.question_id AND (b.closed = 2 OR w.goes_on = 1)
                     WHERE w.question_id = ?1",
                )?
                .exists([question.id])?;
            let requested = question.hops > 0 || task.is_some_and(|task| task.requester_id == left);
            Ok((waits && requested && !over).then_some(Way::Wait))
        }
        _ => Ok(None),
    }
}

/// Whether every answer to `question` that still stands is one no window has seen: queued, and
/// [`unseen`]. One at the gate or on its way into a window is not.
fn answers_unseen(store: &Store, question: i64) -> Result<bool, LedgerError> {
    let answers: Vec<i64> = store
        .db
        .prepare(
            "SELECT id FROM message WHERE reply_to = ?1 AND kind = 'answer'
               AND state IN ('queued', 'delivering', 'gated') ORDER BY id",
        )?
        .query_map([question], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in answers {
        match store.message(id)? {
            Some(answer) if answer.state == "queued" && unseen(store, &answer)? => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Whether no window has seen `message`: queued or at the gate, not claimed, not carried in
/// another's paste, its hand-over not begun, not read whole early, its question not read early.
pub(crate) fn unseen(store: &Store, message: &MessageView) -> Result<bool, LedgerError> {
    if !matches!(message.state.as_str(), "queued" | "gated")
        || message.receipt.get("readEarly").is_some()
    {
        return Ok(false);
    }
    let seen: bool = store
        .db
        .prepare(
            "SELECT 1 FROM message m WHERE m.id = ?1
               AND (m.claimed_at IS NOT NULL OR m.carried_by IS NOT NULL OR m.handed_at IS NOT NULL
                    OR EXISTS (SELECT 1 FROM question_reminder r
                               WHERE r.question_id = m.id AND r.first_read_at IS NOT NULL))",
        )?
        .exists([message.id])?;
    Ok(!seen)
}

/// The reminders of `question` queued for the one who left that no window had are cancelled,
/// and both cursors cleared: the inheritor's first reminder is a first one.
fn forget_reminders(store: &mut Store, heirs: &Heirs, question: i64) -> Result<(), LedgerError> {
    let pending: Vec<i64> = store
        .db
        .prepare(
            "SELECT m.id FROM message m
             WHERE m.recipient_id = ?2 AND m.state IN ('queued', 'gated') AND m.handed_at IS NULL
               AND m.claimed_at IS NULL
               AND (m.carried_by IS NULL OR EXISTS (SELECT 1 FROM message c WHERE c.id = m.carried_by
                      AND c.handed_at IS NULL AND c.claimed_at IS NULL))
               AND COALESCE(json_extract(m.receipt, '$.readEarly'), '') = ''
               AND m.id IN (SELECT reminder_id FROM question_reminder WHERE question_id = ?1
                            UNION SELECT reminder_id FROM question_wait WHERE question_id = ?1)",
        )?
        .query_map(params![question, heirs.left.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // Its own reminders, whatever task they are about: one about another owner's feature is
    // no copy of that feature's mail (`queue::withdraw` keeps those), and nobody else reads it.
    let why = crate::model::removed_words(&heirs.left);
    for id in pending {
        let cancelled = store.db.execute(
            "UPDATE message SET state = 'cancelled', reason = ?3
             WHERE id = ?1 AND recipient_id = ?2 AND state IN ('queued', 'gated')",
            params![id, heirs.left.id, why],
        )?;
        if cancelled > 0 {
            store.log(
                heirs.project_id,
                "delivery.cancelled",
                json!({ "message": id, "reason": why }),
            )?;
        }
    }
    store.db.execute(
        "UPDATE question_reminder SET reminder_id = NULL WHERE question_id = ?1",
        [question],
    )?;
    store.db.execute(
        "UPDATE question_wait SET reminder_id = NULL WHERE question_id = ?1",
        [question],
    )?;
    Ok(())
}

/// `note` is the one note that told `to` of `left`'s removal. Once a pair: a second link, or a
/// note that is not `to`'s, is an internal error.
pub(crate) fn link_summary(
    store: &Store,
    left: i64,
    to: i64,
    note: i64,
) -> Result<(), LedgerError> {
    let linked = store.db.execute(
        "UPDATE handover SET note_id = ?3 WHERE left_id = ?1 AND to_id = ?2 AND note_id IS NULL
           AND EXISTS (SELECT 1 FROM message n WHERE n.id = ?3 AND n.recipient_id = ?2
                         AND n.kind = 'note')",
        params![left, to, note],
    )?;
    if linked != 1 {
        return Err(broken(format!(
            "m-{note} cannot tell participant {to} of participant {left}'s removal"
        )));
    }
    Ok(())
}

/// A whole read of a summary by its recipient while its paste was on its way: its
/// `first_read_at`, once.
pub(crate) fn summary_received(store: &Store, note: i64, at: &str) -> Result<(), LedgerError> {
    store.db.execute(
        "UPDATE handover SET first_read_at = ?2 WHERE note_id = ?1 AND first_read_at IS NULL",
        params![note, at],
    )?;
    Ok(())
}

/// The last step of a removal's write: `left_at`; a chief's handle given back (`chief-N`); the
/// one who left's own unseen summaries cancelled; `coordinator.removed`, with ids.
pub(crate) fn retire(store: &mut Store, heirs: &Heirs) -> Result<(), LedgerError> {
    let left = &heirs.left;
    let at = store.at();
    if left.seat().is_chief() {
        let handle = crate::leads::retired_chief_handle(&store.db, heirs.project_id)?;
        store.db.execute(
            "UPDATE participant SET left_at = ?2, handle = ?3 WHERE id = ?1",
            params![left.id, at, handle],
        )?;
    } else {
        store.db.execute(
            "UPDATE participant SET left_at = ?2 WHERE id = ?1",
            params![left.id, at],
        )?;
    }
    let summaries: Vec<i64> = store
        .db
        .prepare(
            "SELECT n.id FROM handover h JOIN message n ON n.id = h.note_id
             WHERE h.to_id = ?1 AND n.state IN ('queued', 'gated') AND n.handed_at IS NULL
               AND n.claimed_at IS NULL AND n.carried_by IS NULL
               AND COALESCE(json_extract(n.receipt, '$.readEarly'), '') = ''",
        )?
        .query_map([left.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    crate::messages::withdraw_each(
        store,
        heirs.project_id,
        &summaries,
        &crate::model::removed_words(left),
    )?;
    store.log(
        heirs.project_id,
        "coordinator.removed",
        json!({ "participant": left.id, "handle": left.handle, "inheritors": heirs.all(), "rest": heirs.rest }),
    )?;
    Ok(())
}

/// SQL for the id of whoever a question's chain of `inherited` rows ends at, for the question
/// row `alias`; NULL where it has none.
fn last_heir_sql(alias: &str) -> String {
    format!(
        "(SELECT i.to_id FROM inherited i WHERE i.question_id = {alias}.id ORDER BY i.hop DESC LIMIT 1)"
    )
}

/// SQL for the holder's id of the question row `alias` (who answers it now): the last hop's
/// inheritor where its holder changed with a removal, else the one it was put to.
pub(crate) fn holder_sql(alias: &str) -> String {
    format!("COALESCE({}, {alias}.recipient_id)", last_heir_sql(alias))
}

/// SQL for when the holder of the question row `alias` had its summary, the clock of an
/// inherited question: the first whole read of the last hop's note, else its delivery. NULL
/// where the question has no row, and where the inheritor has not had its summary yet.
pub(crate) fn summary_clock_sql(alias: &str) -> String {
    format!(
        "(SELECT coalesce(h.first_read_at, n.delivered_at) FROM inherited i
           JOIN handover h ON h.left_id = i.left_id AND h.to_id = i.to_id
           LEFT JOIN message n ON n.id = h.note_id AND n.state IN ('delivered', 'read')
          WHERE i.question_id = {alias}.id ORDER BY i.hop DESC LIMIT 1)"
    )
}

/// SQL for the place in the message order of the handover of the last hop of the question row
/// `alias`, NULL where it has none.
pub(crate) fn handover_after_sql(alias: &str) -> String {
    format!(
        "(SELECT h.after_id FROM inherited i
           JOIN handover h ON h.left_id = i.left_id AND h.to_id = i.to_id
          WHERE i.question_id = {alias}.id ORDER BY i.hop DESC LIMIT 1)"
    )
}

/// The last hop of `question`'s chain: who it left first, and who holds it now.
fn chain(store: &Store, question: i64) -> Result<Option<(i64, i64)>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT (SELECT left_id FROM inherited WHERE question_id = ?1 AND hop = 1),
                    (SELECT to_id FROM inherited WHERE question_id = ?1 ORDER BY hop DESC LIMIT 1)
             WHERE EXISTS (SELECT 1 FROM inherited WHERE question_id = ?1)",
            [question],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Who answers `question` now, and who its answer goes back to when it cannot reach its
/// window: the last hop's inheritor where it has a chain, else the one it was put to, each
/// followed by [`crate::actor::heir_of`] where it has left.
pub(crate) fn holder_of(
    store: &Store,
    question: &MessageView,
) -> Result<ParticipantRow, LedgerError> {
    let party = match chain(store, question.id)? {
        Some((first, last)) if first != asker_id(store, question)? => last,
        _ => question.recipient_id,
    };
    crate::actor::heir_of(store, &store.participant_row(party)?)
}

/// Who may answer `question` now: the last hop's inheritor where its holder changed with a
/// removal, else the one it was put to. No fallback past a hop: mail a removal did not hand on
/// (a named exchange between coordinators) is history, and its addressee's heir answers nothing.
/// The one fallback is a member's question put to a coordinator that left before step 10 (no
/// `handover` row at all): the chief answers it, or the person where there is none, as before.
pub(crate) fn answerer_id(store: &Store, question: &MessageView) -> Result<i64, LedgerError> {
    let asker = asker_id(store, question)?;
    if let Some((first, last)) = chain(store, question.id)? {
        if first != asker {
            return Ok(last);
        }
    }
    let put_to = store.participant_row(question.recipient_id)?;
    if put_to.left_at.is_some()
        && put_to.seat().coordinates()
        && rest_of(store, put_to.id)?.is_none()
        && store
            .participant_row(asker)
            .ok()
            .is_some_and(|row| row.seat().is_member())
    {
        return Ok(crate::actor::chief_or_human(store, put_to.project_id)?.id);
    }
    Ok(question.recipient_id)
}

/// Who a pause's answer goes to now: the last hop's inheritor where the asker's hold changed
/// with a removal; else the asker while it is in the project; a coordinator that left with no
/// row for it, the task's decider of the day.
pub(crate) fn asker_of(
    store: &Store,
    question: &MessageView,
) -> Result<ParticipantRow, LedgerError> {
    let asker = asker_id(store, question)?;
    if let Some((first, last)) = chain(store, question.id)? {
        if first == asker {
            return crate::actor::heir_of(store, &store.participant_row(last)?);
        }
    }
    let row = store.participant_row(asker)?;
    if row.left_at.is_none() || !row.seat().coordinates() {
        return Ok(row);
    }
    match crate::holding::task_of_question(store, question.id)?
        .or(crate::messages::message_task(store, question.id)?)
    {
        Some(task) => crate::actor::decider_of(store, &task),
        None => crate::actor::heir_of(store, &row),
    }
}

fn asker_id(store: &Store, question: &MessageView) -> Result<i64, LedgerError> {
    let sender: Option<i64> = store.db.query_row(
        "SELECT sender_id FROM message WHERE id = ?",
        [question.id],
        |row| row.get(0),
    )?;
    Ok(sender.unwrap_or_default())
}

/// Whether `who` held `question` at some hop: the proof an answer's author needs after its
/// author left in turn.
pub(crate) fn held_by(store: &Store, question: i64, who: i64) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT 1 FROM inherited WHERE question_id = ?1 AND to_id = ?2")?
        .exists(params![question, who])?)
}

/// The next coordinator of `gone`'s `rest = 1` row, or none where `gone` left with no
/// handover at all (a departure written before step 10). Rows and none with `rest = 1` is an
/// internal error.
pub(crate) fn rest_of(store: &Store, gone: i64) -> Result<Option<i64>, LedgerError> {
    let rows: Vec<(i64, i64)> = store
        .db
        .prepare("SELECT to_id, rest FROM handover WHERE left_id = ?")?
        .query_map([gone], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    rows.iter()
        .find(|(_, rest)| *rest == 1)
        .map(|(to, _)| Some(*to))
        .ok_or_else(|| broken(format!("participant {gone}'s handover names no rest")))
}

/// Who `gone`, a coordinator that left, handed what comes late to: its `rest` row's
/// inheritor, followed to the first one still in the project. None where `gone` left before
/// step 10 (no row). A walk longer than the project has coordinators is an internal error.
pub(crate) fn rest_heir(store: &Store, gone: &ParticipantRow) -> Result<Option<i64>, LedgerError> {
    let bound: i64 = store.db.query_row(
        &format!(
            "SELECT COUNT(*) FROM participant WHERE project_id = ? AND role IN {}",
            cf_proto::coordinator_roles_sql!()
        ),
        [gone.project_id],
        |row| row.get(0),
    )?;
    let Some(mut at) = rest_of(store, gone.id)? else {
        return Ok(None);
    };
    for _ in 0..bound {
        let row = store.participant_row(at)?;
        if row.project_id != gone.project_id {
            return Err(broken(format!(
                "participant {}'s handover leaves the project",
                gone.id
            )));
        }
        if row.left_at.is_none() {
            return Ok(Some(at));
        }
        match rest_of(store, at)? {
            Some(next) => at = next,
            // An inheritor that left before step 10: the chief or the person, as for it.
            None => return Ok(None),
        }
    }
    Err(broken(format!(
        "participant {}'s handover goes round in a circle",
        gone.id
    )))
}

/// Where a removal that told `heir` stands, for its role news (10c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryState {
    /// Queued or on its way.
    Pending,
    /// Had: delivered, read, or read whole while its paste was on its way.
    Received,
    /// Failed, cancelled, or gone.
    Lost,
}

/// One removal that told `heir`: who left, its handle then, whether it was the chief.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryOf {
    pub left: i64,
    pub handle: String,
    pub was_chief: bool,
    pub state: SummaryState,
}

/// Each removal that told `heir`, in the order they were written, each with the handle its
/// removal wrote (a removed chief's archive handle `chief-N` came after it).
pub(crate) fn summaries_for(store: &Store, heir: i64) -> Result<Vec<SummaryOf>, LedgerError> {
    let project = store.participant_row(heir)?.project_id;
    let rows: Vec<(i64, Option<String>, Option<String>)> = store
        .db
        .prepare(
            "SELECT h.left_id, n.state, h.first_read_at FROM handover h
             LEFT JOIN message n ON n.id = h.note_id
             WHERE h.to_id = ?1 ORDER BY h.after_id, h.left_id",
        )?
        .query_map([heir], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(left, state, early)| {
            let row = store.participant_row(left)?;
            let state = match (state.as_deref(), early) {
                (_, Some(_)) | (Some("delivered" | "read"), _) => SummaryState::Received,
                (Some("queued" | "gated" | "delivering"), _) => SummaryState::Pending,
                _ => SummaryState::Lost,
            };
            // Its handle then, as its removal wrote it: a chief's is `chief-N` only since.
            let then: Option<String> = store
                .db
                .query_row(
                    "SELECT json_extract(data, '$.handle') FROM event
                      WHERE project_id = ?2 AND kind = 'coordinator.removed'
                        AND json_extract(data, '$.participant') = ?1
                      ORDER BY id DESC LIMIT 1",
                    params![left, project],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            Ok(SummaryOf {
                left,
                was_chief: row.seat().is_chief(),
                handle: then.unwrap_or(row.handle),
                state,
            })
        })
        .collect()
}
