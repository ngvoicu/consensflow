//! `GET /api/whoami`: who the window is: its project, its participant, and the task it has in
//! progress; a lead also what it leads and its own hands.

use serde_json::{json, Map, Value};

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::{value, TaskSummary};

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
) -> Result<Answer, Failure> {
    let task = context
        .ledger
        .borrow()
        .active_task(caller.participant.id, false)?;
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
