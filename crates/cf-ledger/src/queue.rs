//! A message on its way, and off it. `queue` writes one by participant id:
//! queued for its recipient, read at once when it is the asker's own window
//! that gave the answer, or held for the human when the project's gate holds
//! it. `send` does the same by handle, and logs it. A message that no longer
//! applies is withdrawn or dropped, and never delivered.

use cf_proto::ledger::{MessageView, Question};
use rusqlite::params;
use serde_json::json;

use crate::messages::{adopt, release_carried};
use crate::model::{self, LedgerError, MAX_BODY};
use crate::store::Store;
use crate::views::TaskRow;

/// A message to queue: its recipient and sender by id, what kind it is, the
/// task it is about, the question it answers, and what it says; whether it
/// is an answer the asker's own window gave, which is received as it is
/// written; whether a question's door is shut from the start; a question's
/// options, an answer's choices, whether a tell is urgent, and the role text a
/// replacement of a role says, which is what makes a message one.
#[derive(Default)]
pub(crate) struct Queued<'a> {
    pub(crate) to: i64,
    pub(crate) from: Option<i64>,
    pub(crate) kind: &'a str,
    pub(crate) task_id: Option<i64>,
    pub(crate) reply_to: Option<i64>,
    pub(crate) body: &'a str,
    pub(crate) from_window: bool,
    pub(crate) door_closed: bool,
    pub(crate) questions: Option<&'a [Question]>,
    pub(crate) choices: Option<&'a [Vec<String>]>,
    pub(crate) urgent: bool,
    /// A replacement for a still-gated message must remain at the human gate.
    pub(crate) must_gate: bool,
    pub(crate) role: Option<&'a str>,
    /// What a note of ConsensFlow's own to a chief that asks it no decision says on its
    /// task's line ([`SHOWN`]): it is never typed into the chief's window.
    pub(crate) shown: Option<&'a str>,
}

/// The receipt word of a note of ConsensFlow's own that is shown, not typed: it asks its
/// chief no decision, so it lands `read`, its words where the chief looks when it acts (its
/// task's line in `cf task list` and `cf task get`, until the task moves on, `aside`), and
/// on the page as any note (RS-25, "nothing is told to the chief that it need not decide").
pub const SHOWN: &str = "shown";

/// The receipt word, beside [`SHOWN`], of a shown note whose line is over: its task moved on,
/// or the thing it described ended. It holds the time it ended; the note stays as it was given,
/// never withdrawn.
pub const OVER: &str = "over";

/// Writes a message on its way: queued for its recipient, read at once when
/// the asker's own window gave it (its receipt says so), or waiting for the
/// human instead when the project gates it. A row it keeps for a window joins
/// the task message that waits for it. Its id.
pub(crate) fn queue(
    store: &mut Store,
    project_id: i64,
    message: &Queued<'_>,
) -> Result<i64, LedgerError> {
    let landing = if message.must_gate || gate_holds(store, project_id, message.from, message.to)? {
        "gated"
    } else if message.from_window || message.shown.is_some() {
        "read"
    } else {
        "queued"
    };
    let questions = message.questions.map(serde_json::to_string).transpose()?;
    let choices = message.choices.map(serde_json::to_string).transpose()?;
    let at = store.at();
    let shown = message
        .shown
        .filter(|_| landing == "read")
        .map(|aside| json!({ SHOWN: aside }).to_string());
    let received = (landing == "read").then(|| {
        (
            at.clone(),
            shown.unwrap_or_else(|| r#"{"window":true}"#.to_owned()),
        )
    });
    store.db.execute(
        "INSERT INTO message (project_id, recipient_id, sender_id, kind, task_id, reply_to, body,
                            state, questions, choices, urgent, created_at, delivered_at, receipt,
                            door_closed_at, role_text)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            project_id,
            message.to,
            message.from,
            message.kind,
            message.task_id,
            message.reply_to,
            message.body,
            landing,
            questions,
            choices,
            i64::from(message.urgent),
            at,
            received.as_ref().map(|(at, _)| at),
            received.as_ref().map(|(_, receipt)| receipt),
            message.door_closed.then_some(&at),
            message.role,
        ],
    )?;
    let id = store.db.last_insert_rowid();
    // What a person or the chief gives a task's window about the task, or an answer to its
    // question, starts its failed turns' tries again (D3's N35). The daemon's own words do not.
    if let Some(task) = message.task_id {
        let given = message.kind == "answer" || message.from.is_some_and(|from| from != message.to);
        if given {
            let assigned: bool = store.db.query_row(
                "SELECT EXISTS (SELECT 1 FROM task WHERE id = ?1 AND assignee_id = ?2)",
                params![task, message.to],
                |row| row.get(0),
            )?;
            if assigned {
                crate::tasks::start_tries_again(store, task)?;
            }
        }
    }
    if landing == "queued" && matches!(message.kind, "answer" | "note") {
        adopt(store, id)?;
    }
    if landing != "gated" {
        crate::tasks::background_exchange(store, id, false)?;
    }
    Ok(id)
}

