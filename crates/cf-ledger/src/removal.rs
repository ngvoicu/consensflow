//! Removing a coordinator (leads step 10b, design `leads-removal-handover` section 6, leads
//! section 7): the work, the mail and one summary for each inheritor, in the one write that
//! `handover.rs` opens with the questions and closes with the retirement. Nothing here writes
//! `handover` or `inherited`: those are `handover.rs`'s alone (`tests/handover_writers.rs`).
//!
//! The write, in this order (a refusal anywhere leaves nothing):
//! 1. `handover::open`: the checks, then the `handover` rows;
//! 2. `handover::hand_questions`: the questions, before any task row changes (a pause or a wait
//!    is passed on where its task is still the one who left's);
//! 3. the work, sorted before it moves, then the mail no window saw: mail between coordinators
//!    cancelled, a landing at the gate withdrawn, the rest addressed again to who holds its
//!    task now;
//! 4. one summary note for each inheritor, linked to its handover;
//! 5. `handover::retire`.
//!
//! Who is who is read by ids and seats only: an inheritor named by its handle is read once, as
//! the present participant of that handle, and never again by a handle.

use std::collections::BTreeMap;

use cf_proto::ledger::{MessageView, ParticipantView, TaskView};
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::handover::{Heirs, Passed, Way};
use crate::model::LedgerError;
use crate::store::Store;
use crate::views::{ParticipantRow, TaskRow};

/// Who inherits: each feature of the one removed by its number, to a coordinator's handle, and
/// the rest. A line left out takes the default: the chief where there is one, else the lead with
/// the lowest id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Handover {
    pub features: Vec<(i64, String)>,
    pub rest: Option<String>,
}

/// What a removal of a coordinator would hand over, read only, for the page's dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaving {
    /// Each feature it owns that is not final: each needs an inheritor.
    pub features: Vec<TaskView>,
    /// The tasks it requested that are not final, features and own steps aside.
    pub tasks: u32,
    pub own_steps: u32,
    /// The questions it holds that would change hands.
    pub questions: u32,
    /// The results it has to decide.
    pub to_decide: u32,
    /// The handle a line left out goes to.
    pub default: String,
}

/// What a removal did: who left, as it left; what moved; one summary for each inheritor.
#[derive(Debug, Clone, PartialEq)]
pub struct Removed {
    pub who: ParticipantView,
    pub features: Vec<TaskView>,
    pub moved: Vec<TaskView>,
    pub own_steps: Vec<TaskView>,
    pub readdressed: Vec<MessageView>,
    pub to_answer: Vec<MessageView>,
    pub notes: Vec<MessageView>,
}

/// The most numbers one line of a summary names; the rest are counted.
const LINE_MOST: usize = 50;

/// The task states a removal leaves as they are: nothing is decided on them any more.
const FINAL: &str = "('accepted', 'cancelled')";

