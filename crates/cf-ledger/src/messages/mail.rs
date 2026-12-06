//! Coordinators talking (design `leads`, section 8): a note or a question one coordinator names
//! another for (`cf tell @lead-1 "…"`, `cf ask @chief "…"`), and a question of fact a coordinator
//! puts to the window of a member's task it does not decide (`cf ask T-31 "…"`).
//!
//! **Named mail** has no task, whatever its author holds: it is a plain note or a plain question,
//! nobody's task waits on it and nothing reminds of it, and its answer is a message to the one who
//! asked. The name is read only where its caller coordinates and only for a lead the project has or
//! had, or, from a lead, `@chief` ([`address_of`]); every other word is what it is on main.
//!
//! **A fact** is a plain question, with no task either, addressed to the member whose window holds
//! T-31 now: taken only while that task is at work, waiting or paused and its window is open, in
//! the generation the engine said was live. Where it went, its task and that generation are written
//! into its `message.sent` event as `fact` ([`FACT`]), never into its words. A fact not yet in a
//! window whose task moved on, whose window closed or opened again, or whose asker left, is
//! cancelled and its asker told ([`cancel_stale_facts`]): nothing opens a window for a fact, and no
//! later window of the member is given one meant for an earlier.

use cf_proto::ledger::MessageView;
use cf_proto::seat::Seat;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::model::{require_active, LedgerError};
use crate::queue::{send, Sent};
use crate::store::Store;
use crate::views::ParticipantRow;

/// The key of a fact's `message.sent` event that says where it went: `{ task, taskId, window,
/// generation }`.
pub const FACT: &str = "fact";

/// The task states a fact is taken and kept for: its window is open on it.
const FACT_TASK_STATES: [&str; 3] = ["working", "waiting", "paused"];

/// Whom a coordinator's first word names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// The chief, named by a lead (`@chief`).
    Chief,
    /// A lead the project has or had, by its participant id.
    Lead(i64),
    /// The window of a member's task, by the task's number (`T-31`).
    Task(i64),
}

/// What `word`, the first of a coordinator's words, names: none where it is no address, and the
/// command is what it is on main. `@chief` names the chief from a lead only; `@lead-N` a
/// participant of the project whose seat is a lead's and whose handle that is now, present or
/// removed; `T-31` a task by its canonical number. A member's words are never read for a name.
pub(crate) fn address_of(
    store: &Store,
    project: i64,
    caller: &ParticipantRow,
    word: &str,
) -> Result<Option<Address>, LedgerError> {
    if !caller.seat().coordinates() {
        return Ok(None);
    }
    if let Some(digits) = word.strip_prefix("T-") {
        if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Ok(digits.parse().ok().map(Address::Task));
        }
        return Ok(None);
    }
    let Some(handle) = word.strip_prefix('@').filter(|handle| !handle.is_empty()) else {
        return Ok(None);
    };
    if handle == "chief" {
        return Ok((caller.seat() == Seat::Lead).then_some(Address::Chief));
    }
    let lead: Option<i64> = store
        .db
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ? AND role = 'lead'",
            params![project, handle],
            |row| row.get(0),
        )
        .optional()?;
    Ok(lead.map(Address::Lead))
}

/// The coordinator a named note or question goes to, checked in the write: the author still in
/// the project, a lead not itself and not removed, the chief present.
fn named_recipient(
    store: &Store,
    project: i64,
    from: &ParticipantRow,
    to: &Address,
) -> Result<ParticipantRow, LedgerError> {
    let from = store.participant_row(from.id)?;
    require_active(&from)?;
    match to {
        Address::Chief => {
            let chief: Option<i64> = store
                .db
                .query_row(
                    "SELECT id FROM participant WHERE project_id = ? AND role = 'chief'
                       AND left_at IS NULL ORDER BY id DESC LIMIT 1",
                    [project],
                    |row| row.get(0),
                )
                .optional()?;
            match chief {
                Some(chief) => store.participant_row(chief),
                None => Err(LedgerError::refused_with(
                    "no-chief",
                    "this project has no chief: tell the person here",
                    409,
                )),
            }
        }
        Address::Lead(id) => {
            let lead = store.participant_row(*id)?;
            if lead.project_id != project || lead.seat() != Seat::Lead {
                return Err(LedgerError::refused_with(
                    "unknown-participant",
                    format!("no lead {id} in this project"),
                    404,
                ));
            }
            if lead.id == from.id {
                return Err(LedgerError::refused_with(
                    "to-yourself",
                    format!("@{} is you", lead.handle),
                    400,
                ));
            }
            require_active(&lead)?;
            Ok(lead)
        }
        Address::Task(_) => Err(LedgerError::refused_with(
            "not-a-name",
            "a task is asked, not told: cf tell T-3 \"…\"",
            400,
        )),
    }
}