/// Whether the project's gate holds a message: one agent's word to another,
/// when the human approves every hand-off. What the human sends or
/// receives, what ConsensFlow itself notes, and what an agent tells itself pass.
pub(crate) fn gate_holds(
    store: &Store,
    project_id: i64,
    from: Option<i64>,
    to: i64,
) -> Result<bool, LedgerError> {
    let Some(from) = from.filter(|from| *from != to) else {
        return Ok(false);
    };
    if store.project_row(project_id)?.gate != 1 {
        return Ok(false);
    }
    Ok(store.participant_row(from)?.role != "human" && store.participant_row(to)?.role != "human")
}

/// A message to send by handle: from whom (ConsensFlow itself when no one),
/// to whom, about which task, of what kind, and what it says; a question's
/// options, whether a tell is urgent, and the role text a replacement of a role
/// says.
#[derive(Default)]
pub(crate) struct Sent<'a> {
    pub(crate) from: Option<&'a str>,
    pub(crate) to: &'a str,
    /// The recipient by id, where it is known so (one who may have left is addressed by
    /// [`crate::actor::addressee`]): `to` is then not read.
    pub(crate) to_id: Option<i64>,
    pub(crate) body: &'a str,
    pub(crate) task: Option<i64>,
    pub(crate) kind: &'a str,
    pub(crate) questions: Option<&'a [Question]>,
    pub(crate) urgent: bool,
    pub(crate) door_closed: bool,
    pub(crate) role: Option<&'a str>,
    /// What a note of ConsensFlow's own says on its task's line where it is shown, not
    /// typed: to a chief only ([`SHOWN`]); to anyone else it is queued as any note.
    pub(crate) shown: Option<&'a str>,
    /// The ended turn of a window that a note reports (T-2197): the identity of the turn's last
    /// complete item, written into the note's `message.sent` event as `report`.
    pub(crate) report: Option<&'a str>,
    /// Where a question of fact went (`messages::mail`): written into its `message.sent` event
    /// as `fact`, never into its words.
    pub(crate) fact: Option<serde_json::Value>,
}

/// Queues a message by handle, and logs it.
pub(crate) fn send(
    store: &mut Store,
    project_id: i64,
    message: &Sent<'_>,
) -> Result<MessageView, LedgerError> {
    model::require_text(message.body, "body", MAX_BODY)?;
    store.write(|store| {
        let sender = message
            .from
            .map(|from| store.participant_by_handle(project_id, from))
            .transpose()?;
        let recipient = match message.to_id {
            Some(id) => store.participant_row(id)?,
            None => store.participant_by_handle(project_id, message.to)?,
        };
        let shown = message
            .shown
            .filter(|_| message.from.is_none() && recipient.seat().coordinates());
        let task_id = message
            .task
            .map(|task| store.task_row(project_id, task).map(|row| row.id))
            .transpose()?;
        let id = queue(
            store,
            project_id,
            &Queued {
                to: recipient.id,
                from: sender.as_ref().map(|sender| sender.id),
                kind: message.kind,
                task_id,
                body: message.body,
                questions: message.questions,
                urgent: message.urgent,
                door_closed: message.door_closed,
                role: message.role,
                shown,
                ..Queued::default()
            },
        )?;
        let mut sent = json!({
            "message": id,
            "kind": message.kind,
            "from": sender.map(|sender| sender.handle),
            "to": recipient.handle,
        });
        if let Some(turn) = message.report {
            sent["report"] = json!(turn);
        }
        if shown.is_some() {
            sent[SHOWN] = json!(true);
        }
        if let Some(fact) = &message.fact {
            sent[crate::messages::FACT] = fact.clone();
        }
        store.log(project_id, "message.sent", sent)?;
        store.message(id)?.ok_or_else(|| {
            LedgerError::refused_with("unknown-message", format!("no message {id}"), 404)
        })
    })
}