/// What `who`'s removal would hand over. Refused as the removal is.
pub(crate) fn leaving(store: &Store, project: i64, who: i64) -> Result<Leaving, LedgerError> {
    let left = crate::handover::require_removable(store, project, who)?;
    let features = owned_features(store, project, left.id)?
        .into_iter()
        .map(|id| crate::tasks::task_by_id(store, id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut tasks = 0;
    let mut own_steps = 0;
    for task in requested(store, project, left.id)? {
        if crate::features::is_feature(store, task.id)? {
            continue;
        }
        if task.assignee_id == Some(left.id) {
            own_steps += 1;
        } else {
            tasks += 1;
        }
    }
    let to_decide: u32 = store.db.query_row(
        "SELECT COUNT(*) FROM task WHERE project_id = ?1 AND requester_id = ?2
           AND assignee_id IS NOT ?2 AND state = 'done' AND deleted_at IS NULL",
        params![project, left.id],
        |row| row.get(0),
    )?;
    Ok(Leaving {
        features,
        tasks,
        own_steps,
        questions: crate::handover::held_count(store, project, left.id)?,
        to_decide,
        default: store
            .participant_row(default_heir(store, project, left.id)?)?
            .handle,
    })
}

/// How a task of the one who left moves, sorted before anything moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    /// A feature it owns: its owner becomes the inheritor (and its requester, where it was).
    Feature,
    /// A task it requested: its requester becomes the inheritor.
    Requested,
    /// Its own step: the inheritor's own step, open again where it was at work.
    OwnStep,
    /// A task given to it that is no own step (the person's to the chief): the inheritor's
    /// window takes it, open again where it was at work.
    Assigned,
}

struct Moving {
    task: TaskRow,
    how: Move,
    to: i64,
}

/// Removes `who` from `project` in one write; see the module's order.
pub(crate) fn remove_coordinator(
    store: &mut Store,
    project: i64,
    who: i64,
    handover: &Handover,
) -> Result<Removed, LedgerError> {
    store.write(|store| {
        let left = crate::handover::require_removable(store, project, who)?;
        let default = default_heir(store, project, left.id)?;
        let rest = match &handover.rest {
            Some(handle) => inheritor(store, project, left.id, handle)?,
            None => default,
        };
        let owned = owned_features(store, project, left.id)?;
        let mut lines: BTreeMap<i64, i64> = BTreeMap::new();
        for (number, handle) in &handover.features {
            let feature = feature_of(store, project, *number, &owned, &left)?;
            if lines.contains_key(&feature) {
                return Err(not_its_feature(format!("T-{number} is named twice")));
            }
            let to = inheritor(store, project, left.id, handle)?;
            lines.insert(feature, to);
        }
        for feature in &owned {
            lines.entry(*feature).or_insert(default);
        }
        let features: Vec<(i64, i64)> = lines.into_iter().collect();

        // 1 and 2: the checks and the rows, then the questions, before any task moves.
        let heirs = crate::handover::open(store, project, left.id, &features, rest)?;
        let passed = crate::handover::hand_questions(store, &heirs)?;

        // 3: the work, sorted, then moved; then the mail no window saw.
        let moving = sort_work(store, &heirs)?;
        let mut withdrawn = Vec::new();
        for landing in held_landings(store, left.id)? {
            cancel(
                store,
                project,
                landing.0,
                &crate::model::removed_words(&left),
            )?;
            withdrawn.push(landing.1);
        }
        cancel_coordinator_mail(store, &heirs)?;
        for one in &moving {
            move_task(store, &heirs, one)?;
        }
        let readdressed = readdress_mail(store, &heirs, &moving)?;
        crate::tasks::release_ready(store, project)?;

        // 4: one summary for each inheritor, with the coordinators as they are after the write.
        let mut notes = Vec::new();
        for to in heirs.all() {
            let body = summary(
                store,
                &heirs,
                to,
                &passed,
                &moving,
                &readdressed,
                &withdrawn,
            )?;
            let note = crate::queue::queue(
                store,
                project,
                &crate::queue::Queued {
                    to,
                    kind: "note",
                    body: &body,
                    ..crate::queue::Queued::default()
                },
            )?;
            crate::handover::link_summary(store, left.id, to, note)?;
            notes.push(note);
        }

        // 5: the retirement.
        crate::handover::retire(store, &heirs)?;

        let view = |store: &Store, how: Move| -> Result<Vec<TaskView>, LedgerError> {
            moving
                .iter()
                .filter(|one| one.how == how)
                .map(|one| crate::tasks::task_by_id(store, one.task.id))
                .collect()
        };
        let messages = |store: &Store, ids: &[i64]| -> Result<Vec<MessageView>, LedgerError> {
            ids.iter()
                .filter_map(|id| store.message(*id).transpose())
                .collect()
        };
        let mut readdressed_ids: Vec<i64> = passed
            .iter()
            .filter(|p| p.way == Way::Readdressed)
            .map(|p| p.question)
            .collect();
        readdressed_ids.extend(readdressed.iter().map(|(id, _)| *id));
        let to_answer: Vec<i64> = passed
            .iter()
            .filter(|p| p.way != Way::Readdressed)
            .map(|p| p.question)
            .collect();
        let mut moved = view(store, Move::Requested)?;
        moved.extend(view(store, Move::Assigned)?);
        Ok(Removed {
            who: crate::views::participant_view(&store.participant_row(left.id)?)?,
            features: view(store, Move::Feature)?,
            moved,
            own_steps: view(store, Move::OwnStep)?,
            readdressed: messages(store, &readdressed_ids)?,
            to_answer: messages(store, &to_answer)?,
            notes: messages(store, &notes)?,
        })
    })
}

/// The inheritor of a line left out: the chief where there is one still in the project, else
/// the lead with the lowest id; never the one who leaves.
fn default_heir(store: &Store, project: i64, left: i64) -> Result<i64, LedgerError> {
    let chief: Option<i64> = store
        .db
        .query_row(
            &format!(
                "SELECT id FROM participant WHERE project_id = ?1 AND id != ?2
                   AND left_at IS NULL AND role IN {} ORDER BY id LIMIT 1",
                cf_proto::chief_roles_sql!()
            ),
            params![project, left],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(chief) = chief {
        return Ok(chief);
    }
    store
        .db
        .query_row(
            &format!(
                "SELECT id FROM participant WHERE project_id = ?1 AND id != ?2
                   AND left_at IS NULL AND role IN {} ORDER BY id LIMIT 1",
                cf_proto::coordinator_roles_sql!()
            ),
            params![project, left],
            |row| row.get(0),
        )
        .optional()?
        // `require_removable` refused the last coordinator before this is asked.
        .ok_or_else(|| {
            LedgerError::refused_with(
                "handover-broken",
                format!("participant {left} would leave project {project} with no coordinator"),
                500,
            )
        })
}

/// The coordinator `handle` names, read once: one still in the project, not the one who leaves.
fn inheritor(store: &Store, project: i64, left: i64, handle: &str) -> Result<i64, LedgerError> {
    let row = store.retained_participant_by_handle(project, handle).ok();
    match row {
        Some(row) if row.id != left && row.left_at.is_none() && row.seat().coordinates() => {
            Ok(row.id)
        }
        _ => Err(crate::handover::cannot_inherit(handle)),
    }
}

fn not_its_feature(words: String) -> LedgerError {
    LedgerError::refused_with("not-its-feature", words, 409)
}

/// The id of feature `number`, one of `owned`, or `not-its-feature`.
fn feature_of(
    store: &Store,
    project: i64,
    number: i64,
    owned: &[i64],
    left: &ParticipantRow,
) -> Result<i64, LedgerError> {
    let id: Option<i64> = store
        .db
        .query_row(
            "SELECT id FROM task WHERE project_id = ? AND number = ? AND deleted_at IS NULL",
            params![project, number],
            |row| row.get(0),
        )
        .optional()?;
    id.filter(|id| owned.contains(id))
        .ok_or_else(|| not_its_feature(format!("T-{number} is no feature of @{}'s", left.handle)))
}

/// The features `left` owns that are not final, by id, oldest first.
fn owned_features(store: &Store, project: i64, left: i64) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "SELECT t.id FROM feature f JOIN task t ON t.id = f.task_id
             WHERE t.project_id = ?1 AND t.assignee_id = ?2 AND t.deleted_at IS NULL
               AND t.state NOT IN {FINAL} ORDER BY t.id"
        ))?
        .query_map(params![project, left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The tasks `left` requested that are not final and still on the board, oldest first.
fn requested(store: &Store, project: i64, left: i64) -> Result<Vec<TaskRow>, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "SELECT * FROM task WHERE project_id = ?1 AND requester_id = ?2
               AND deleted_at IS NULL AND state NOT IN {FINAL} ORDER BY id"
        ))?
        .query_map(params![project, left], TaskRow::read)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every task of `left`'s that moves, and to whom: sorted before anything moves, as an own step
