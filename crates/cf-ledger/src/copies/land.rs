//! A feature's look and landing, the ledger's half (leads step 20; the features page,
//! section 4). Only a feature reaches it. Its owner looks: the engine reads git and one write
//! keeps what it saw ([`looked`]). Its owner lands: one write opens the landing and marks the
//! feature's copy ([`begin_landing`]), or, with the project's approval on, holds it at the gate
//! for the person; one write ends it, with the landing's row ([`landed`]) or without
//! ([`end_landing`]). The engine alone runs git between them.

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use super::{carried_paths, copy, CopyRow};
use crate::features::{feature_row, require_owner};
use crate::model::LedgerError;
use crate::queue::{queue, send, withdraw, Queued, Sent};
use crate::store::Store;
use crate::tasks::{require_task_state, task_by_id};
use crate::views::{ParticipantRow, TaskRow};
use cf_proto::ledger::{MessageView, TaskView};

/// The reason that marks a landing held at the gate: a note of the owner's to itself, which
/// the person's approval lands, never delivers.
pub const LANDING: &str = "landing";

/// The states a feature is looked at and landed in: at work or Done.
const LANDS: [&str; 3] = ["working", "waiting", "done"];

/// What the owner looked at: the feature's head, the project's branch and its head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// X, the feature's branch head.
    pub head: String,
    /// H, the head of the project's branch.
    pub target: String,
    /// B, the project's branch, short.
    pub branch: String,
}

/// A durable proposal for a single landing attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingAttempt {
    pub id: String,
    pub copy_id: i64,
    pub message_id: Option<i64>,
    pub owner: String,
    pub look: Look,
}

pub(crate) fn attempt(store: &Store, copy_id: i64) -> Result<Option<LandingAttempt>, LedgerError> {
    Ok(store.db.query_row(
        "SELECT id, copy_id, message_id, owner, head, target, branch FROM landing_attempt WHERE copy_id = ? ORDER BY rowid DESC LIMIT 1",
        [copy_id],
        |row| Ok(LandingAttempt {
            id: row.get(0)?, copy_id: row.get(1)?, message_id: row.get(2)?, owner: row.get(3)?,
            look: Look { head: row.get(4)?, target: row.get(5)?, branch: row.get(6)? },
        }),
    ).optional()?)
}

/// A look or a landing to make: the feature's copy, made, and every path carried into it or
/// into a copy brought into it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToLook {
    pub copy: CopyRow,
    pub carried: Vec<String>,
}

/// What a landing asks of the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum LandingPlan {
    /// The feature's copy, marked for this landing, and what was looked at.
    Land {
        copy: Box<CopyRow>,
        look: Look,
        carried: Vec<String>,
    },
    /// The project's approval is on: the landing waits for the person.
    Held { message: Box<MessageView> },
}

/// A held landing approved and marked for the engine to finish.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedLanding {
    pub project: i64,
    pub number: i64,
    pub owner: String,
    pub look: Look,
    pub copy: Box<CopyRow>,
    pub carried: Vec<String>,
}

/// A landing the engine made: the feature's head is in the project's branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub project: i64,
    pub number: i64,
    pub by: String,
    /// The feature's copy, marked.
    pub copy: i64,
    pub head: String,
    pub branch: String,
    /// What the branch was before.
    pub target_was: String,
}

