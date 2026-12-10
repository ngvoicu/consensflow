//! What waits for the human: their own messages, read in the app, and one
//! agent's word to another held at the gate until they pass it on or
//! decline it.

use cf_proto::ledger::MessageView;
use rusqlite::params;
use serde_json::json;

use super::again::answer_again;
use super::{adopt, known_message, message_task, require_message};
use crate::model::LedgerError;
use crate::queue::{send, withdraw, Sent};
use crate::store::Store;
use crate::tasks::{call_off, Ending};
use crate::views::ParticipantRow;

/// The human read a message in the app.
pub(crate) fn mark_read(store: &mut Store, message_id: i64) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let message = known_message(store, message_id)?;
        if message.recipient_role != "human" {
            return Err(LedgerError::refused_with(
                "not-for-the-human",
                format!("message {message_id} is delivered to a pane"),
                409,
            ));
        }
        if message.state == "read" {
            return Ok(message);
        }
        require_message(store, message_id, "queued")?;
        let at = store.at();
        store.db.execute(
            "UPDATE message SET state = 'read', delivered_at = ? WHERE id = ?",
            params![at, message_id],
        )?;
        store.log(
            message.project_id,
            "message.read",
            json!({ "message": message_id }),
        )?;
        known_message(store, message_id)
    })
}

/// The human passes a gated message on: it is queued for its recipient, as it
/// would have been without the gate, and never read: only the one it is for
/// receives it. What it becomes then, a row its window keeps, joins the task
/// message that waits for that window.
pub(crate) fn approve_message(
    store: &mut Store,
    message_id: i64,
    by: &str,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let message = require_message(store, message_id, "gated")?;
        store.participant_by_handle(message.project_id, by)?;
        // A landing a 3.0.7 feature held for the person: ConsensFlow lands nothing, so it is
        // withdrawn, whichever of this and the startup comes first.
        if !withdraw_held_landings(store, Which::Message(message_id))?.is_empty() {
            return known_message(store, message_id);
        }
        store.db.execute(
            "UPDATE message SET state = 'queued' WHERE id = ?",
            [message_id],
        )?;
        crate::tasks::background_exchange(store, message_id, false)?;
        store.log(
            message.project_id,
            "message.approved",
            json!({ "message": message_id, "by": by }),
        )?;
        if message.kind == "answer" {
            if let Some(question) = message.reply_to {
                if crate::holding::awaiting_handover(store, question)? {
                    return known_message(store, message_id);
                }
                if crate::holding::question_is_live(store, question)? == Some(false) {
                    let place = crate::holding::answer_place(store, message_id)?;
                    crate::holding::close_question(store, question, &place)?;
                    return known_message(store, message_id);
                }
            }
        }
        adopt(store, message_id)?;
        if let ("answer", Some(tell), Some(task)) = (
            message.kind.as_str(),
            message.reply_to,
            message_task(store, message_id)?,
        ) {
            super::paused_answers::show_answered(store, &task, tell, false)?;
            super::reconcile(store, task.id)?;
        }
        known_message(store, message_id)
    })
}

