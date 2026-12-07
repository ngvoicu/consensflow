//! `GET /api/whoami`: who the window is: its project, its participant, the copy it works in
//! where it works in one, and the task it has in progress; a lead also what it leads and its own
//! hands.

use serde_json::{json, Map, Value};

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::{value, TaskSummary};

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
) -> Result<Answer, Failure> {
    let (task, copy) = {
        let ledger = context.ledger.borrow();
        let task = ledger.active_task(caller.participant.id, false)?;
        // The copy the window works in, where its session has one made: named beside the
        // project's folder (D1a decision 22). A window in the project's folder is told as before.
        let copy = match caller.participant.copy {
            Some(_) => match ledger.participant_copy(caller.participant.id)? {
                Some(copy) => Some(ledger.copy(copy)?),
                None => None,
            },
            None => None,
        };
        (task, copy.filter(|copy| copy.made_at.is_some()))
    };
    let mut answer = Map::new();
    answer.insert(
        "project".to_owned(),
        json!({
            "id": caller.project.id,
            "name": caller.project.name,
            "directory": caller.project.directory,
        }),
    );
    let mut participant = json!({
        "handle": caller.participant.handle,
        "role": caller.participant.role,
    });
    // A lead is told what it leads, whole, and its own hands (leads step 11c); no other window
    // is told more than before.
    if let Some(lead) = &caller.participant.lead {
        participant["lead"] = json!({ "scope": lead.scope, "ownHands": lead.own_hands });
    }
    answer.insert("participant".to_owned(), participant);
    if let Some(copy) = copy {
        answer.insert(
            "copy".to_owned(),
            json!({ "folder": copy.folder, "branch": copy.branch }),
        );
    }
    answer.insert(
        "task".to_owned(),
        match &task {
            Some(thread) => value(&TaskSummary::from(&thread.task))?,
            None => Value::Null,
        },
    );
    Ok(Answer::ok(Value::Object(answer)))
}

#[cfg(test)]
mod tests;