/// The feature `number` whose copy `by` may look at or land (`verb`, as a refusal says it):
/// its owner's, at work or done, with a copy made.
fn feature_of_owner(
    store: &Store,
    project: i64,
    number: i64,
    by: &str,
    verb: &str,
) -> Result<(TaskRow, CopyRow), LedgerError> {
    let task = feature_row(store, project, number)?;
    let caller = store.participant_by_handle(project, by)?;
    require_owner(store, &task, &caller, verb)?;
    require_task_state(&task, &LANDS, verb)?;
    let (copy_id, because): (Option<i64>, Option<String>) = store.db.query_row(
        "SELECT copy_id, no_copy_because FROM feature WHERE task_id = ?",
        [task.id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let Some(copy_id) = copy_id else {
        let because = because.unwrap_or_else(|| "it has none".to_owned());
        return Err(LedgerError::refused_with(
            "no-branch-of-its-own",
            format!("T-{number} has no branch: {because}"),
            409,
        ));
    };
    let row = copy(store, copy_id)?;
    if row.made_at.is_none() || row.folder.is_none() || row.branch.is_none() {
        return Err(LedgerError::refused_with(
            "no-branch-of-its-own",
            format!("T-{number} has no branch: its copy is not made"),
            409,
        ));
    }
    Ok((task, row))
}

/// Every path carried into the feature's copy, the copies it started from, and every copy
/// brought into it: none of them may land.
fn carried_into(store: &Store, feature: &CopyRow) -> Result<Vec<String>, LedgerError> {
    let mut carried = carried_paths(store, feature.id)?;
    let brought: Vec<i64> = store
        .db
        .prepare("SELECT id FROM copy WHERE into_copy_id = ? ORDER BY id")?
        .query_map([feature.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in brought {
        for path in carried_paths(store, id)? {
            if !carried.contains(&path) {
                carried.push(path);
            }
        }
    }
    Ok(carried)
}

/// What a look of feature `number` by `by` reads: read only, before git is asked.
pub(crate) fn to_look(
    store: &Store,
    project: i64,
    number: i64,
    by: &str,
) -> Result<ToLook, LedgerError> {
    let (_, copy) = feature_of_owner(store, project, number, by, "look at it")?;
    let carried = carried_into(store, &copy)?;
    Ok(ToLook { copy, carried })
}

pub(crate) fn to_land(
    store: &Store,
    project: i64,
    number: i64,
    by: &str,
) -> Result<ToLook, LedgerError> {
    let (_, copy) = feature_of_owner(store, project, number, by, "land it")?;
    let carried = carried_into(store, &copy)?;
    Ok(ToLook { copy, carried })
}

/// A feature's active current owner, if its assignee is still present.
fn active_owner(store: &Store, task: &TaskRow) -> Result<Option<ParticipantRow>, LedgerError> {
    let Some(id) = task.assignee_id else {
        return Ok(None);
    };
    let owner = store.participant_row(id)?;
    Ok(owner.left_at.is_none().then_some(owner))
}

/// No unattended recovery may start a Git write for an absent or former owner.
pub(crate) fn recovery_owner(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Option<String>, LedgerError> {
    let task = feature_row(store, project, number)?;
    Ok(active_owner(store, &task)?.map(|owner| owner.handle))
}

fn notice_recipient(store: &Store, task: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    match active_owner(store, task)? {
        Some(owner) => Ok(owner),
        None => crate::features::overseer_of(store, task),
    }
}

/// A pending attempt is reconciled even if the feature is no longer eligible for a new one.
pub(crate) fn pending_for_owner(
    store: &Store,
    project: i64,
    number: i64,
    by: &str,
) -> Result<Option<(CopyRow, LandingAttempt)>, LedgerError> {
    let task = feature_row(store, project, number)?;
    let caller = store.participant_by_handle(project, by)?;
    require_owner(store, &task, &caller, "land it")?;
    let id: Option<i64> = store.db.query_row(
        "SELECT copy_id FROM feature WHERE task_id = ?",
        [task.id],
        |row| row.get(0),
    )?;
    let Some(id) = id else { return Ok(None) };
    let Some(attempt) = attempt(store, id)? else {
        return Ok(None);
    };
    Ok(Some((copy(store, id)?, attempt)))
}

/// Keeps the owner's look: what a landing will hold the two branches to.
pub(crate) fn looked(
    store: &mut Store,
    project: i64,
    number: i64,
    by: &str,
    look: &Look,
) -> Result<TaskView, LedgerError> {
    store.write(|store| {
        let (task, _) = feature_of_owner(store, project, number, by, "look at it")?;
        let at = store.at();
        store.db.execute(
            "UPDATE feature SET looked_head = ?, looked_target = ?, looked_branch = ?, looked_at = ?
              WHERE task_id = ?",
            params![look.head, look.target, look.branch, at, task.id],
        )?;
        store.log(
            project,
            "feature.looked",
            json!({ "task": number, "head": look.head, "target": look.target, "branch": look.branch }),
        )?;
        task_by_id(store, task.id)
    })
}

/// The landing of feature `number` held at the gate, if one waits.
fn held_landing(store: &Store, task: &TaskRow) -> Result<Option<i64>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT id FROM message WHERE task_id = ? AND kind = 'note' AND state = 'gated' AND reason = ?
              ORDER BY id DESC LIMIT 1",
            params![task.id, LANDING],
            |row| row.get(0),
        )
        .optional()?)
}

fn short(head: &str) -> &str {
    &head[..head.len().min(7)]
}

/// Opens the landing of feature `number` by `by`: its owner, the feature at work or done, a
/// look kept, no accept under way into it and no other landing of it; then its copy is marked.
/// With the project's approval on and `approved` false, the landing is held at the gate
/// instead, once. All of it or none.
pub(crate) fn begin_landing(
    store: &mut Store,
    project: i64,
    number: i64,
    by: &str,
    approved: bool,
) -> Result<LandingPlan, LedgerError> {
    store.write(|store| {
        let (task, row) = feature_of_owner(store, project, number, by, "land it")?;
        // A decision already with the person stays there when approval is turned off.
        if !approved {
            if let Some(id) = held_landing(store, &task)? {
                let message = store.message(id)?.ok_or_else(|| unknown(id))?;
                return Ok(LandingPlan::Held {
                    message: Box::new(message),
                });
            }
        }
        let look: Option<(String, String, String)> = store.db.query_row(
            "SELECT looked_head, looked_target, looked_branch FROM feature WHERE task_id = ?",
            [task.id],
            |row| {
                Ok(match (row.get(0)?, row.get(1)?, row.get(2)?) {
                    (Some(head), Some(target), Some(branch)) => Some((head, target, branch)),
                    _ => None,
                })
            },
        )?;
        let Some((head, target, branch)) = look else {
            return Err(LedgerError::refused_with(
                "look-again",
                format!("you have not looked at T-{number} yet: cf feature look T-{number}"),
                409,
            ));
        };
        if let Some(kind) = row.busy.as_deref() {
            return Err(LedgerError::refused_with(
                "copy-busy",
                format!("T-{number}'s copy is busy with its {kind}: try again once it ends"),
                409,
            ));
        }
        let accepting: Option<i64> = store
            .db
            .query_row(
                "SELECT busy_task FROM copy WHERE into_copy_id = ? AND busy = 'accept' LIMIT 1",
                [row.id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(other) = accepting {
            return Err(LedgerError::refused_with(
                "copy-busy",
                format!(
                    "T-{other}'s work is being brought into T-{number}'s branch: try again once its accept ends"
                ),
                409,
            ));
        }
        let gate = store.project_row(project)?.gate == 1;
        if gate && !approved {
            let owner = store.participant_by_handle(project, by)?;
            let folder = row.folder.clone().unwrap_or_default();
            let body = format!(
                "@{by} would land T-{number}: {branch} from {} to {}, by a fast-forward, as looked at. What would land: git diff {target} {head}, in {folder}. Approve it and it lands, if neither branch moved since; decline it and nothing lands.",
                short(&target),
                short(&head),
            );
            let id = queue(
                store,
                project,
                &Queued {
                    to: owner.id,
                    from: Some(owner.id),
                    kind: "note",
                    task_id: Some(task.id),
                    body: &body,
                    must_gate: true,
                    ..Queued::default()
                },
            )?;
            store.db.execute(
                "UPDATE message SET reason = ? WHERE id = ?",
                params![LANDING, id],
            )?;
            store.db.execute(
                "INSERT INTO landing_proposal (message_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?)",
                params![id, by, head, target, branch],
            )?;
            store.log(
                project,
                "feature.landing.held",
                json!({ "task": number, "message": id, "head": head, "target": target }),
            )?;
            let message = store.message(id)?.ok_or_else(|| unknown(id))?;
            return Ok(LandingPlan::Held {
                message: Box::new(message),
            });
        }
        let at = store.at();
        store.db.execute(
            "INSERT INTO landing_attempt (copy_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?)",
            params![row.id, by, head, target, branch],
        )?;
        store.db.execute(
            "UPDATE copy SET busy = 'land', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ?
              WHERE id = ?",
            params![number, by, at, row.id],
        )?;
        let carried = carried_into(store, &row)?;
        Ok(LandingPlan::Land {
            copy: Box::new(copy(store, row.id)?),
            look: Look {
                head,
                target,
                branch,
            },
            carried,
        })
    })
}

fn unknown(id: i64) -> LedgerError {
    LedgerError::refused_with("unknown-message", format!("no message {id}"), 404)
}

/// Ends a landing the engine made: the landing's row, a line on the feature's thread, the
/// mark and the look cleared, in one write. Refused unless the mark still names this feature.
pub(crate) fn landed(store: &mut Store, landed: &Landed) -> Result<TaskView, LedgerError> {
    store.write(|store| {
        let row = copy(store, landed.copy)?;
        if row.busy.as_deref() != Some("land") || row.busy_task != Some(landed.number) {
            return Err(LedgerError::refused_with(
                "not-marked",
                format!(
                    "T-{}'s copy is not marked for this landing: nothing was written",
                    landed.number
                ),
                409,
            ));
        }
        let task = feature_row(store, landed.project, landed.number)?;
        let attempt = attempt(store, landed.copy)?.ok_or_else(|| LedgerError::refused_with("not-marked", "the landing has no recorded attempt", 409))?;
        if attempt.owner != landed.by || attempt.look.head != landed.head || attempt.look.target != landed.target_was || attempt.look.branch != landed.branch {
            return Err(LedgerError::refused_with("not-marked", "the landing does not match its recorded attempt", 409));
        }
        let owner = store.retained_participant_by_handle(landed.project, &attempt.owner)?;
        let recipient = notice_recipient(store, &task)?;
        let at = store.at();
        store.db.execute(
            "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
             VALUES (?, ?, ?, ?, ?, ?)",
            params![
                task.id,
                landed.head,
                landed.branch,
                landed.target_was,
                owner.id,
                at
            ],
        )?;
        store.db.execute(
            "UPDATE feature SET looked_head = NULL, looked_target = NULL, looked_branch = NULL, looked_at = NULL
              WHERE task_id = ?",
            [task.id],
        )?;
        store.db.execute("DELETE FROM landing_attempt WHERE id = ?", [&attempt.id])?;
        clear(store, row.id)?;
        let number = landed.number;
        queue(
            store,
            landed.project,
            &Queued {
                to: recipient.id,
                from: (owner.id == recipient.id).then_some(owner.id),
                kind: "note",
                task_id: Some(task.id),
                body: &format!(
                    "Landed T-{number}: {} from {} to {}, by a fast-forward.",
                    landed.branch,
                    short(&landed.target_was),
                    short(&landed.head)
                ),
                from_window: owner.id == recipient.id,
                ..Queued::default()
            },
        )?;
        store.log(
            landed.project,
            "feature.landed",
            json!({
                "task": number,
                "head": landed.head,
                "branch": landed.branch,
                "targetWas": landed.target_was,
                "by": landed.by,
            }),
        )?;
        crate::tasks::release_ready(store, landed.project)?;
        task_by_id(store, task.id)
    })
}

fn clear(store: &mut Store, copy: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL
          WHERE id = ? AND busy = 'land'",
        [copy],
    )?;
    Ok(())
}

/// Ends a landing that landed nothing: the mark cleared, and what it held back released.
pub(crate) fn end_landing(store: &mut Store, copy_id: i64) -> Result<(), LedgerError> {
    store.write(|store| {
        let row = copy(store, copy_id)?;
        store
            .db
            .execute("DELETE FROM landing_attempt WHERE copy_id = ?", [copy_id])?;
        clear(store, copy_id)?;
        crate::tasks::release_ready(store, row.project_id)
    })
}

/// The person approves a landing held at the gate: the held note is read, never delivered;
/// the feature, its owner and its project, for the engine to land.
pub(crate) fn approve_landing(
    store: &mut Store,
    message_id: i64,
    by: &str,
) -> Result<ApprovedLanding, LedgerError> {
    store.write(|store| {
        let (project, task, _) = held(store, message_id)?;
        let (owner, look): (String, Look) = store.db.query_row(
            "SELECT owner, head, target, branch FROM landing_proposal WHERE message_id = ?",
            [message_id],
            |row| {
                Ok((
                    row.get(0)?,
                    Look {
                        head: row.get(1)?,
                        target: row.get(2)?,
                        branch: row.get(3)?,
                    },
                ))
            },
        )?;
        store.participant_by_handle(project, by)?;
        let (_, copy_row) = feature_of_owner(store, project, task.number, &owner, "land it")?;
        if copy_row.busy.is_some() {
            return Err(LedgerError::refused_with("copy-busy", format!("T-{}'s copy is busy", task.number), 409));
        }
        let accepting: bool = store.db.prepare("SELECT 1 FROM copy WHERE into_copy_id = ? AND busy = 'accept' LIMIT 1")?.exists([copy_row.id])?;
        if accepting {
            return Err(LedgerError::refused_with("copy-busy", format!("T-{}'s copy is busy", task.number), 409));
        }
        let at = store.at();
        store.db.execute(
            "INSERT INTO landing_attempt (copy_id, message_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?, ?)",
            params![copy_row.id, message_id, owner, look.head, look.target, look.branch],
        )?;
        store.db.execute(
            "UPDATE copy SET busy = 'land', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ? WHERE id = ?",
            params![task.number, owner, at, copy_row.id],
        )?;
        store.db.execute(
            "UPDATE message SET state = 'read', delivered_at = ? WHERE id = ?",
            params![at, message_id],
        )?;
        store.log(
            project,
            "message.approved",
            json!({ "message": message_id, "by": by }),
        )?;
        let carried = carried_into(store, &copy_row)?;
        Ok(ApprovedLanding { project, number: task.number, owner, look, copy: Box::new(copy(store, copy_row.id)?), carried })
    })
}

/// The feature and owner of the landing held at the gate as message `message_id`.
fn held(store: &Store, message_id: i64) -> Result<(i64, TaskRow, String), LedgerError> {
    let message = crate::messages::require_message(store, message_id, "gated")?;
    if message.kind != "note" || message.reason.as_deref() != Some(LANDING) {
        return Err(LedgerError::refused_with(
            "not-a-landing",
            format!("message {message_id} holds no landing"),
            409,
        ));
    }
    let task_id: i64 = store.db.query_row(
        "SELECT task_id FROM message WHERE id = ?",
        [message_id],
        |row| row.get(0),
    )?;
    let task = crate::tasks::task_row_by_id(store, task_id)?;
    let owner = crate::features::owner_of(store, &task)?.handle;
    Ok((message.project_id, task, owner))
}

/// Whether message `message_id` is a landing held at the gate.
pub(crate) fn is_held_landing(store: &Store, message_id: i64) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM message WHERE id = ? AND kind = 'note' AND state = 'gated' AND reason = ?",
        )?
        .exists(params![message_id, LANDING])?)
}