/// The human declines a gated message, and whoever sent it is told. A
/// declined task is cancelled, and whoever told its window words it never had
/// hears that they went with it; a declined answer leaves its question open
/// for another, which is held for approval again if the answer had taken it
/// off the gate. A result, a question or a note is passed on, never declined.
pub(crate) fn decline_message(
    store: &mut Store,
    message_id: i64,
    by: &str,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let message = require_message(store, message_id, "gated")?;
        store.participant_by_handle(message.project_id, by)?;
        if !withdraw_held_landings(store, Which::Message(message_id))?.is_empty() {
            return known_message(store, message_id);
        }
        if message.kind != "task" && message.kind != "answer" {
            return Err(LedgerError::refused_with(
                "not-declinable",
                format!("a {} is passed on, not declined", message.kind),
                409,
            ));
        }
        // Read before the decline withdraws it: a brief at the gate is held, whatever became of
        // the gate meanwhile, and the withdrawal would hide that.
        let held = match (message.kind.as_str(), message_task(store, message_id)?) {
            ("task", Some(task)) => crate::features::any_brief_held(store, &task)?,
            _ => false,
        };
        withdraw(store, message_id, &format!("declined by @{by}"))?;
        store.log(
            message.project_id,
            "message.declined",
            json!({ "message": message_id, "by": by }),
        )?;
        // Who holds the question the answer was for: the one told of the decline, by id, as
        // its author may have left since it answered (a removal's inheritor holds it then).
        let mut holder = None;
        let mut closed = None;
        if let (Some(question), "answer") = (message.reply_to, message.kind.as_str()) {
            if let Some(asked) = store.message(question)? {
                holder = Some(crate::handover::holder_of(store, &asked)?);
            }
            if crate::holding::question_is_live(store, question)? != Some(false) {
                reopen_question(store, question, holder.as_ref())?;
            } else {
                closed = Some(question);
            }
        }
        let task = message_task(store, message_id)?;
        let reply_to = message
            .reply_to
            .map_or_else(|| "null".to_string(), |id| id.to_string());
        let mut told: Option<i64> = store.db.query_row(
            "SELECT sender_id FROM message WHERE id = ?",
            [message_id],
            |row| row.get(0),
        )?;
        let moved = match (message.reply_to, task.as_ref()) {
            (Some(question), Some(task))
                if store.message(question)?.is_some_and(|asked| {
                    matches!(
                        asked.reason.as_deref(),
                        Some(
                            super::MOVED_QUESTION
                                | super::RESTARTED_QUESTION
                                | super::CLOSED_PROJECT_QUESTION
                        )
                    )
                }) =>
            {
                Some(
                    super::moved_task_takes_no_answer(
                        store,
                        task,
                        message.sender.as_deref() == Some("human"),
                    )?
                    .to_string(),
                )
            }
            _ => None,
        };
        let mut word = format!(
            "@{by} declined your answer to m-{reply_to}. {}",
            moved.unwrap_or_else(|| answer_again(&reply_to))
        );
        if message.kind == "task" {
            if let Some(task) = &task {
                // Each one told is addressed by id: a coordinator that left is told nothing,
                // whoever inherited from it is ([`crate::actor::addressee`]).
                let requester_row = store.participant_row(task.requester_id)?;
                let reader = crate::actor::addressee(store, &requester_row)?;
                let requester = reader.handle.clone();
                // A handed feature's owner that was given it hears of the end too; a held
                // brief's title is its author's (`held`, read before the withdrawal).
                let owner = if crate::features::is_feature(store, task.id)?
                    && crate::features::owner_was_given(store, task)?
                {
                    let owner = crate::features::owner_of(store, task)?;
                    Some(crate::actor::addressee(store, &owner)?)
                } else {
                    None
                };
                let off = call_off(store, message.project_id, task.number, by, Ending::Declined)?;
                let titled = format!(
                    "@{by} declined T-{} ({}). It is cancelled.",
                    task.number, task.title
                );
                let untitled = if held {
                    format!("@{by} declined T-{}. It is cancelled.", task.number)
                } else {
                    titled.clone()
                };
                // The title is told only to a reader that sees the brief: one that did not
                // write it (an inheritor) is told the task by number.
                let words_for = |store: &Store,
                                 row: &ParticipantRow|
                 -> Result<String, LedgerError> {
                    let sees = crate::actor::sees_brief(store, task, crate::actor::Actor::of(row))?;
                    Ok(if held && !sees {
                        untitled.clone()
                    } else {
                        titled.clone()
                    })
                };
                word = format!(
                    "{}{}",
                    words_for(store, &reader)?,
                    off.dropped.said_to_reader(store, &reader)?
                );
                let by_row = store.participant_by_handle(message.project_id, by)?;
                let mut told_ids: Vec<i64> = vec![by_row.id, reader.id];
                let mut others: Vec<String> = vec![by.to_owned(), requester.clone()];
                if requester_row.handle != requester {
                    others.push(requester_row.handle.clone());
                }
                // A feature can be sent back by its overseer rather than its requester.
                // The person declining that message must tell its sender as well.
                if crate::features::is_feature(store, task.id)? {
                    let sender: Option<i64> = store.db.query_row(
                        "SELECT sender_id FROM message WHERE id = ?",
                        [message_id],
                        |row| row.get(0),
                    )?;
                    if let Some(sender) = sender.filter(|sender| *sender != message.recipient_id) {
                        let sender_row = store.participant_row(sender)?;
                        let to = crate::actor::addressee(store, &sender_row)?;
                        if !told_ids.contains(&to.id) {
                            send(
                                store,
                                message.project_id,
                                &Sent {
                                    from: Some(by),
                                    to: &to.handle,
                                    to_id: Some(to.id),
                                    task: Some(task.number),
                                    body: &untitled,
                                    kind: "note",
                                    ..Sent::default()
                                },
                            )?;
                            told_ids.push(to.id);
                            others.push(to.handle.clone());
                        }
                        others.push(sender_row.handle);
                    }
                }
                if let Some(owner) = owner.filter(|owner| !told_ids.contains(&owner.id)) {
                    let declined = format!(
                        "@{by} declined what @{} sent you on T-{}. It is cancelled.{}",
                        requester_row.handle,
                        task.number,
                        off.dropped.said_to_reader(store, &owner)?
                    );
                    send(
                        store,
                        message.project_id,
                        &Sent {
                            to: &owner.handle,
                            to_id: Some(owner.id),
                            task: Some(task.number),
                            body: &declined,
                            kind: "note",
                            ..Sent::default()
                        },
                    )?;
                    told_ids.push(owner.id);
                    others.push(owner.handle);
                }
                let others: Vec<&str> = others.iter().map(String::as_str).collect();
                off.dropped
                    .tell_the_others(store, task, &untitled, &others)?;
                told = Some(task.requester_id);
            }
        }
        // Whoever is told is addressed by id: an answer's author or a task's requester that
        // has left is told nothing, and whoever holds its question or its task's decisions now
        // is ([`crate::handover::holder_of`], [`crate::actor::heir_of`]).
        let Some(told) = told else {
            return known_message(store, message_id);
        };
        let told = store.participant_row(told)?;
        let told = if told.left_at.is_some() && told.seat().coordinates() {
            match (&holder, message.kind.as_str()) {
                (Some(holder), "answer") => {
                    word = word.replacen(
                        "declined your answer",
                        &format!("declined the answer {} gave", crate::model::known_as(&told)),
                        1,
                    );
                    holder.clone()
                }
                _ => crate::actor::heir_of(store, &told)?,
            }
        } else if let Err(refused) = crate::model::require_active(&told) {
            return Err(refused);
        } else {
            told
        };
        if told.handle != by {
            let notice = tell_by_id(store, message.project_id, by, &told, task.as_ref(), &word)?;
            if let Some(question) = closed {
                crate::waiting_questions::link_note(store, question, notice)?;
            }
        }
        known_message(store, message_id)
    })
}