/// is known by its requester being its assignee, which the move itself undoes. A feature it
/// handed to another coordinator stays: its overseer is read again.
fn sort_work(store: &Store, heirs: &Heirs) -> Result<Vec<Moving>, LedgerError> {
    let left = heirs.left.id;
    let mut moving = Vec::new();
    for (feature, to) in &heirs.features {
        let task = crate::tasks::task_row_by_id(store, *feature)?;
        moving.push(Moving {
            task,
            how: Move::Feature,
            to: *to,
        });
    }
    for task in requested(store, heirs.project_id, left)? {
        if crate::features::is_feature(store, task.id)? {
            continue;
        }
        let how = if task.assignee_id == Some(left) {
            Move::OwnStep
        } else {
            Move::Requested
        };
        let to = heirs.of(store, Some(&task))?;
        moving.push(Moving { task, how, to });
    }
    let given: Vec<TaskRow> = store
        .db
        .prepare(&format!(
            "SELECT * FROM task WHERE project_id = ?1 AND assignee_id = ?2 AND requester_id != ?2
               AND deleted_at IS NULL AND state NOT IN {FINAL}
               AND NOT EXISTS (SELECT 1 FROM feature f WHERE f.task_id = task.id) ORDER BY id"
        ))?
        .query_map(params![heirs.project_id, left], TaskRow::read)?
        .collect::<rusqlite::Result<_>>()?;
    for task in given {
        let to = heirs.of(store, Some(&task))?;
        moving.push(Moving {
            task,
            how: Move::Assigned,
            to,
        });
    }
    Ok(moving)
}