/// Whether the message `table` names is another's copy of a feature's mail: its result, or a
/// note about it, for anyone but its owner. Nothing the owner does, and nothing that happens to
/// the feature, withdraws it: every statement that cancels a task's messages leaves these.
pub(crate) fn others_feature_mail_sql(table: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM feature f JOIN task mine ON mine.id = f.task_id
                  WHERE mine.id = {table}.task_id AND {table}.recipient_id IS NOT mine.assignee_id
                    AND {table}.kind IN ('result', 'note'))"
    )
}

/// A gated message the human never passed on: declined, answered, or overtaken. Another's
/// copy of a feature's mail is not withdrawn ([`others_feature_mail_sql`]). Whether it was.
pub(crate) fn withdraw(store: &Store, message_id: i64, reason: &str) -> Result<bool, LedgerError> {
    let changed = store.db.execute(
        &format!(
            "UPDATE message SET state = 'cancelled', reason = ? WHERE id = ? AND NOT {}",
            others_feature_mail_sql("message")
        ),
        params![reason, message_id],
    )?;
    Ok(changed > 0)
}

/// A task's messages still held at the gate, withdrawn; what a withdrawn
/// carrier carried is its own again.
pub(crate) fn withdraw_gated(
    store: &mut Store,
    task_id: i64,
    reason: &str,
) -> Result<(), LedgerError> {
    store.db.execute(
        &format!(
            "UPDATE message SET state = 'cancelled', reason = ?1 WHERE task_id = ?2 AND state = 'gated'
         AND NOT {}
         AND NOT (kind = 'answer' AND reply_to IN (SELECT question_id FROM question_binding))
         AND NOT (kind = 'question' AND id IN (SELECT question_id FROM question_binding WHERE task_id IS NOT ?2))",
            others_feature_mail_sql("message")
        ),
        params![reason, task_id],
    )?;
    release_carried(store, task_id)
}

/// Reopening the same task keeps questions and answers of its current holding at the gate.
pub(crate) fn withdraw_gated_for_reopen(
    store: &mut Store,
    task_id: i64,
    window: i64,
    reason: &str,
) -> Result<(), LedgerError> {
    store.db.execute(
        &format!(
            "UPDATE message SET state = 'cancelled', reason = ?1 WHERE task_id = ?2 AND state = 'gated'
         AND NOT {}
         AND NOT (kind = 'question' AND id IN (SELECT question_id FROM question_binding WHERE participant_id = ?3 AND closed = 0))
         AND NOT (kind = 'question' AND id IN (SELECT question_id FROM question_binding WHERE task_id IS NOT ?2))
         AND NOT (kind = 'answer' AND reply_to IN (SELECT question_id FROM question_binding WHERE participant_id = ?3))",
            others_feature_mail_sql("message")
        ),
        params![reason, task_id, window],
    )?;
    release_carried(store, task_id)
}

/// The result of a task that was decided (`why`: "was accepted", "was sent
/// back") before its requester was given it: still `queued`, it is withdrawn,
/// with the reason `T-<number> <why>`, and never pasted, so the decision it
/// asks for is not put again to the one who took it. A result being pasted or
/// already given stays, as the requester has it; one held at the gate is
/// [`withdraw_gated`]'s.
///
/// `kept` says the task is a feature and its overseer is not the one deciding: nothing is
/// withdrawn, as the copy of the feature's result is the overseer's to read.
pub(crate) fn withdraw_result(
    store: &Store,
    task: &TaskRow,
    why: &str,
    kept: bool,
) -> Result<(), LedgerError> {
    if kept {
        return Ok(());
    }
    store.db.execute(
        "UPDATE message SET state = 'cancelled', reason = ?
       WHERE task_id = ? AND kind = 'result' AND state = 'queued'",
        params![format!("T-{} {why}", task.number), task.id],
    )?;
    Ok(())
}

/// A cancelled or failed task's queued messages are never delivered.
pub(crate) fn drop_queued(store: &mut Store, task_id: i64) -> Result<(), LedgerError> {
    let others = others_feature_mail_sql("message");
    store.db.execute(
        &format!("UPDATE message SET state = 'cancelled' WHERE task_id = ? AND state IN ('queued', 'gated')
         AND NOT {others}
         AND NOT (state = 'gated' AND kind = 'answer' AND reply_to IN (SELECT question_id FROM question_binding))
         AND NOT {}", crate::waiting_questions::other_holding_sql("message")),
        [task_id],
    )?;
    release_carried(store, task_id)
}