/// A question that was withdrawn from the gate because it was answered there
/// is held for the human again once that answer is declined: nobody received
/// an answer, so the question still obliges, and is still the human's to pass on.
/// One whose holder changed meanwhile (its author was removed) is put to the holder at the
/// gate: no window ever had it, so it is addressed again in place.
fn reopen_question(
    store: &mut Store,
    question: i64,
    holder: Option<&ParticipantRow>,
) -> Result<(), LedgerError> {
    let reopened = store.db.execute(
        "UPDATE message SET state = 'gated', reason = NULL
         WHERE id = ? AND kind = 'question' AND state = 'cancelled'
           AND reason LIKE 'answered by @%'",
        [question],
    )?;
    if reopened == 1 {
        if let (Some(holder), Some(asked)) = (holder, store.message(question)?) {
            if holder.id != asked.recipient_id && crate::handover::unseen(store, &asked)? {
                crate::holding::readdress_unexposed(store, &asked, holder)?;
            }
        }
    }
    Ok(())
}

/// The decline told to `to` by id, as `send` tells it by handle, with its `message.sent`.
fn tell_by_id(
    store: &mut Store,
    project: i64,
    by: &str,
    to: &ParticipantRow,
    task: Option<&crate::views::TaskRow>,
    word: &str,
) -> Result<i64, LedgerError> {
    let sender = store.participant_by_handle(project, by)?;
    let id = crate::queue::queue(
        store,
        project,
        &crate::queue::Queued {
            to: to.id,
            from: Some(sender.id),
            kind: "note",
            task_id: task.map(|task| task.id),
            body: word,
            ..crate::queue::Queued::default()
        },
    )?;
    store.log(
        project,
        "message.sent",
        json!({ "message": id, "kind": "note", "from": sender.handle, "to": to.handle }),
    )?;
    Ok(id)
}