/// A named note: from coordinator `from` to the one `to` names, with no task.
pub(crate) fn note_named(
    store: &mut Store,
    project: i64,
    from: i64,
    to: &Address,
    body: &str,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let author = store.participant_row(from)?;
        let recipient = named_recipient(store, project, &author, to)?;
        send(
            store,
            project,
            &Sent {
                from: Some(&author.handle),
                to: &recipient.handle,
                body,
                kind: "note",
                ..Sent::default()
            },
        )
    })
}

/// A named question: from coordinator `from` to the one `to` names, with no task. Its door is
/// shut from the start: no harness's own question tool waits on it, and its answer is a message.
pub(crate) fn ask_named(
    store: &mut Store,
    project: i64,
    from: i64,
    to: &Address,
    body: &str,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let author = store.participant_row(from)?;
        let recipient = named_recipient(store, project, &author, to)?;
        send(
            store,
            project,
            &Sent {
                from: Some(&author.handle),
                to: &recipient.handle,
                body,
                kind: "question",
                door_closed: true,
                ..Sent::default()
            },
        )
    })
}

/// A question of fact from coordinator `from` to the window of T-`number`. `live(participant,
/// number)` says the generation of the participant's window the engine holds open on T-`number`
/// now, none where it holds none; it is asked inside the write, after every check of the task.
pub(crate) fn ask_fact(
    store: &mut Store,
    project: i64,
    from: i64,
    number: i64,
    body: &str,
    live: &dyn Fn(i64, i64) -> Option<i64>,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let asker = store.participant_row(from)?;
        require_active(&asker)?;
        let task = store
            .task_row(project, number)
            .map_err(|refused| match refused.code() {
                Some("unknown-task") => LedgerError::refused_with(
                    "unknown-task",
                    format!("no task T-{number} in this project"),
                    404,
                ),
                _ => refused,
            })?;
        let decider = match crate::actor::decider_of(store, &task) {
            Ok(decider) => Some(decider),
            Err(refused) if refused.code() == Some("chief-gone") => None,
            Err(failed) => return Err(failed),
        };
        if decider.as_ref().is_some_and(|decider| decider.id == asker.id) {
            return Err(LedgerError::refused_with(
                "ask-in-your-terminal",
                "ask the human here in your terminal: they read and answer you there",
                403,
            ));
        }
        let assignee = task
            .assignee_id
            .map(|id| store.participant_row(id))
            .transpose()?;
        let closed = || {
            let ask = decider.as_ref().map_or_else(
                || "ask the person here".to_owned(),
                |decider| format!("ask @{}", decider.handle),
            );
            LedgerError::refused_with(
                "no-window",
                format!(
                    "T-{number}'s window is closed: read what it did (cf task get T-{number} --transcript) or {ask}"
                ),
                409,
            )
        };
        let Some(assignee) = assignee.filter(|assignee| assignee.seat() != Seat::Human) else {
            return Err(closed());
        };
        if assignee.seat().coordinates() {
            if assignee.id == asker.id {
                return Err(LedgerError::refused_with(
                    "ask-in-your-terminal",
                    "ask the human here in your terminal: they read and answer you there",
                    403,
                ));
            }
            return Err(LedgerError::refused_with(
                "ask-the-coordinator",
                format!(
                    "T-{number} is in @{}'s own conversation: ask it (cf ask @{} \"…\")",
                    assignee.handle, assignee.handle
                ),
                409,
            ));
        }
        if assignee.left_at.is_some() || !FACT_TASK_STATES.contains(&task.state.as_str()) {
            return Err(closed());
        }
        let Some(generation) = live(assignee.id, number) else {
            return Err(closed());
        };
        send(
            store,
            project,
            &Sent {
                from: Some(&asker.handle),
                to: &assignee.handle,
                body,
                kind: "question",
                door_closed: true,
                fact: Some(json!({
                    "task": number,
                    "taskId": task.id,
                    "window": assignee.id,
                    "generation": generation,
                })),
                ..Sent::default()
            },
        )
    })
}

