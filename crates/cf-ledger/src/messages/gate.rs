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
        if crate::copies::land::is_held_landing(store, message_id)? {
            // Its approval lands the feature, which the engine alone does.
            return Err(LedgerError::refused_with(
                "a-landing",
                format!("message {message_id} is a landing: the engine lands it"),
                409,
            ));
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
        if crate::copies::land::is_held_landing(store, message_id)? {
            return crate::copies::land::decline_landing(store, message_id, by);
        }
        if message.kind != "task" && message.kind != "answer" {
            return Err(LedgerError::refused_with(
                "not-declinable",
                format!("a {} is passed on, not declined", message.kind),
                409,
            ));
        }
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
                let requester = store.participant_row(task.requester_id)?.handle;
                // Read before the cancel takes the brief away. A handed feature's owner that
                // was given it hears of the end too; a held brief's title is its author's.
                let held = crate::features::brief_held(store, task)?;
                let owner = if crate::features::is_feature(store, task.id)?
                    && crate::features::owner_was_given(store, task)?
                {
                    Some(crate::features::owner_of(store, task)?.handle)
                        .filter(|owner| *owner != requester && owner != by)
                } else {
                    None
                };
                let off = call_off(store, message.project_id, task.number, by, Ending::Declined)?;
                let lead = format!(
                    "@{by} declined T-{} ({}). It is cancelled.",
                    task.number, task.title
                );
                let untitled = if held {
                    format!("@{by} declined T-{}. It is cancelled.", task.number)
                } else {
                    lead.clone()
                };
                // A held brief's title is its author's: a requester that did not write it (an
                // inheritor) is told the task by number.
                let requester_row = store.participant_row(task.requester_id)?;
                let theirs =
                    crate::actor::sees_brief(store, task, crate::actor::Actor::of(&requester_row))?;
                let lead = if held && !theirs {
                    untitled.clone()
                } else {
                    lead
                };
                word = format!("{lead}{}", off.dropped.said_to(&requester));
                let mut others: Vec<&str> = vec![by, &requester];
                // A feature can be sent back by its overseer rather than its requester.
                // The person declining that message must tell its sender as well.
                if crate::features::is_feature(store, task.id)? {
                    if let Some(sender) = message.sender.as_deref().filter(|sender| {
                        *sender != requester && *sender != by && *sender != message.recipient
                    }) {
                        send(
                            store,
                            message.project_id,
                            &Sent {
                                from: Some(by),
                                to: sender,
                                task: Some(task.number),
                                body: &untitled,
                                kind: "note",
                                ..Sent::default()
                            },
                        )?;
                        others.push(sender);
                    }
                }
                if let Some(owner) = &owner {
                    let declined = format!(
                        "@{by} declined what @{requester} sent you on T-{}. It is cancelled.{}",
                        task.number,
                        off.dropped.said_to(owner)
                    );
                    send(
                        store,
                        message.project_id,
                        &Sent {
                            to: owner,
                            task: Some(task.number),
                            body: &declined,
                            kind: "note",
                            ..Sent::default()
                        },
                    )?;
                    others.push(owner);
                }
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
                        &format!("declined the answer @{} gave", told.handle),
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