/// The person declines a landing held at the gate: it is withdrawn and its owner told.
pub(crate) fn decline_landing(
    store: &mut Store,
    message_id: i64,
    by: &str,
) -> Result<MessageView, LedgerError> {
    let (project, task, owner) = held(store, message_id)?;
    store.participant_by_handle(project, by)?;
    withdraw(store, message_id, &format!("declined by @{by}"))?;
    store.log(
        project,
        "message.declined",
        json!({ "message": message_id, "by": by }),
    )?;
    let number = task.number;
    send(
        store,
        project,
        &Sent {
            to: &owner,
            task: Some(number),
            kind: "note",
            body: &format!("@{by} declined T-{number}'s landing: nothing landed."),
            ..Sent::default()
        },
    )?;
    store
        .message(message_id)?
        .ok_or_else(|| unknown(message_id))
}

/// Tells the owner of feature `number`, as a note of ConsensFlow's, what came of a landing it
/// was not there for: the person's approval.
pub(crate) fn tell_owner(
    store: &mut Store,
    project: i64,
    number: i64,
    words: &str,
) -> Result<(), LedgerError> {
    store.write(|store| {
        let task = feature_row(store, project, number)?;
        let owner = notice_recipient(store, &task)?.handle;
        send(
            store,
            project,
            &Sent {
                to: &owner,
                task: Some(number),
                kind: "note",
                body: words,
                ..Sent::default()
            },
        )?;
        Ok(())
    })
}

