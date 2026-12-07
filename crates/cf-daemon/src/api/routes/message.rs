//! `GET /api/inbox/<id>`: one message, whole, to its recipient or its sender,
//! unless it still waits for the human, or is a reminder its recipient is not
//! shown (the ledger's `reminder_withheld`). The id is the digits as the path had
//! them: the 404 quotes them as typed. It changes nothing: a message read here
//! is received when `cf` says it wrote it whole (`POST /api/answers/read`). A
//! message no window was handed yet, read while the project is closed, waits for
//! the Resume: the reader is told so (409 `waits`), and is given none of its text
//! ([`Waits`]); and so does one a meeting with the chief holds, for its end. A
//! note that tells its reader a role is said to be one (`"role": true`, to its
//! recipient alone): once it was delivered, or while it is being delivered, in
//! part, `cf` says it read it whole by a bound of its own (`role_read_whole`), and
//! the board then counts the role told (once the delivery is confirmed, for a note
//! read while it was still being delivered).

use serde_json::json;

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::value;
use crate::api::waits::Waits;

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
    id: &str,
) -> Result<Answer, Failure> {
    // A question of fact meant for an earlier window of the caller's is cancelled first.
    super::questions::settle_facts(context, caller)?;
    // Digits past what a message's number holds name no message.
    let found = match id.parse::<i64>() {
        Ok(number) => context.ledger.borrow().message(number)?,
        Err(_) => None,
    };
    // Who may read it is the ledger's to say, by ids: its recipient once it no longer waits for
    // the human, its sender, and whoever inherited its question at a removal.
    let visible = match found {
        Some(message)
            if context.ledger.borrow().may_read(
                caller.project.id,
                caller.participant.id,
                message.id,
            )? =>
        {
            Some(message)
        }
        _ => None,
    };
    // A reminder that is nobody's to read is shown to none. One a meeting holds is
    // told to wait, below, as any message it holds is.
    let visible = match visible {
        Some(message)
            if context.ledger.borrow().reminder_withheld(message.id)?
                == Some(cf_ledger::Withheld::Gone) =>
        {
            None
        }
        other => other,
    };
    let until = match &visible {
        Some(message) => Waits::now(context, caller)?.until(message),
        None => None,
    };
    match (visible, until) {
        (Some(message), Some(until)) => {
            Err(Failure::refuse(409, "waits", until.refusal(message.id)))
        }
        (Some(message), None) => {
            let role = message.recipient_id == caller.participant.id
                && context
                    .ledger
                    .borrow()
                    .role_notes_to(message.recipient_id)?
                    .contains(&message.id);
            let mut answer = json!({ "message": value(&message)? });
            if role {
                answer["role"] = json!(true);
            }
            Ok(Answer::ok(answer))
        }
        (None, _) => Err(Failure::refuse(
            404,
            "unknown-message",
            format!("no message m-{id} for you"),
        )),
    }
}

#[cfg(test)]
mod tests;
