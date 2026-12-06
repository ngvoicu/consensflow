//! `POST /api/notes`: a note, from a coordinator to the human or to another coordinator it names
//! (`{"named": "@lead-1"}`, `cf tell @lead-1 "…"`: no task, whatever its author holds; a name
//! that is no coordinator's is refused `not-named`, which `cf` says as its usage), or from a member to
//! whoever gave it its task (the task it held when the request arrived, where its window was
//! handed another task with another decider before the body came). It reads its body first, and wakes the dispatcher
//! once it is written.

use cf_ledger::NewNote;
use serde_json::{json, Value};

use super::questions::refuse_cancelled;
use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::{value, MessageSummary};

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    mut request: Request,
) -> Result<Answer, Failure> {
    // The task in hand when the request arrived: a note whose body comes after its window
    // was handed another task, or after that task ended, is filed on this one where the two
    // have different deciders (with no task in hand, the chief decides).
    let arrived = context
        .ledger
        .borrow()
        .task_in_hand(caller.participant.id)?;
    let body = request.json().await?;
    if caller.participant.seat().coordinates() {
        if let Some(named) = body.get("named").and_then(Value::as_str) {
            return note_named(context, caller, named, &body);
        }
    }
    let active = context
        .ledger
        .borrow()
        .task_in_hand(caller.participant.id)?;
    // In that exception the note is the arrival task's decider's (its requester may be the
    // human, whose task the chief decides); an ordinary note keeps its requester.
    let (active, late) = match (arrived, active) {
        (Some(arrived), now)
            if now.as_ref().map(|now| now.task.id) != Some(arrived.task.id)
                && deciders_differ(context, caller.project.id, &arrived, now.as_ref())? =>
        {
            (Some(arrived), true)
        }
        (_, active) => (active, false),
    };
    let decider = match &active {
        Some(thread) if late => Some(
            context
                .ledger
                .borrow()
                .task_decider(caller.project.id, Some(thread.task.number))?,
        ),
        _ => None,
    };
    let chief = caller.participant.seat().coordinates();
    if active.is_none() && !chief {
        refuse_cancelled(context, caller)?;
    }
    // The chief's note goes to the human, whatever task it is on (its own
    // step's requester is itself); a member's to whoever gave its task, and with no task to
    // the chief, or the person in a project with none (leads step 23a).
    let to = if chief {
        "human".to_owned()
    } else {
        match (decider, &active) {
            (Some(decider), _) => decider,
            (None, Some(thread)) => thread.task.requester.clone(),
            (None, None) => context
                .ledger
                .borrow()
                .task_decider(caller.project.id, None)?,
        }
    };
    let to = to.as_str();
    if body.get("to").and_then(Value::as_str) == Some("human") && to != "human" {
        let coordinator = if caller
            .project
            .participants
            .iter()
            .any(|p| p.left_at.is_none() && p.lead.is_some())
        {
            "a coordinator"
        } else {
            "the chief"
        };
        return Err(Failure::refuse(
            403,
            "not-the-chief",
            format!("only {coordinator} notes the human; without --human, your note goes to @{to}"),
        ));
    }
    let noted = context.ledger.borrow_mut().note(
        caller.project.id,
        &NewNote {
            from: Some(caller.participant.handle.clone()),
            to: to.to_owned(),
            task: active.as_ref().map(|thread| thread.task.number),
            // Whatever is no text is no words, which the ledger refuses first.
            body: body
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        },
    )?;
    (context.kick)();
    Ok(Answer::created(
        json!({ "message": value(&MessageSummary::from(&noted))? }),
    ))
}

/// A coordinator's note to the coordinator `named` names, with no task.
fn note_named(
    context: &Context,
    caller: &Caller,
    named: &str,
    body: &serde_json::Map<String, Value>,
) -> Result<Answer, Failure> {
    let address =
        context
            .ledger
            .borrow()
            .mail_address(caller.project.id, caller.participant.id, named)?;
    let Some(to) = address.filter(|to| !matches!(to, cf_ledger::Address::Task(_))) else {
        let words = if caller.participant.seat().is_chief() {
            "the chief names the task: cf tell T-3 \"…\""
        } else {
            "name the task or who it is for: cf tell T-3 \"…\" · cf tell @chief \"…\""
        };
        return Err(Failure::refuse(400, "not-named", words));
    };
    let noted = context.ledger.borrow_mut().note_named(
        caller.project.id,
        caller.participant.id,
        &to,
        body.get("body").and_then(Value::as_str).unwrap_or_default(),
    )?;
    (context.kick)();
    Ok(Answer::created(
        json!({ "message": value(&MessageSummary::from(&noted))? }),
    ))
}

/// Whether a task and another (or none) have different deciders: with one chief every decider
/// is the chief.
fn deciders_differ(
    context: &Context,
    project: i64,
    one: &cf_ledger::TaskThread,
    other: Option<&cf_ledger::TaskThread>,
) -> Result<bool, Failure> {
    let ledger = context.ledger.borrow();
    Ok(ledger.task_decider(project, Some(one.task.number))?
        != ledger.task_decider(project, other.map(|other| other.task.number))?)
}

#[cfg(test)]
mod tests;