/// One task moves, by the removal's own transition: who holds it changes, `added_by` keeps who
/// wrote it first, a feature's look is cleared (its inheritor looks itself before it lands), its
/// copy, branch, landings and checks stay; an own step or a task given to the one who left that
/// was at work is open again, and its brief comes to the inheritor when its needs are met.
fn move_task(store: &mut Store, heirs: &Heirs, one: &Moving) -> Result<(), LedgerError> {
    let left = heirs.left.id;
    let at = store.at();
    let task = &one.task;
    let requested = task.requester_id == left;
    match one.how {
        Move::Feature => {
            store.db.execute(
                "UPDATE task SET assignee_id = ?2,
                        requester_id = CASE WHEN requester_id = ?3 THEN ?2 ELSE requester_id END,
                        added_by_id = CASE WHEN requester_id = ?3 THEN COALESCE(added_by_id, ?3)
                                           ELSE added_by_id END,
                        updated_at = ?4
                  WHERE id = ?1",
                params![task.id, one.to, left, at],
            )?;
            store.db.execute(
                "UPDATE feature SET looked_head = NULL, looked_target = NULL, looked_branch = NULL,
                        looked_at = NULL WHERE task_id = ?",
                [task.id],
            )?;
        }
        Move::Requested => {
            store.db.execute(
                "UPDATE task SET requester_id = ?2, added_by_id = COALESCE(added_by_id, ?3),
                        updated_at = ?4 WHERE id = ?1",
                params![task.id, one.to, left, at],
            )?;
        }
        Move::OwnStep | Move::Assigned => {
            let again = matches!(task.state.as_str(), "queued" | "working" | "waiting");
            store.db.execute(
                "UPDATE task SET assignee_id = ?2,
                        requester_id = CASE WHEN requester_id = ?3 THEN ?2 ELSE requester_id END,
                        added_by_id = CASE WHEN requester_id = ?3 THEN COALESCE(added_by_id, ?3)
                                           ELSE added_by_id END,
                        state = CASE WHEN ?5 THEN 'open' ELSE state END,
                        updated_at = ?4
                  WHERE id = ?1",
                params![task.id, one.to, left, at, again],
            )?;
            // Its brief no window had goes no further: the inheritor's comes when its needs
            // are met. One a window had stays as it was read.
            let briefs: Vec<i64> = store
                .db
                .prepare(
                    "SELECT id FROM message WHERE task_id = ?1 AND recipient_id = ?2
                       AND kind = 'task' AND state IN ('queued', 'gated') ORDER BY id",
                )?
                .query_map(params![task.id, left], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for brief in briefs {
                if let Some(message) = store.message(brief)? {
                    if crate::handover::unseen(store, &message)? {
                        cancel(
                            store,
                            heirs.project_id,
                            brief,
                            &crate::model::removed_words(&heirs.left),
                        )?;
                    }
                }
            }
            if again {
                store.log(
                    heirs.project_id,
                    "task.state",
                    json!({ "task": task.number, "from": task.state, "to": "open" }),
                )?;
            }
        }
    }
    store.log(
        heirs.project_id,
        "task.inherited",
        json!({
            "task": task.number,
            "from": left,
            "to": one.to,
            "owner": one.how != Move::Requested,
            "requester": requested,
        }),
    )?;
    Ok(())
}

/// A message withdrawn in `reason`'s words.
fn cancel(store: &mut Store, project: i64, id: i64, reason: &str) -> Result<(), LedgerError> {
    let changed = store.db.execute(
        "UPDATE message SET state = 'cancelled', reason = ?2
          WHERE id = ?1 AND state IN ('queued', 'gated')",
        params![id, reason],
    )?;
    if changed > 0 {
        store.log(
            project,
            "message.cancelled",
            json!({ "message": id, "reason": reason }),
        )?;
    }
    Ok(())
}

/// Each landing of `left`'s that waits at the gate: its held note, and its feature's number.
fn held_landings(store: &Store, left: i64) -> Result<Vec<(i64, i64)>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT m.id, t.number FROM message m JOIN task t ON t.id = m.task_id
              WHERE m.recipient_id = ?1 AND m.sender_id = ?1 AND m.kind = 'note'
                AND m.state = 'gated' AND m.reason = ?2 ORDER BY m.id",
        )?
        .query_map(params![left, crate::copies::LANDING], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Named mail between the one who left and another coordinator (a note, a question, an answer,
/// with no task), that no window saw: cancelled in the words of its removal. Seen, it stays as
/// history; an answer to it is refused in those words, as its asker or answerer left.
fn cancel_coordinator_mail(store: &mut Store, heirs: &Heirs) -> Result<(), LedgerError> {
    let left = heirs.left.id;
    let ids: Vec<i64> = store
        .db
        .prepare(&format!(
            "SELECT m.id FROM message m
               JOIN participant s ON s.id = m.sender_id
               JOIN participant r ON r.id = m.recipient_id
              WHERE m.project_id = ?1 AND (m.sender_id = ?2 OR m.recipient_id = ?2)
                AND m.sender_id != m.recipient_id AND m.task_id IS NULL
                AND m.kind IN ('note', 'question', 'answer')
                AND s.role IN {roles} AND r.role IN {roles}
                AND m.state IN ('queued', 'gated') ORDER BY m.id",
            roles = cf_proto::coordinator_roles_sql!()
        ))?
        .query_map(params![heirs.project_id, left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let why = crate::model::removed_words(&heirs.left);
    for id in ids {
        let Some(message) = store.message(id)? else {
            continue;
        };
        if crate::handover::unseen(store, &message)? {
            cancel(store, heirs.project_id, id, &why)?;
        }
    }
    Ok(())
}

/// A message for the one who left: its id, task, role text, question, and whether it is the
/// summary of an earlier removal.
type ForLeft = (i64, Option<i64>, Option<String>, Option<i64>, bool);

/// Every other message for `left` that no window saw is addressed again, in place, to who holds
/// it now: its task's inheritor where its task moved; the pause's inheritor for an answer to a
/// pause it handed on; who the standing rules name after the write where its task did not move
/// (its decider, or a feature's overseer); the rest's inheritor where it has no task. Its own
/// role news, and a summary of an earlier removal, are not: they are its own (`retire` cancels
/// the summary). A message carried by another follows its carrier. The ids and their new
/// recipients.
fn readdress_mail(
    store: &mut Store,
    heirs: &Heirs,
    moving: &[Moving],
) -> Result<Vec<(i64, i64)>, LedgerError> {
    let left = heirs.left.id;
    let rows: Vec<ForLeft> = store
        .db
        .prepare(
            "SELECT m.id, m.task_id, m.role_text, m.reply_to,
                    EXISTS (SELECT 1 FROM handover h WHERE h.note_id = m.id)
               FROM message m
              WHERE m.recipient_id = ?1 AND m.state IN ('queued', 'gated')
                AND m.carried_by IS NULL AND m.kind != 'question' ORDER BY m.id",
        )?
        .query_map([left], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let why = crate::model::removed_words(&heirs.left);
    let mut readdressed = Vec::new();
    for (id, task, role_text, reply_to, summary) in rows {
        if summary {
            continue;
        }
        let Some(message) = store.message(id)? else {
            continue;
        };
        if !crate::handover::unseen(store, &message)? {
            continue;
        }
        if role_text.is_some() {
            cancel(store, heirs.project_id, id, &why)?;
            continue;
        }
        let to = match addressee_now(store, heirs, moving, &message, task, reply_to)? {
            Some(to) => to,
            None => continue,
        };
        let row = store.participant_row(to)?;
        crate::holding::readdress_unexposed(store, &message, &row)?;
        store.db.execute(
            "UPDATE message SET recipient_id = ?2 WHERE carried_by = ?1 AND recipient_id = ?3",
            params![id, to, left],
        )?;
        readdressed.push((id, to));
    }
    Ok(readdressed)
}

/// Who `message`, for the one who left, is for after the write; none where it goes nowhere.
fn addressee_now(
    store: &Store,
    heirs: &Heirs,
    moving: &[Moving],
    message: &MessageView,
    task: Option<i64>,
    reply_to: Option<i64>,
) -> Result<Option<i64>, LedgerError> {
    // An answer to a pause handed on goes to whoever asks it now.
    if message.kind == "answer" {
        if let Some(question) = reply_to.map(|id| store.message(id)).transpose()?.flatten() {
            let mut handed = false;
            for heir in heirs.all() {
                handed = handed || crate::handover::held_by(store, question.id, heir)?;
            }
            if question.urgent && handed {
                return Ok(Some(crate::handover::asker_of(store, &question)?.id));
            }
        }
    }
    let Some(task) = task else {
        return Ok(Some(heirs.rest));
    };
    if let Some(one) = moving.iter().find(|one| one.task.id == task) {
        return Ok(Some(one.to));
    }
    let row = crate::tasks::task_row_by_id(store, task)?;
    let feature = crate::features::is_feature(store, row.id)?;
    if feature && row.assignee_id != Some(heirs.left.id) {
        return Ok(Some(overseer_after(store, heirs, &row)?));
    }
    Ok(Some(decider_after(store, heirs, &row)?))
}

/// The chief still in the project after the write, if any: not the one who leaves.
fn chief_after(store: &Store, heirs: &Heirs) -> Result<Option<i64>, LedgerError> {
    Ok(store
        .db
        .query_row(
            &format!(
                "SELECT id FROM participant WHERE project_id = ?1 AND id != ?2
                   AND left_at IS NULL AND role IN {} ORDER BY id DESC LIMIT 1",
                cf_proto::chief_roles_sql!()
            ),
            params![heirs.project_id, heirs.left.id],
            |row| row.get(0),
        )
        .optional()?)
}

fn human(store: &Store, project: i64) -> Result<i64, LedgerError> {
    let human: i64 = store.db.query_row(
        "SELECT id FROM participant WHERE project_id = ? AND role = 'human' ORDER BY id LIMIT 1",
        [project],
        |row| row.get(0),
    )?;
    Ok(human)
}

/// `actor::decider_of` as it reads after the write: the one who leaves decides nothing.
fn decider_after(store: &Store, heirs: &Heirs, task: &TaskRow) -> Result<i64, LedgerError> {
    let requester = store.participant_row(task.requester_id)?;
    if requester.seat().coordinates()
        && requester.left_at.is_none()
        && requester.id != heirs.left.id
    {
        return Ok(requester.id);
    }
    match chief_after(store, heirs)? {
        Some(chief) => Ok(chief),
        None => human(store, heirs.project_id),
    }
}

/// `actor::overseer_of` as it reads after the write.
fn overseer_after(store: &Store, heirs: &Heirs, feature: &TaskRow) -> Result<i64, LedgerError> {
    match chief_after(store, heirs)? {
        Some(chief) if Some(chief) != feature.assignee_id => Ok(chief),
        _ => human(store, heirs.project_id),
    }
}

/// `items` named in a line of at most [`LINE_MOST`], then how many more.
fn listed(items: &[String]) -> String {
    let mut line = items
        .iter()
        .take(LINE_MOST)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > LINE_MOST {
        line.push_str(&format!(" and {} more", items.len() - LINE_MOST));
    }
    line
}

/// How a task is named to `to`: its number, and its title where `to` may read its brief. A
/// brief still held for its author (at the gate, or for the Resume) is named by number only.
fn named(store: &Store, task: &TaskRow, to: &ParticipantRow) -> Result<String, LedgerError> {
    let held = crate::features::any_brief_held(store, task)?;
    if held && !crate::actor::sees_brief(store, task, crate::actor::Actor::Window(to))? {
        return Ok(format!("T-{}", task.number));
    }
    Ok(format!("T-{} {}", task.number, task.title))
}

/// The one note that tells `to` what it inherits from the removal: who was removed and what it
/// led; by number, the features now its own with each one's folder and branch, the tasks now its
/// own by state, its own steps, the questions to answer and the pauses to end, what was
/// addressed to it, the landing withdrawn; and the coordinators as they are after the write. No
/// word or title of a brief still held, and nothing of the conversation of the one who left.
fn summary(
    store: &Store,
    heirs: &Heirs,
    to: i64,
    passed: &[Passed],
    moving: &[Moving],
    readdressed: &[(i64, i64)],
    withdrawn: &[i64],
) -> Result<String, LedgerError> {
    let heir = store.participant_row(to)?;
    let left = &heirs.left;
    let gone = crate::model::removed_words(left);
    let scope: Option<String> = store
        .db
        .query_row(
            "SELECT scope FROM lead WHERE participant_id = ?",
            [left.id],
            |row| row.get(0),
        )
        .optional()?;
    let mut lines = vec![match scope {
        Some(scope) => format!("{gone}; it led {scope}. What it held is yours now, as below."),
        None => format!("{gone}. What it held is yours now, as below."),
    }];
    let mine: Vec<&Moving> = moving.iter().filter(|one| one.to == to).collect();
    let mut features = Vec::new();
    for one in mine.iter().filter(|one| one.how == Move::Feature) {
        let task = crate::tasks::task_row_by_id(store, one.task.id)?;
        let copy: Option<(Option<String>, Option<String>)> = store
            .db
            .query_row(
                "SELECT c.folder, c.branch FROM feature f JOIN copy c ON c.id = f.copy_id
                  WHERE f.task_id = ?",
                [task.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let place = match copy {
            Some((Some(folder), Some(branch))) => {
                format!(" (its folder {folder}, branch {branch})")
            }
            _ => " (no folder of its own yet)".to_owned(),
        };
        features.push(format!("{}{place}", named(store, &task, &heir)?));
    }
    if !features.is_empty() {
        lines.push(format!(
            "Features now yours to build and land: {}. Look again before you land (cf feature look).",
            listed(&features)
        ));
    }
    let mut by_state: BTreeMap<usize, (String, Vec<String>)> = BTreeMap::new();
    const ORDER: [&str; 9] = [
        "open",
        "queued",
        "working",
        "waiting",
        "paused",
        "done",
        "failed",
        "accepted",
        "cancelled",
    ];
    for one in mine
        .iter()
        .filter(|one| matches!(one.how, Move::Requested | Move::Assigned))
    {
        let task = crate::tasks::task_row_by_id(store, one.task.id)?;
        let at = ORDER
            .iter()
            .position(|s| *s == task.state)
            .unwrap_or(ORDER.len());
        by_state
            .entry(at)
            .or_insert_with(|| (task.state.clone(), Vec::new()))
            .1
            .push(named(store, &task, &heir)?);
    }
    if !by_state.is_empty() {
        let states: Vec<String> = by_state
            .values()
            .map(|(state, tasks)| {
                let read = if state == "done" {
                    " (its result to read: cf task get)"
                } else {
                    ""
                };
                format!("{state}{read}: {}", listed(tasks))
            })
            .collect();
        lines.push(format!("Tasks now yours to decide: {}.", states.join("; ")));
    }
    let steps: Vec<String> = mine
        .iter()
        .filter(|one| one.how == Move::OwnStep)
        .map(|one| {
            named(
                store,
                &crate::tasks::task_row_by_id(store, one.task.id)?,
                &heir,
            )
        })
        .collect::<Result<_, _>>()?;
    if !steps.is_empty() {
        lines.push(format!(
            "Its own steps, now yours: {}. Each brief comes to you when what it needs is in.",
            listed(&steps)
        ));
    }
    let on = |p: &Passed| p.task.map_or_else(String::new, |n| format!(" on T-{n}"));
    let way = |way: Way| -> Vec<&Passed> {
        passed
            .iter()
            .filter(|p| p.to == to && p.way == way)
            .collect()
    };
    let to_answer: Vec<String> = way(Way::ToAnswer)
        .into_iter()
        .map(|p| {
            format!(
                "m-{q}{} (cf inbox read m-{q}, then cf answer m-{q} \"…\")",
                on(p),
                q = p.question
            )
        })
        .collect();
    if !to_answer.is_empty() {
        lines.push(format!("Questions to answer: {}.", listed(&to_answer)));
    }
    let readdressed_q: Vec<String> = way(Way::Readdressed)
        .into_iter()
        .map(|p| format!("m-{}{}", p.question, on(p)))
        .collect();
    if !readdressed_q.is_empty() {
        lines.push(format!(
            "Questions on their way to you now: {}.",
            listed(&readdressed_q)
        ));
    }
    let held: Vec<String> = way(Way::AnswerHeld)
        .into_iter()
        .map(|p| format!("m-{}{}", p.question, on(p)))
        .collect();
    if !held.is_empty() {
        lines.push(format!(
            "Questions whose answer by @{} waits for approval: {}. Declined, each is yours to answer.",
            left.handle,
            listed(&held)
        ));
    }
    let waits: Vec<String> = way(Way::Wait)
        .into_iter()
        .map(|p| format!("m-{}{}", p.question, on(p)))
        .collect();
    if !waits.is_empty() {
        lines.push(format!(
            "Questions closed with their window, whose way on is yours: {} (cf task get).",
            listed(&waits)
        ));
    }
    let pauses: Vec<String> = way(Way::Pause)
        .into_iter()
        .map(|p| format!("m-{}{}", p.question, on(p)))
        .collect();
    if !pauses.is_empty() {
        lines.push(format!(
            "Pauses to end: {}. Each worker's answer comes to you.",
            listed(&pauses)
        ));
    }
    let mail: Vec<String> = readdressed
        .iter()
        .filter(|(_, heir)| *heir == to)
        .map(|(id, _)| format!("m-{id}"))
        .collect();
    if !mail.is_empty() {
        lines.push(format!(
            "Messages on their way to it, now to you: {}.",
            listed(&mail)
        ));
    }
    let landings: Vec<String> = withdrawn
        .iter()
        .filter(|number| {
            moving
                .iter()
                .any(|one| one.how == Move::Feature && one.task.number == **number && one.to == to)
        })
        .map(|number| format!("the landing of T-{number}"))
        .collect();
    if !landings.is_empty() {
        lines.push(format!(
            "Withdrawn, as it waited for approval: {}. Look and land it yourself.",
            listed(&landings)
        ));
    }
    lines.push(format!(
        "Its own conversation stays its own: what you need is on the board. {}",
        coordinators_now(store, heirs)?
    ));
    Ok(lines.join("\n"))
}

/// The coordinators as they are after the write, the chief first.
fn coordinators_now(store: &Store, heirs: &Heirs) -> Result<String, LedgerError> {
    let rows: Vec<i64> = store
        .db
        .prepare(&format!(
            "SELECT id FROM participant WHERE project_id = ?1 AND id != ?2 AND left_at IS NULL
               AND role IN {} ORDER BY id",
            cf_proto::coordinator_roles_sql!()
        ))?
        .query_map(params![heirs.project_id, heirs.left.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut chief = None;
    let mut leads = Vec::new();
    for id in rows {
        let row = store.participant_row(id)?;
        if row.seat().is_chief() {
            chief = Some(format!("@{}", row.handle));
        } else {
            leads.push(format!("@{}", row.handle));
        }
    }
    let mut all: Vec<String> = chief.iter().cloned().collect();
    all.extend(leads);
    Ok(match chief {
        Some(_) => format!("The coordinators now: {}.", all.join(", ")),
        None => format!(
            "The coordinators now: {}; this project has no chief.",
            all.join(", ")
        ),
    })
}
