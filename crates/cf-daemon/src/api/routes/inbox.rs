//! `GET /api/inbox`: the messages waiting in the caller's inbox, newest first,
//! at most a hundred: what the ledger holds for it, less what still waits for
//! the human and the reminders it is not shown (the ledger's
//! `reminder_withheld`, filtered before the hundred). It lists first lines, cut,
//! and changes nothing: a message is
//! received when `cf` says it wrote it whole (`POST /api/answers/read`), which
//! a list of previews never does. While the project is closed, a message no
//! window was handed yet is listed with none of its text: that it waits
//! ([`Waits`]).

use serde_json::json;

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::value;
use crate::api::waits::Waits;

/// How many messages the ledger gives an inbox when it is not told: Node's
/// default.
const LIMIT: usize = 100;

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
) -> Result<Answer, Failure> {
    // A question of fact meant for an earlier window of the caller's is cancelled first.
    super::questions::settle_facts(context, caller)?;
    let messages = context
        .ledger
        .borrow()
        .readable_inbox(caller.participant.id, LIMIT)?;
    let waits = Waits::now(context, caller)?;
    let summaries = messages
        .iter()
        .map(|message| value(&waits.summary(message)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Answer::ok(json!({ "messages": summaries })))
}

#[cfg(test)]
mod tests;