pub(crate) fn tell_recovery(
    store: &mut Store,
    project: i64,
    number: i64,
    owner: &str,
    words: &str,
) -> Result<(), LedgerError> {
    store.write(|store| {
        // The attempt's author must still exist, though removal retains it as historical data.
        store.retained_participant_by_handle(project, owner)?;
        let task = feature_row(store, project, number)?;
        let current = notice_recipient(store, &task)?.handle;
        for recipient in ["human", current.as_str()] {
            send(
                store,
                project,
                &Sent {
                    to: recipient,
                    task: Some(number),
                    kind: "note",
                    body: words,
                    ..Sent::default()
                },
            )?;
            if current == "human" {
                break;
            }
        }
        Ok(())
    })
}

/// Tells the person and the feature's owner, once, that a stop came in the middle of the
/// landing that marked `copy_id`, with what the start saw, and clears the mark.
/// Without an attempt record there is no proof that ConsensFlow moved the branch.
pub(crate) fn tell_stopped_landing(
    store: &mut Store,
    row: &CopyRow,
    copy_seen: &str,
    target_seen: &str,
) -> Result<(), LedgerError> {
    let Some(number) = row.busy_task else {
        return Ok(());
    };
    let project = row.project_id;
    let task = feature_row(store, project, number)?;
    let owner = notice_recipient(store, &task)?.handle;
    let body = format!(
        "ConsensFlow stopped while it was landing T-{number} on the project's branch. What the start saw, and git may still have been running then: in T-{number}'s folder, {copy_seen}; in the project's folder, {target_seen}. No recorded attempt proves who moved the branch. Nothing was repaired or credited; inspect the folders and look again before landing."
    );
    let mut told = vec!["human".to_owned()];
    if owner != "human" {
        told.push(owner);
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
    clear(store, row.id)?;
    store.log(
        project,
        "copy.stopped",
        json!({ "copy": row.id, "task": number, "told": told, "landing": true }),
    )?;
    crate::tasks::release_ready(store, project)
}

/// The tasks under feature `number` that are not accepted yet, with their state.
pub(crate) fn unaccepted_under(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Vec<(i64, String)>, LedgerError> {
    let task = feature_row(store, project, number)?;
    Ok(store
        .db
        .prepare(
            "SELECT number, state FROM task WHERE feature_id = ? AND deleted_at IS NULL
               AND state NOT IN ('accepted', 'cancelled') ORDER BY number",
        )?
        .query_map([task.id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