/// Which held landings [`withdraw_held_landings`] withdraws.
pub(crate) enum Which {
    /// Every one: the startup's.
    All,
    /// The one message, where it is one: the person's approve or decline of it.
    Message(i64),
    /// Each of a coordinator's (sender and recipient): its removal's, which tells nobody.
    Of(i64),
}

/// Why a held landing was withdrawn.
const NO_LANDING: &str = "ConsensFlow no longer lands features";

/// The landings a 3.0.7 feature held for the person (a note of its owner's to itself, at the
/// gate for the landing), withdrawn: ConsensFlow lands nothing, and merges nothing. Each is
/// cancelled once, its event read as withdrawn at the gate (`messages::may_read`), and its
/// owner, while it is in the project, is told once, but at a removal. A second call finds none
/// and writes nothing. The ids withdrawn.
pub(crate) fn withdraw_held_landings(
    store: &mut Store,
    which: Which,
) -> Result<Vec<i64>, LedgerError> {
    store.write(|store| {
        let (only, value) = match which {
            Which::All => ("", None),
            Which::Message(id) => (" AND m.id = ?1", Some(id)),
            Which::Of(id) => (" AND m.sender_id = ?1", Some(id)),
        };
        let held: Vec<(i64, i64, Option<i64>, i64)> = store
            .db
            .prepare(&format!(
                "SELECT m.id, m.project_id, t.number, m.sender_id FROM message m
                   LEFT JOIN task t ON t.id = m.task_id
                  WHERE m.kind = 'note' AND m.state = 'gated' AND m.reason = 'landing'
                    AND m.sender_id = m.recipient_id{only}
                  ORDER BY m.id"
            ))?
            .query_map(rusqlite::params_from_iter(value), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut withdrawn = Vec::new();
        for (id, project, number, owner) in held {
            let changed = store.db.execute(
                "UPDATE message SET state = 'cancelled', reason = ?2
                  WHERE id = ?1 AND state = 'gated' AND reason = 'landing'",
                params![id, NO_LANDING],
            )?;
            if changed == 0 {
                continue;
            }
            store.log(
                project,
                "message.cancelled",
                json!({ "message": id, "reason": NO_LANDING, "gated": true }),
            )?;
            withdrawn.push(id);
            if matches!(which, Which::Of(_)) {
                continue;
            }
            let owner = store.participant_row(owner)?;
            if let (None, Some(number)) = (owner.left_at.as_ref(), number) {
                send(
                    store,
                    project,
                    &Sent {
                        to: &owner.handle,
                        to_id: Some(owner.id),
                        task: Some(number),
                        kind: "note",
                        body: &landing_withdrawn(number),
                        ..Sent::default()
                    },
                )?;
            }
        }
        Ok(withdrawn)
    })
}

/// What the owner of a withdrawn landing is told: of that one landing, never of what is left
/// on disk.
fn landing_withdrawn(number: i64) -> String {
    format!(
        "A held landing for T-{number} was withdrawn: ConsensFlow no longer lands features, and nothing was merged. Its branch and its folder are as they were; merge it yourself if it is still wanted."
    )
}