/// Where fact `message` went, as its `message.sent` event says: none for any other message.
pub(crate) fn fact_of(
    store: &Store,
    project: i64,
    message: i64,
) -> Result<Option<Value>, LedgerError> {
    // The newest events first: a fact is read while it is young, and its event was written in
    // the write that queued it.
    let data: Option<String> = store
        .db
        .query_row(
            "SELECT data FROM event WHERE project_id = ?1 AND kind = 'message.sent'
               AND CASE WHEN json_valid(data) THEN json_extract(data, '$.message') END = ?2
             ORDER BY id DESC LIMIT 1",
            params![project, message],
            |row| row.get(0),
        )
        .optional()?;
    Ok(data
        .and_then(|data| serde_json::from_str::<Value>(&data).ok())
        .and_then(|mut data| data.get_mut(FACT).map(Value::take))
        .filter(Value::is_object))
}

/// The words a fact cancelled before it reached a window says, to its asker and as its reason.
pub fn fact_closed_words(number: i64, message: i64) -> String {
    format!("T-{number}'s window closed before m-{message} could be delivered")
}

/// Every fact to `participant` not yet exposed (queued or at the gate) that may go no more:
/// its asker left, its task is no longer that member's at work, waiting or paused, or
/// `live(number)`, the generation of the member's window open on T-`number` now, is not the one
/// it was asked in. Each is
/// cancelled, and its asker, still in the project, told in one note of ConsensFlow's. A fact on
/// its way into a window, or read, is left as it is. The ids cancelled.
pub(crate) fn cancel_stale_facts(
    store: &mut Store,
    participant: i64,
    live: &dyn Fn(i64) -> Option<i64>,
) -> Result<Vec<i64>, LedgerError> {
    store.write(|store| {
        let row = store.participant_row(participant)?;
        if !row.seat().is_member() {
            return Ok(Vec::new());
        }
        let waiting: Vec<(i64, i64, Option<i64>)> = store
            .db
            .prepare(
                "SELECT id, project_id, sender_id FROM message
                 WHERE recipient_id = ? AND kind = 'question' AND task_id IS NULL AND urgent = 0
                   AND state IN ('queued', 'gated') ORDER BY id",
            )?
            .query_map([participant], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut cancelled = Vec::new();
        for (id, project, sender) in waiting {
            let Some(fact) = fact_of(store, project, id)? else {
                continue;
            };
            let number = fact.get("task").and_then(Value::as_i64).unwrap_or_default();
            let asker = sender
                .map(|sender| store.participant_row(sender))
                .transpose()?;
            let gone = asker.as_ref().filter(|asker| asker.left_at.is_some());
            let reason = if let Some(asker) = gone {
                if asker.seat().is_chief() {
                    "@chief was removed".to_owned()
                } else {
                    format!("@{} was removed", asker.handle)
                }
            } else {
                let task_id = fact.get("taskId").and_then(Value::as_i64);
                let held: bool = store.db.query_row(
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM task WHERE id = ?1 AND assignee_id = ?2
                           AND state IN ({}))",
                        crate::model::sql_list(&FACT_TASK_STATES)
                    ),
                    params![task_id, participant],
                    |row| row.get(0),
                )?;
                let generation = fact.get("generation").and_then(Value::as_i64);
                if held && generation.is_some() && live(number) == generation {
                    continue;
                }
                fact_closed_words(number, id)
            };
            store.db.execute(
                "UPDATE message SET state = 'cancelled', reason = ? WHERE id = ?
                   AND state IN ('queued', 'gated')",
                params![reason, id],
            )?;
            store.log(
                project,
                "message.cancelled",
                json!({ "message": id, "reason": reason }),
            )?;
            if let Some(asker) = asker.filter(|asker| asker.left_at.is_none()) {
                send(
                    store,
                    project,
                    &Sent {
                        to: &asker.handle,
                        body: &reason,
                        kind: "note",
                        ..Sent::default()
                    },
                )?;
            }
            cancelled.push(id);
        }
        Ok(cancelled)
    })
}

/// The facts ever put to `participant`'s windows, whatever became of them: the turns a window
/// began on one of these are its asker's, never its task's.
pub(crate) fn facts_to(store: &Store, participant: i64) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT m.id FROM message m JOIN participant p ON p.id = m.recipient_id
             WHERE m.recipient_id = ? AND m.kind = 'question' AND m.task_id IS NULL
               AND m.urgent = 0 AND p.role NOT IN ('chief', 'lead', 'human')
             ORDER BY m.id",
        )?
        .query_map([participant], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Whether the project has ever had a lead, one that left included.
pub(crate) fn had_a_lead(store: &Store, project: i64) -> Result<bool, LedgerError> {
    Ok(store.db.query_row(
        "SELECT EXISTS (SELECT 1 FROM participant WHERE project_id = ? AND role = 'lead')",
        [project],
        |row| row.get(0),
    )?)
}
