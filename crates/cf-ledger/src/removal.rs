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

use cf_base::text::utf16_len;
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
    /// Each feature it owns that is not final: each needs an inheritor. A feature whose brief
    /// is still held at the gate comes with its title, which the person's approval shows, and
    /// no body.
    pub features: Vec<TaskView>,
    /// The tasks that move that are not final, features and own steps aside: those it
    /// requested, and those given to it.
    pub tasks: u32,
    pub own_steps: u32,
    /// The questions it holds that would change hands.
    pub questions: u32,
    /// The results it has to decide: of tasks it requested, and of features it oversees.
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

/// The most characters of a lead's scope, and of a feature's folder or branch, a summary
/// quotes: every number it names is kept whole, its free text is cut.
const QUOTE_MOST: usize = 400;

/// What a cut quote ends with.
const CUT: &str = "…";

/// What a summary that would not fit a message even with numbers alone ends with.
const SUMMARY_CUT: &str = "\n… (cut: the rest is on the board, cf task list)";

/// The task states a removal leaves as they are: nothing is decided on them any more.
const FINAL: &str = "('accepted', 'cancelled')";

/// What `who`'s removal would hand over. Refused as the removal is.
pub(crate) fn leaving(store: &Store, project: i64, who: i64) -> Result<Leaving, LedgerError> {
    let left = crate::handover::require_removable(store, project, who)?;
    let mut features = Vec::new();
    for id in owned_features(store, project, left.id)? {
        let mut view = crate::tasks::task_by_id(store, id)?;
        if crate::features::brief_held(store, &crate::tasks::task_row_by_id(store, id)?)? {
            view.body = String::new();
        }
        features.push(view);
    }
    let mut tasks = u32::try_from(given(store, project, left.id)?.len()).unwrap_or(u32::MAX);
    let mut own_steps = 0;
    let mut to_decide = 0;
    for task in requested(store, project, left.id)? {
        if crate::features::is_feature(store, task.id)? {
            continue;
        }
        if task.assignee_id == Some(left.id) {
            own_steps += 1;
        } else {
            tasks += 1;
            if task.state == "done" {
                to_decide += 1;
            }
        }
    }
    // A finished task another requested that it decides: the person's, or a removed
    // coordinator's, the chief decides (T-2655, 7).
    let decided: i64 = store.db.query_row(
        concat!(
            "SELECT COUNT(*) FROM task t
              WHERE t.project_id = ?1 AND t.state = 'done' AND t.deleted_at IS NULL
                AND t.requester_id != ?2
                AND NOT EXISTS (SELECT 1 FROM feature f WHERE f.task_id = t.id)
                AND ",
            crate::actor::decider_sql!(),
            " = ?2"
        ),
        params![project, left.id],
        |row| row.get(0),
    )?;
    to_decide += u32::try_from(decided).unwrap_or(u32::MAX);
    // A finished feature it oversees and does not own (the chief, a lead's).
    let done: Vec<i64> = store
        .db
        .prepare(
            "SELECT t.id FROM feature f JOIN task t ON t.id = f.task_id
              WHERE t.project_id = ?1 AND t.state = 'done' AND t.deleted_at IS NULL
                AND t.assignee_id IS NOT ?2 ORDER BY t.id",
        )?
        .query_map(params![project, left.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in done {
        let feature = crate::tasks::task_row_by_id(store, id)?;
        if crate::features::overseer_of(store, &feature)?.id == left.id {
            to_decide += 1;
        }
    }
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
        let (left, rest, features) = resolve(store, project, who, handover)?;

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
            let body = summary_that_fits(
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

/// Who leaves, the id of the rest's inheritor, and each feature's id with its inheritor's.
type Resolved = (ParticipantRow, i64, Vec<(i64, i64)>);

/// The removal `handover` asks for, resolved to ids once: who leaves, the inheritor of the rest,
/// and each feature it owns to its inheritor (a line left out takes the default). Refused as the
/// write is: `last-coordinator`, `lead-removed`, `not-a-coordinator`, `unknown-inheritor`,
/// `not-its-feature`.
fn resolve(
    store: &Store,
    project: i64,
    who: i64,
    handover: &Handover,
) -> Result<Resolved, LedgerError> {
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
    Ok((left, rest, lines.into_iter().collect()))
}

/// Whether the removal `handover` asks for would be refused, read only, before the engine
/// closes the coordinator's window (step 10c): everything the write checks but the window's own
/// transport, which only its close settles. A request the write would refuse closes no window.
pub(crate) fn check(
    store: &Store,
    project: i64,
    who: i64,
    handover: &Handover,
) -> Result<(), LedgerError> {
    let (left, _, _) = resolve(store, project, who, handover)?;
    crate::handover::require_work_settled(store, project, &left)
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

/// The tasks given to `left` by another that are no feature and not final, oldest first.
fn given(store: &Store, project: i64, left: i64) -> Result<Vec<TaskRow>, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "SELECT * FROM task WHERE project_id = ?1 AND assignee_id = ?2 AND requester_id != ?2
               AND deleted_at IS NULL AND state NOT IN {FINAL}
               AND NOT EXISTS (SELECT 1 FROM feature f WHERE f.task_id = task.id) ORDER BY id"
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
    for task in given(store, heirs.project_id, left)? {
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
            // A brief or a reopen's words no window had go on, addressed again with the mail
            // below, as they stand at the gate. Where a window had them, the task is open
            // again, and its brief comes to the inheritor when its needs are met.
            let again = match task.state.as_str() {
                "working" | "waiting" => true,
                "queued" => !unseen_brief(store, task.id, left)?,
                _ => false,
            };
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

/// Whether task `task` has a brief for `left` that no window had.
fn unseen_brief(store: &Store, task: i64, left: i64) -> Result<bool, LedgerError> {
    let briefs: Vec<i64> = store
        .db
        .prepare(
            "SELECT id FROM message WHERE task_id = ?1 AND recipient_id = ?2
               AND kind = 'task' AND state IN ('queued', 'gated') ORDER BY id",
        )?
        .query_map(params![task, left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for brief in briefs {
        if let Some(message) = store.message(brief)? {
            if crate::handover::unseen(store, &message)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// A message withdrawn in `reason`'s words. None a removal withdraws carries another: a brief,
/// which carries, is addressed again, never withdrawn. Its event says whether it was at the gate:
/// one the person never let go is never its recipient's to read (`messages::may_read`).
fn cancel(store: &mut Store, project: i64, id: i64, reason: &str) -> Result<(), LedgerError> {
    let gated = store
        .db
        .prepare("SELECT 1 FROM message WHERE id = ? AND state = 'gated'")?
        .exists([id])?;
    let changed = store.db.execute(
        "UPDATE message SET state = 'cancelled', reason = ?2
          WHERE id = ?1 AND state IN ('queued', 'gated')",
        params![id, reason],
    )?;
    if changed > 0 {
        store.log(
            project,
            "message.cancelled",
            json!({ "message": id, "reason": reason, "gated": gated }),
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

/// How each note ConsensFlow writes for a coordinator's seat begins: a hand-over (the chief's,
/// the chief's from before 2026-10-03, a lead's), the ask before a switch (the chief's, a
/// lead's), a lead's fresh start of an older build, and the note that a turn was cut.
const SEAT_NOTES: [&str; 7] = [
    crate::meeting::HANDOFF_TITLE,
    crate::meeting::LEAD_HANDOFF_TITLE,
    crate::lead_switch::LEAD_HANDOVER,
    crate::meeting::SWITCH_ASKED,
    crate::lead_switch::LEAD_SWITCH_ASKED,
    crate::lead_switch::LEAD_AFRESH,
    crate::meeting::CHIEF_CUT,
];

/// The seat notes of the one who left that no window saw, cancelled in the words of its
/// removal: each speaks to its seat in the second person ("You are the chief now", "You are
/// still @lead-2"), and is no word for who inherits its mail.
fn cancel_seat_notes(store: &mut Store, heirs: &Heirs) -> Result<(), LedgerError> {
    let left = heirs.left.id;
    let why = crate::model::removed_words(&heirs.left);
    let ids: Vec<i64> = store
        .db
        .prepare(
            "SELECT id, body FROM message
              WHERE recipient_id = ?1 AND sender_id IS NULL AND kind = 'note'
                AND task_id IS NULL AND state IN ('queued', 'gated') ORDER BY id",
        )?
        .query_map([left], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, body)| SEAT_NOTES.iter().any(|opening| body.starts_with(opening)))
        .map(|(id, _)| id)
        .collect();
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
    let why = crate::model::removed_words(&heirs.left);
    // Its own role news, withdrawn.
    let news: Vec<i64> = store
        .db
        .prepare(
            "SELECT id FROM message WHERE recipient_id = ?1 AND state IN ('queued', 'gated')
               AND carried_by IS NULL AND role_text IS NOT NULL ORDER BY id",
        )?
        .query_map([left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in news {
        if let Some(message) = store.message(id)? {
            if crate::handover::unseen(store, &message)? {
                cancel(store, heirs.project_id, id, &why)?;
            }
        }
    }
    cancel_seat_notes(store, heirs)?;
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
            continue;
        }
        // A moving feature's result goes once, to who oversees the feature after the move
        // ([`follow_overseers`]), never first to its new owner (T-2655, 4).
        let feature_moves = |t: i64| {
            moving
                .iter()
                .any(|one| one.how == Move::Feature && one.task.id == t)
        };
        if message.kind == "result" && task.is_some_and(feature_moves) {
            continue;
        }
        let to = match addressee_now(store, heirs, moving, &message, task, reply_to)? {
            Some(to) => to,
            None => continue,
        };
        let row = store.participant_row(to)?;
        crate::holding::readdress_unexposed(store, &message, &row)?;
        follow_carrier(store, id, left, &row)?;
        readdressed.push((id, to));
    }
    readdressed.extend(follow_overseers(store, heirs, moving)?);
    Ok(readdressed)
}

/// What `carrier`, addressed again to `to`, carries for `left`: each no window had follows it;
/// each a window had (read alone, or on its way) is let go of it, its recipient, state and
/// receipt as they were.
fn follow_carrier(
    store: &mut Store,
    carrier: i64,
    left: i64,
    to: &ParticipantRow,
) -> Result<(), LedgerError> {
    let carried: Vec<i64> = store
        .db
        .prepare("SELECT id FROM message WHERE carried_by = ?1 AND recipient_id = ?2 ORDER BY id")?
        .query_map(params![carrier, left], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in carried {
        let Some(message) = store.message(id)? else {
            continue;
        };
        let exposed = !matches!(message.state.as_str(), "queued" | "gated")
            || message.receipt.get("readEarly").is_some()
            || store
                .db
                .prepare(
                    "SELECT 1 FROM message WHERE id = ?
                       AND (claimed_at IS NOT NULL OR handed_at IS NOT NULL)",
                )?
                .exists([id])?;
        if exposed {
            store
                .db
                .execute("UPDATE message SET carried_by = NULL WHERE id = ?", [id])?;
        } else {
            crate::holding::readdress_unexposed(store, &message, to)?;
            // A carrier takes only what is let go with it: one the move put at the gate goes
            // on its own once approved, never stranded on a carrier delivered first (T-2655, 2).
            store.db.execute(
                "UPDATE message SET carried_by = NULL WHERE id = ? AND state = 'gated'",
                [id],
            )?;
        }
    }
    Ok(())
}

/// The results no window had of each feature that moved, addressed to who oversees it now
/// where the move changed that: a lead's feature the chief inherits is the person's to oversee.
fn follow_overseers(
    store: &mut Store,
    heirs: &Heirs,
    moving: &[Moving],
) -> Result<Vec<(i64, i64)>, LedgerError> {
    let mut readdressed = Vec::new();
    for one in moving.iter().filter(|one| one.how == Move::Feature) {
        let feature = crate::tasks::task_row_by_id(store, one.task.id)?;
        let overseer = overseer_after(store, heirs, &feature)?;
        let results: Vec<i64> = store
            .db
            .prepare(
                "SELECT id FROM message WHERE task_id = ?1 AND kind = 'result'
                   AND state IN ('queued', 'gated') AND carried_by IS NULL
                   AND recipient_id != ?2 ORDER BY id",
            )?
            .query_map(params![feature.id, overseer], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in results {
            let Some(message) = store.message(id)? else {
                continue;
            };
            if !crate::handover::unseen(store, &message)? {
                continue;
            }
            let row = store.participant_row(overseer)?;
            crate::holding::readdress_unexposed(store, &message, &row)?;
            readdressed.push((id, overseer));
        }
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
    // A close notice has no task of its own: its wait's link finds its question, whose task
    // it goes with, as the wait did.
    let of_wait: Option<i64> = store
        .db
        .query_row(
            &format!(
                "SELECT {} FROM question_wait w JOIN message q ON q.id = w.question_id
                  WHERE w.note_id = ?1",
                crate::holding::task_for_question_sql("q")
            ),
            [message.id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let task = task.or(of_wait);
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

/// `items`, each named.
fn listed(items: &[String]) -> String {
    items.join(", ")
}

/// `text` cut to at most `most` characters (as a message counts them), [`CUT`] ending one that
/// was cut.
fn clip(text: &str, most: usize) -> String {
    if utf16_len(text) <= most {
        return text.to_owned();
    }
    let room = most.saturating_sub(utf16_len(CUT));
    let mut used = 0;
    let mut cut = String::new();
    for c in text.chars() {
        used += c.len_utf16();
        if used > room {
            break;
        }
        cut.push(c);
    }
    cut.push_str(CUT);
    cut
}

/// The summary for `to`, within a message's bound: every number whole and its free text cut
/// ([`QUOTE_MOST`]); where that is still too long, numbers alone; where even those are, cut,
/// saying so.
fn summary_that_fits(
    store: &Store,
    heirs: &Heirs,
    to: i64,
    passed: &[Passed],
    moving: &[Moving],
    readdressed: &[(i64, i64)],
    withdrawn: &[i64],
) -> Result<String, LedgerError> {
    let max = crate::model::MAX_BODY;
    let of = Told {
        passed,
        moving,
        readdressed,
        withdrawn,
    };
    let body = summary(store, heirs, to, &of, false)?;
    if utf16_len(&body) <= max {
        return Ok(body);
    }
    let bare = summary(store, heirs, to, &of, true)?;
    if utf16_len(&bare) <= max {
        return Ok(bare);
    }
    let mut cut = clip(&bare, max - utf16_len(SUMMARY_CUT) + utf16_len(CUT));
    cut.truncate(cut.len() - CUT.len());
    cut.push_str(SUMMARY_CUT);
    Ok(cut)
}

/// What a removal did, as its summaries name it.
struct Told<'a> {
    passed: &'a [Passed],
    moving: &'a [Moving],
    readdressed: &'a [(i64, i64)],
    withdrawn: &'a [i64],
}

/// How a task is named to `to`: its number, and its title where `to` may read its brief. A
/// brief still held for its author (at the gate, or for the Resume) is named by number only,
/// and so is every task of a `bare` summary.
fn named(
    store: &Store,
    task: &TaskRow,
    to: &ParticipantRow,
    bare: bool,
) -> Result<String, LedgerError> {
    if bare {
        return Ok(format!("T-{}", task.number));
    }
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
/// `bare`: numbers alone, no title, scope or folder.
fn summary(
    store: &Store,
    heirs: &Heirs,
    to: i64,
    of: &Told<'_>,
    bare: bool,
) -> Result<String, LedgerError> {
    let Told {
        passed,
        moving,
        readdressed,
        withdrawn,
    } = *of;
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
        .optional()?
        .filter(|_| !bare);
    let mut lines = vec![match scope {
        Some(scope) => format!(
            "{gone}; it led {}. What it held is yours now, as below.",
            clip(&scope, QUOTE_MOST)
        ),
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
            _ if bare => String::new(),
            Some((Some(folder), Some(branch))) => format!(
                " (its folder {}, branch {})",
                clip(&folder, QUOTE_MOST),
                clip(&branch, QUOTE_MOST)
            ),
            _ => " (no folder of its own yet)".to_owned(),
        };
        features.push(format!("{}{place}", named(store, &task, &heir, bare)?));
    }
    if !features.is_empty() {
        lines.push(format!(
            "Features now yours to build and land: {}. Look again before you land (cf feature look).",
            listed(&features)
        ));
    }
    const STATES: [&str; 9] = [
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
    // The tasks it requested are the inheritor's to decide; the tasks given to it (the
    // person's, which the person decides) are the inheritor's to do.
    for (how, says) in [
        (Move::Requested, "Tasks now yours to decide"),
        (Move::Assigned, "Tasks given to it, now yours to do"),
    ] {
        let mut by_state: BTreeMap<usize, (String, Vec<String>)> = BTreeMap::new();
        for one in mine.iter().filter(|one| one.how == how) {
            let task = crate::tasks::task_row_by_id(store, one.task.id)?;
            let at = STATES
                .iter()
                .position(|s| *s == task.state)
                .unwrap_or(STATES.len());
            by_state
                .entry(at)
                .or_insert_with(|| (task.state.clone(), Vec::new()))
                .1
                .push(named(store, &task, &heir, bare)?);
        }
        if by_state.is_empty() {
            continue;
        }
        let states: Vec<String> = by_state
            .values()
            .map(|(state, tasks)| {
                let read = if state == "done" && how == Move::Requested {
                    " (its result to read: cf task get)"
                } else {
                    ""
                };
                format!("{state}{read}: {}", listed(tasks))
            })
            .collect();
        lines.push(format!("{says}: {}.", states.join("; ")));
    }
    let steps: Vec<String> = mine
        .iter()
        .filter(|one| one.how == Move::OwnStep)
        .map(|one| {
            named(
                store,
                &crate::tasks::task_row_by_id(store, one.task.id)?,
                &heir,
                bare,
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
    // Numbers alone say the commands once, not on each question (T-2655, 8).
    let to_answer: Vec<String> = way(Way::ToAnswer)
        .into_iter()
        .map(|p| {
            if bare {
                format!("m-{}{}", p.question, on(p))
            } else {
                format!(
                    "m-{q}{} (cf inbox read m-{q}, then cf answer m-{q} \"…\")",
                    on(p),
                    q = p.question
                )
            }
        })
        .collect();
    if !to_answer.is_empty() {
        let how = if bare {
            " (each: cf inbox read m-N, then cf answer m-N \"…\")"
        } else {
            ""
        };
        lines.push(format!("Questions to answer{how}: {}.", listed(&to_answer)));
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
    // An answer that stands, by its author as it is named: at the gate, the inheritor's to
    // answer again if declined; approved, on its way to its asker.
    let mut at_gate: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut on_way: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in way(Way::AnswerHeld) {
        let (author, gated) = standing_answer(store, p.question)?;
        let line = format!("m-{}{}", p.question, on(p));
        if gated {
            at_gate.entry(author).or_default().push(line);
        } else {
            on_way.entry(author).or_default().push(line);
        }
    }
    for (author, held) in at_gate {
        lines.push(format!(
            "Questions whose answer by {author} waits for approval: {}. Declined, each is yours to answer.",
            listed(&held)
        ));
    }
    for (author, sent) in on_way {
        lines.push(format!(
            "Questions {author} answered, the answer on its way to its asker: {}.",
            listed(&sent)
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

/// The author of the answer to `question` that stands, as it is named in words, and whether
/// that answer waits at the gate.
fn standing_answer(store: &Store, question: i64) -> Result<(String, bool), LedgerError> {
    let (sender, state): (Option<i64>, String) = store.db.query_row(
        "SELECT sender_id, state FROM message WHERE reply_to = ?1 AND kind = 'answer'
           AND state IN ('queued', 'delivering', 'gated') ORDER BY id DESC LIMIT 1",
        [question],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let author = match sender {
        Some(id) => crate::model::known_as(&store.participant_row(id)?),
        None => "ConsensFlow".to_owned(),
    };
    Ok((author, state == "gated"))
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
